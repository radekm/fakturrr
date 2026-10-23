//! Číselné řady: tabulka `number_series`.
//!
//! Další číslo v řadě se neukládá, počítá se při každém čtení
//! (`shared::series::next_seq`), takže se nemůže rozejít se skutečnými fakturami.

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use shared::{
    Field, FieldError, FieldErrorKind, InvoiceNumber, NumberSeries, NumberSeriesInput,
    ValidationErrors, series::next_seq,
};
use sqlx::{SqliteConnection, SqlitePool};

use crate::{
    error::{AppError, AppResult},
    routes::AppState,
};

/// id, rok, „začít od“, počet faktur, nejvyšší použité pořadí.
type SeriesRow = (i64, i32, u32, u32, Option<u32>);

fn from_row((id, year, start_from, invoice_count, last_seq): SeriesRow) -> NumberSeries {
    NumberSeries {
        id,
        year,
        start_from,
        invoice_count,
        last_seq,
        next_number: InvoiceNumber::new(year, next_seq(last_seq, start_from)),
    }
}

/// Všechny řady, nejnovější rok nahoře.
pub async fn list(db: &SqlitePool) -> sqlx::Result<Vec<NumberSeries>> {
    let rows: Vec<SeriesRow> = sqlx::query_as(
        "SELECT s.id, s.year, s.start_from, COUNT(i.id), MAX(i.seq)
         FROM number_series s LEFT JOIN invoices i ON i.series_id = s.id
         GROUP BY s.id
         ORDER BY s.year DESC",
    )
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(from_row).collect())
}

/// Jedna řada. Bere spojení, aby šla volat i uvnitř transakce.
pub async fn find(conn: &mut SqliteConnection, id: i64) -> sqlx::Result<Option<NumberSeries>> {
    let row: Option<SeriesRow> = sqlx::query_as(
        "SELECT s.id, s.year, s.start_from, COUNT(i.id), MAX(i.seq)
         FROM number_series s LEFT JOIN invoices i ON i.series_id = s.id
         WHERE s.id = ?
         GROUP BY s.id",
    )
    .bind(id)
    .fetch_optional(conn)
    .await?;
    Ok(row.map(from_row))
}

/// Existuje jiná řada pro daný rok?
async fn year_taken(
    conn: &mut SqliteConnection,
    year: i32,
    except_id: Option<i64>,
) -> sqlx::Result<bool> {
    let (count,): (i64,) =
        sqlx::query_as("SELECT COUNT(*) FROM number_series WHERE year = ? AND id IS NOT ?")
            .bind(year)
            .bind(except_id)
            .fetch_one(conn)
            .await?;
    Ok(count > 0)
}

fn year_taken_error() -> AppError {
    AppError::Validation(ValidationErrors(vec![FieldError {
        field: Field::Year,
        kind: FieldErrorKind::YearTaken,
    }]))
}

fn not_found(id: i64) -> AppError {
    AppError::NotFound(format!("Number series {id} not found"))
}

/// `GET /api/number-series`
pub async fn list_series(State(state): State<AppState>) -> AppResult<Json<Vec<NumberSeries>>> {
    Ok(Json(list(&state.db).await?))
}

/// `POST /api/number-series` – vrací `201` a založenou řadu.
pub async fn create_series(
    State(state): State<AppState>,
    Json(input): Json<NumberSeriesInput>,
) -> AppResult<(StatusCode, Json<NumberSeries>)> {
    input.validate().map_err(AppError::Validation)?;

    let mut tx = state.db.begin().await?;
    if year_taken(&mut tx, input.year, None).await? {
        return Err(year_taken_error());
    }
    let id = sqlx::query("INSERT INTO number_series (year, start_from) VALUES (?, ?)")
        .bind(input.year)
        .bind(input.start_from)
        .execute(&mut *tx)
        .await?
        .last_insert_rowid();
    let series = find(&mut tx, id)
        .await?
        .ok_or_else(|| anyhow::anyhow!("Inserted number series {id} not found"))?;
    tx.commit().await?;

    tracing::info!(
        series_id = id,
        year = input.year,
        start_from = input.start_from,
        "Number series created"
    );
    Ok((StatusCode::CREATED, Json(series)))
}

