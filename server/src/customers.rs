//! Odběratelé: adresář v tabulce `customers`.
//!
//! Faktury mají vlastní snímek údajů odběratele, takže úprava ani smazání
//! odběratele se na ně neprojeví. Při smazání databáze nastaví
//! `invoices.customer_id` na NULL (`ON DELETE SET NULL`).

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use shared::{Customer, CustomerData};
use sqlx::{SqliteExecutor, SqlitePool};

use crate::{
    error::{AppError, AppResult},
    routes::AppState,
};

type CustomerRow = (i64, String, String, String, String, String, Option<String>);

fn from_row((id, name, street, city, postal_code, ico, dic): CustomerRow) -> Customer {
    Customer {
        id,
        data: CustomerData {
            name,
            street,
            city,
            postal_code,
            ico,
            dic,
        },
    }
}

/// Všichni odběratelé seřazení podle názvu.
pub async fn list(db: &SqlitePool) -> sqlx::Result<Vec<Customer>> {
    let rows: Vec<CustomerRow> = sqlx::query_as(
        "SELECT id, name, street, city, postal_code, ico, dic FROM customers
         ORDER BY name COLLATE NOCASE, id",
    )
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(from_row).collect())
}

/// Jeden odběratel. Bere pool i spojení, aby šel volat i uvnitř transakce.
pub async fn find<'e>(db: impl SqliteExecutor<'e>, id: i64) -> sqlx::Result<Option<Customer>> {
    let row: Option<CustomerRow> = sqlx::query_as(
        "SELECT id, name, street, city, postal_code, ico, dic FROM customers WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(db)
    .await?;
    Ok(row.map(from_row))
}

pub async fn insert(db: &SqlitePool, data: &CustomerData) -> sqlx::Result<i64> {
    let result = sqlx::query(
        "INSERT INTO customers (name, street, city, postal_code, ico, dic)
         VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(&data.name)
    .bind(&data.street)
    .bind(&data.city)
    .bind(&data.postal_code)
    .bind(&data.ico)
    .bind(&data.dic)
    .execute(db)
    .await?;
    Ok(result.last_insert_rowid())
}

/// Přepíše odběratele. Vrací `false`, pokud neexistuje.
pub async fn update(db: &SqlitePool, id: i64, data: &CustomerData) -> sqlx::Result<bool> {
    let result = sqlx::query(
        "UPDATE customers
         SET name = ?, street = ?, city = ?, postal_code = ?, ico = ?, dic = ?
         WHERE id = ?",
    )
    .bind(&data.name)
    .bind(&data.street)
    .bind(&data.city)
    .bind(&data.postal_code)
    .bind(&data.ico)
    .bind(&data.dic)
    .bind(id)
    .execute(db)
    .await?;
    Ok(result.rows_affected() > 0)
}

/// Smaže odběratele. Vrací `false`, pokud neexistuje.
pub async fn delete(db: &SqlitePool, id: i64) -> sqlx::Result<bool> {
    let result = sqlx::query("DELETE FROM customers WHERE id = ?")
        .bind(id)
        .execute(db)
        .await?;
    Ok(result.rows_affected() > 0)
}

fn not_found(id: i64) -> AppError {
    AppError::NotFound(format!("Customer {id} not found"))
}

/// Vyčistí a ověří vstup formuláře.
fn validated(input: CustomerData) -> AppResult<CustomerData> {
    let data = input.normalized();
    data.validate().map_err(AppError::Validation)?;
    Ok(data)
}

/// `GET /api/customers`
pub async fn list_customers(State(state): State<AppState>) -> AppResult<Json<Vec<Customer>>> {
    Ok(Json(list(&state.db).await?))
}

/// `GET /api/customers/{id}`
pub async fn get_customer(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Json<Customer>> {
    find(&state.db, id)
        .await?
        .map(Json)
        .ok_or_else(|| not_found(id))
}

/// `POST /api/customers` – vrací `201` a založeného odběratele.
pub async fn create_customer(
    State(state): State<AppState>,
    Json(input): Json<CustomerData>,
) -> AppResult<(StatusCode, Json<Customer>)> {
    let data = validated(input)?;
    let id = insert(&state.db, &data).await?;
    tracing::info!(customer_id = id, ico = %data.ico, "Customer created");
    Ok((StatusCode::CREATED, Json(Customer { id, data })))
}

/// `PUT /api/customers/{id}`
pub async fn update_customer(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(input): Json<CustomerData>,
) -> AppResult<Json<Customer>> {
    let data = validated(input)?;
    if !update(&state.db, id, &data).await? {
        return Err(not_found(id));
    }
    tracing::info!(customer_id = id, ico = %data.ico, "Customer updated");
    Ok(Json(Customer { id, data }))
}

/// `DELETE /api/customers/{id}` – vrací `204`.
pub async fn delete_customer(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<StatusCode> {
    if !delete(&state.db, id).await? {
        return Err(not_found(id));
    }
    tracing::info!(customer_id = id, "Customer deleted");
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::{call, insert_invoice, insert_series, test_app};
    use axum::http::Method;
    use shared::{ErrorResponse, Field, FieldErrorKind, IcoError};

    fn alza() -> CustomerData {
        CustomerData {
            name: "Alza.cz a.s.".into(),
            street: "Jankovcova 1522/53".into(),
            city: "Praha 7".into(),
            postal_code: "170 00".into(),
            ico: "27082440".into(),
            dic: Some("CZ27082440".into()),
        }
    }

    fn ministry() -> CustomerData {
        CustomerData {
            name: "Ministerstvo financí".into(),
            street: "Letenská 525/15".into(),
            city: "Praha 1".into(),
            postal_code: "118 00".into(),
            ico: "00006947".into(),
            dic: None,
        }
    }

    fn json(data: &CustomerData) -> Option<String> {
        Some(serde_json::to_string(data).unwrap())
    }

    #[tokio::test]
    async fn crud_roundtrip() {
        let app = test_app().await;

        let (status, body) = call(&app.router, Method::GET, "/api/customers", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(serde_json::from_slice::<Vec<Customer>>(&body).unwrap(), []);

        // Založení, vstup se vyčistí.
        let input = CustomerData {
            name: " Ministerstvo financí ".into(),
            ico: "000 069 47".into(),
            dic: Some(String::new()),
            ..ministry()
        };
        let (status, body) = call(&app.router, Method::POST, "/api/customers", json(&input)).await;
        assert_eq!(status, StatusCode::CREATED);
        let created: Customer = serde_json::from_slice(&body).unwrap();
        assert_eq!(created.data, ministry());

        let (_, body) = call(&app.router, Method::POST, "/api/customers", json(&alza())).await;
        let alza_id = serde_json::from_slice::<Customer>(&body).unwrap().id;

        // Seznam je seřazený podle názvu.
        let (_, body) = call(&app.router, Method::GET, "/api/customers", None).await;
        let names: Vec<_> = serde_json::from_slice::<Vec<Customer>>(&body)
            .unwrap()
            .into_iter()
            .map(|c| c.data.name)
            .collect();
        assert_eq!(names, ["Alza.cz a.s.", "Ministerstvo financí"]);

        // Detail a úprava.
        let url = format!("/api/customers/{}", created.id);
        let (status, body) = call(&app.router, Method::GET, &url, None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(serde_json::from_slice::<Customer>(&body).unwrap(), created);

        let changed = CustomerData {
            street: "Letenská 15".into(),
            ..ministry()
        };
        let (status, body) = call(&app.router, Method::PUT, &url, json(&changed)).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            serde_json::from_slice::<Customer>(&body).unwrap().data,
            changed
        );
        assert_eq!(
            find(&app.db, created.id).await.unwrap().unwrap().data,
            changed
        );

        // Smazání.
        let (status, body) = call(&app.router, Method::DELETE, &url, None).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        assert!(body.is_empty());
        let (status, _) = call(&app.router, Method::GET, &url, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert!(find(&app.db, alza_id).await.unwrap().is_some());
    }

    #[tokio::test]
    async fn missing_customer_is_404() {
        let app = test_app().await;
        for method in [Method::GET, Method::DELETE] {
            let (status, body) = call(&app.router, method, "/api/customers/42", None).await;
            assert_eq!(status, StatusCode::NOT_FOUND);
            let error: ErrorResponse = serde_json::from_slice(&body).unwrap();
            assert_eq!(error.error, "Customer 42 not found");
        }
        let (status, _) = call(&app.router, Method::PUT, "/api/customers/42", json(&alza())).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn invalid_input_is_400_with_field_errors() {
        let app = test_app().await;
        let input = CustomerData {
            name: String::new(),
            ico: "27082441".into(),
            ..alza()
        };

        let (status, body) = call(&app.router, Method::POST, "/api/customers", json(&input)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        let error: ErrorResponse = serde_json::from_slice(&body).unwrap();
        let fields: Vec<_> = error.fields.iter().map(|e| (e.field, e.kind)).collect();
        assert_eq!(
            fields,
            [
                (Field::Name, FieldErrorKind::Required),
                (Field::Ico, FieldErrorKind::Ico(IcoError::Checksum)),
            ]
        );
        assert!(list(&app.db).await.unwrap().is_empty());

        // Úprava existujícího odběratele se stejně neplatným vstupem nic nezmění.
        let id = insert(&app.db, &alza()).await.unwrap();
        let url = format!("/api/customers/{id}");
        let (status, _) = call(&app.router, Method::PUT, &url, json(&input)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(find(&app.db, id).await.unwrap().unwrap().data, alza());
    }

    #[tokio::test]
    async fn deleting_customer_keeps_invoices() {
        let app = test_app().await;
        let id = insert(&app.db, &alza()).await.unwrap();

        let series_id = insert_series(&app.db, 2026).await;
        insert_invoice(&app.db, series_id, 1, Some(id)).await;

        let (status, _) = call(
            &app.router,
            Method::DELETE,
            &format!("/api/customers/{id}"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT);

        let (customer_id, customer_name): (Option<i64>, String) =
            sqlx::query_as("SELECT customer_id, customer_name FROM invoices")
                .fetch_one(&app.db)
                .await
                .unwrap();
        assert_eq!(customer_id, None);
        assert_eq!(customer_name, "Alza.cz a.s.");
    }
}
