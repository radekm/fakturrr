//! Číselné řady: tabulka `number_series`.
//!
//! Další číslo v řadě se neukládá, počítá se při každém čtení
//! (`shared::series::next_seq`), takže se nemůže rozejít se skutečnými fakturami.

use shared::{
    Field, FieldError, FieldErrorKind, InvoiceNumber, NumberSeries, NumberSeriesInput,
    ValidationErrors, series::next_seq,
};
use sqlx::{SqliteConnection, SqlitePool};

use crate::{
    db::BEGIN_WRITE,
    error::{AppError, AppResult, Conflict},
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

/// Založí řadu. Pro každý rok smí existovat nejvýše jedna.
pub async fn create(db: &SqlitePool, input: NumberSeriesInput) -> AppResult<NumberSeries> {
    input.validate().map_err(AppError::Validation)?;

    let mut tx = db.begin_with(BEGIN_WRITE).await?;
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
    Ok(series)
}

/// Změní „začít od“, rok jen u řady bez faktur.
pub async fn update(db: &SqlitePool, id: i64, input: NumberSeriesInput) -> AppResult<NumberSeries> {
    input.validate().map_err(AppError::Validation)?;

    let mut tx = db.begin_with(BEGIN_WRITE).await?;
    let current = find(&mut tx, id).await?.ok_or_else(|| not_found(id))?;
    if input.year != current.year {
        if current.has_invoices() {
            return Err(Conflict::SeriesYearLocked.into());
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
    Ok(series)
}

/// Smaže řadu, jen pokud nemá faktury.
pub async fn delete(db: &SqlitePool, id: i64) -> AppResult<()> {
    let mut tx = db.begin_with(BEGIN_WRITE).await?;
    let current = find(&mut tx, id).await?.ok_or_else(|| not_found(id))?;
    if current.has_invoices() {
        return Err(Conflict::SeriesInUse.into());
    }
    sqlx::query("DELETE FROM number_series WHERE id = ?")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;

    tracing::info!(series_id = id, year = current.year, "Number series deleted");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::{insert_invoice, test_db};

    fn input(year: i32, start_from: u32) -> NumberSeriesInput {
        NumberSeriesInput { year, start_from }
    }

    fn field_errors(result: AppResult<NumberSeries>) -> Vec<(Field, FieldErrorKind)> {
        let Err(AppError::Validation(errors)) = result else {
            panic!("expected validation error");
        };
        errors.0.into_iter().map(|e| (e.field, e.kind)).collect()
    }

    #[tokio::test]
    async fn creates_and_lists_newest_first() {
        let db = test_db().await;
        assert!(list(&db).await.unwrap().is_empty());

        let s2026 = create(&db, input(2026, 15)).await.unwrap();
        assert_eq!(s2026.year, 2026);
        assert_eq!(s2026.invoice_count, 0);
        assert_eq!(s2026.next_number.to_string(), "26-015");

        create(&db, input(2025, 1)).await.unwrap();
        create(&db, input(2027, 1)).await.unwrap();
        let years: Vec<_> = list(&db).await.unwrap().iter().map(|s| s.year).collect();
        assert_eq!(years, [2027, 2026, 2025]);
    }

    #[tokio::test]
    async fn next_number_follows_invoices() {
        let db = test_db().await;
        let series = create(&db, input(2026, 1)).await.unwrap();
        insert_invoice(&db, series.id, 1, None).await;
        insert_invoice(&db, series.id, 2, None).await;

        let listed = list(&db).await.unwrap();
        assert_eq!(listed[0].invoice_count, 2);
        assert_eq!(listed[0].next_number.to_string(), "26-003");

        // Zvýšení „začít od“ čísla přeskočí, snížení pod použitá nic nerozbije.
        let updated = update(&db, series.id, input(2026, 15)).await.unwrap();
        assert_eq!(updated.next_number.to_string(), "26-015");

        let updated = update(&db, series.id, input(2026, 1)).await.unwrap();
        assert_eq!(updated.start_from, 1);
        assert_eq!(updated.next_number.to_string(), "26-003");
    }

    #[tokio::test]
    async fn rejects_invalid_input() {
        let db = test_db().await;
        assert_eq!(
            field_errors(create(&db, input(1999, 0)).await),
            [
                (Field::Year, FieldErrorKind::YearOutOfRange),
                (Field::StartFrom, FieldErrorKind::StartFromOutOfRange),
            ]
        );
        assert!(list(&db).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn year_must_be_unique() {
        let db = test_db().await;
        create(&db, input(2026, 1)).await.unwrap();
        let other = create(&db, input(2027, 1)).await.unwrap();

        assert_eq!(
            field_errors(create(&db, input(2026, 5)).await),
            [(Field::Year, FieldErrorKind::YearTaken)]
        );

        // Změna roku na obsazený.
        assert_eq!(
            field_errors(update(&db, other.id, input(2026, 1)).await),
            [(Field::Year, FieldErrorKind::YearTaken)]
        );

        // Uložení vlastního roku beze změny projde.
        update(&db, other.id, input(2027, 3)).await.unwrap();
    }

    #[tokio::test]
    async fn series_without_invoices_can_change_year_and_be_deleted() {
        let db = test_db().await;
        let series = create(&db, input(2026, 1)).await.unwrap();

        let updated = update(&db, series.id, input(2027, 1)).await.unwrap();
        assert_eq!(updated.next_number.to_string(), "27-001");

        delete(&db, series.id).await.unwrap();
        assert!(list(&db).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn series_with_invoices_is_protected() {
        let db = test_db().await;
        let series = create(&db, input(2026, 1)).await.unwrap();
        insert_invoice(&db, series.id, 1, None).await;

        assert!(matches!(
            update(&db, series.id, input(2027, 1)).await,
            Err(AppError::Conflict(Conflict::SeriesYearLocked))
        ));
        assert!(matches!(
            delete(&db, series.id).await,
            Err(AppError::Conflict(Conflict::SeriesInUse))
        ));
        assert_eq!(list(&db).await.unwrap().len(), 1);

        // Ani přímo v databázi to nejde (ON DELETE RESTRICT).
        assert!(
            sqlx::query("DELETE FROM number_series")
                .execute(&db)
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn missing_series_is_not_found() {
        let db = test_db().await;
        assert!(matches!(
            update(&db, 42, input(2026, 1)).await,
            Err(AppError::NotFound(_))
        ));
        let Err(AppError::NotFound(message)) = delete(&db, 42).await else {
            panic!("expected not found");
        };
        assert_eq!(message, "Number series 42 not found");
    }
}