/// `PUT /api/number-series/{id}` – změna „začít od“, rok jen u řady bez faktur.
pub async fn update_series(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(input): Json<NumberSeriesInput>,
) -> AppResult<Json<NumberSeries>> {
    input.validate().map_err(AppError::Validation)?;

    let mut tx = state.db.begin().await?;
    let current = find(&mut tx, id).await?.ok_or_else(|| not_found(id))?;
    if input.year != current.year {
        if current.has_invoices() {
            return Err(AppError::Conflict(
                "Number series has invoices, its year cannot be changed".to_string(),
            ));
        }
        if year_taken(&mut tx, input.year, Some(id)).await? {
            return Err(year_taken_error());
        }
    }
    sqlx::query("UPDATE number_series SET year = ?, start_from = ? WHERE id = ?")
        .bind(input.year)
        .bind(input.start_from)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    let series = find(&mut tx, id).await?.ok_or_else(|| not_found(id))?;
    tx.commit().await?;

    tracing::info!(
        series_id = id,
        year = input.year,
        start_from = input.start_from,
        "Number series updated"
    );
    Ok(Json(series))
}

/// `DELETE /api/number-series/{id}` – jen řada bez faktur, vrací `204`.
pub async fn delete_series(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<StatusCode> {
    let mut tx = state.db.begin().await?;
    let current = find(&mut tx, id).await?.ok_or_else(|| not_found(id))?;
    if current.has_invoices() {
        return Err(AppError::Conflict(
            "Number series has invoices and cannot be deleted".to_string(),
        ));
    }
    sqlx::query("DELETE FROM number_series WHERE id = ?")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;

    tracing::info!(series_id = id, year = current.year, "Number series deleted");
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::{call, insert_invoice, test_app};
    use axum::http::Method;
    use shared::ErrorResponse;

    fn json(year: i32, start_from: u32) -> Option<String> {
        Some(serde_json::to_string(&NumberSeriesInput { year, start_from }).unwrap())
    }

    async fn create(app: &crate::test_util::TestApp, year: i32, start_from: u32) -> NumberSeries {
        let (status, body) = call(
            &app.router,
            Method::POST,
            "/api/number-series",
            json(year, start_from),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        serde_json::from_slice(&body).unwrap()
    }

    async fn list_api(app: &crate::test_util::TestApp) -> Vec<NumberSeries> {
        let (status, body) = call(&app.router, Method::GET, "/api/number-series", None).await;
        assert_eq!(status, StatusCode::OK);
        serde_json::from_slice(&body).unwrap()
    }

    fn field_errors(body: &[u8]) -> Vec<(Field, FieldErrorKind)> {
        serde_json::from_slice::<ErrorResponse>(body)
            .unwrap()
            .fields
            .into_iter()
            .map(|e| (e.field, e.kind))
            .collect()
    }

    #[tokio::test]
    async fn creates_and_lists_newest_first() {
        let app = test_app().await;
        assert!(list_api(&app).await.is_empty());

        let s2026 = create(&app, 2026, 15).await;
        assert_eq!(s2026.year, 2026);
        assert_eq!(s2026.invoice_count, 0);
        assert_eq!(s2026.next_number.to_string(), "26-015");

        create(&app, 2025, 1).await;
        create(&app, 2027, 1).await;
        let years: Vec<_> = list_api(&app).await.iter().map(|s| s.year).collect();
        assert_eq!(years, [2027, 2026, 2025]);
    }

    #[tokio::test]
    async fn next_number_follows_invoices() {
        let app = test_app().await;
        let series = create(&app, 2026, 1).await;
        insert_invoice(&app.db, series.id, 1, None).await;
        insert_invoice(&app.db, series.id, 2, None).await;

        let listed = list_api(&app).await;
        assert_eq!(listed[0].invoice_count, 2);
        assert_eq!(listed[0].next_number.to_string(), "26-003");

        // Zvýšení „začít od“ čísla přeskočí, snížení pod použitá nic nerozbije.
        let url = format!("/api/number-series/{}", series.id);
        let (status, body) = call(&app.router, Method::PUT, &url, json(2026, 15)).await;
        assert_eq!(status, StatusCode::OK);
        let updated: NumberSeries = serde_json::from_slice(&body).unwrap();
        assert_eq!(updated.next_number.to_string(), "26-015");

        let (_, body) = call(&app.router, Method::PUT, &url, json(2026, 1)).await;
        let updated: NumberSeries = serde_json::from_slice(&body).unwrap();
        assert_eq!(updated.start_from, 1);
        assert_eq!(updated.next_number.to_string(), "26-003");
    }

    #[tokio::test]
    async fn rejects_invalid_input() {
        let app = test_app().await;
        let (status, body) = call(
            &app.router,
            Method::POST,
            "/api/number-series",
            json(1999, 0),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(
            field_errors(&body),
            [
                (Field::Year, FieldErrorKind::YearOutOfRange),
                (Field::StartFrom, FieldErrorKind::StartFromOutOfRange),
            ]
        );
        assert!(list_api(&app).await.is_empty());
    }

    #[tokio::test]
    async fn year_must_be_unique() {
        let app = test_app().await;
        create(&app, 2026, 1).await;
        let other = create(&app, 2027, 1).await;

        let (status, body) = call(
            &app.router,
            Method::POST,
            "/api/number-series",
            json(2026, 5),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(
            field_errors(&body),
            [(Field::Year, FieldErrorKind::YearTaken)]
        );

        // Změna roku na obsazený.
        let url = format!("/api/number-series/{}", other.id);
        let (status, body) = call(&app.router, Method::PUT, &url, json(2026, 1)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(
            field_errors(&body),
            [(Field::Year, FieldErrorKind::YearTaken)]
        );

        // Uložení vlastního roku beze změny projde.
        let (status, _) = call(&app.router, Method::PUT, &url, json(2027, 3)).await;
        assert_eq!(status, StatusCode::OK);
    }

    #[tokio::test]
    async fn series_without_invoices_can_change_year_and_be_deleted() {
        let app = test_app().await;
        let series = create(&app, 2026, 1).await;
        let url = format!("/api/number-series/{}", series.id);

        let (status, body) = call(&app.router, Method::PUT, &url, json(2027, 1)).await;
        assert_eq!(status, StatusCode::OK);
        let updated: NumberSeries = serde_json::from_slice(&body).unwrap();
        assert_eq!(updated.next_number.to_string(), "27-001");

        let (status, body) = call(&app.router, Method::DELETE, &url, None).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        assert!(body.is_empty());
        assert!(list_api(&app).await.is_empty());
    }

    #[tokio::test]
    async fn series_with_invoices_is_protected() {
        let app = test_app().await;
        let series = create(&app, 2026, 1).await;
        insert_invoice(&app.db, series.id, 1, None).await;
        let url = format!("/api/number-series/{}", series.id);

        let (status, body) = call(&app.router, Method::PUT, &url, json(2027, 1)).await;
        assert_eq!(status, StatusCode::CONFLICT);
        let error: ErrorResponse = serde_json::from_slice(&body).unwrap();
        assert_eq!(
            error.error,
            "Number series has invoices, its year cannot be changed"
        );

        let (status, _) = call(&app.router, Method::DELETE, &url, None).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(list_api(&app).await.len(), 1);

        // Ani přímo v databázi to nejde (ON DELETE RESTRICT).
        assert!(
            sqlx::query("DELETE FROM number_series")
                .execute(&app.db)
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn missing_series_is_404() {
        let app = test_app().await;
        let (status, _) = call(
            &app.router,
            Method::PUT,
            "/api/number-series/42",
            json(2026, 1),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let (status, body) = call(&app.router, Method::DELETE, "/api/number-series/42", None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let error: ErrorResponse = serde_json::from_slice(&body).unwrap();
        assert_eq!(error.error, "Number series 42 not found");
    }
}
