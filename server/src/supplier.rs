//! Moje údaje: údaje dodavatele v tabulce `supplier` (jediný řádek s id = 1).

use axum::{Json, extract::State};
use shared::Supplier;
use sqlx::{SqliteExecutor, SqlitePool};

use crate::{
    error::{AppError, AppResult},
    routes::AppState,
};

type SupplierRow = (
    String,
    String,
    String,
    String,
    String,
    Option<String>,
    bool,
    String,
    String,
);

/// Načte údaje dodavatele, `None`, pokud ještě nejsou vyplněné.
/// Bere pool i spojení, aby šla volat i uvnitř transakce.
pub async fn load<'e>(db: impl SqliteExecutor<'e>) -> sqlx::Result<Option<Supplier>> {
    let row: Option<SupplierRow> = sqlx::query_as(
        "SELECT name, street, city, postal_code, ico, dic, vat_payer, bank_account, registry_note
         FROM supplier WHERE id = 1",
    )
    .fetch_optional(db)
    .await?;

    Ok(row.map(
        |(name, street, city, postal_code, ico, dic, vat_payer, bank_account, registry_note)| {
            Supplier {
                name,
                street,
                city,
                postal_code,
                ico,
                dic,
                vat_payer,
                bank_account,
                registry_note,
            }
        },
    ))
}

/// Uloží údaje dodavatele (vloží, nebo přepíše jediný řádek).
pub async fn save(db: &SqlitePool, supplier: &Supplier) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO supplier
            (id, name, street, city, postal_code, ico, dic, vat_payer, bank_account, registry_note)
         VALUES (1, ?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT (id) DO UPDATE SET
            name = excluded.name,
            street = excluded.street,
            city = excluded.city,
            postal_code = excluded.postal_code,
            ico = excluded.ico,
            dic = excluded.dic,
            vat_payer = excluded.vat_payer,
            bank_account = excluded.bank_account,
            registry_note = excluded.registry_note",
    )
    .bind(&supplier.name)
    .bind(&supplier.street)
    .bind(&supplier.city)
    .bind(&supplier.postal_code)
    .bind(&supplier.ico)
    .bind(&supplier.dic)
    .bind(supplier.vat_payer)
    .bind(&supplier.bank_account)
    .bind(&supplier.registry_note)
    .execute(db)
    .await?;
    Ok(())
}

/// `GET /api/supplier`
pub async fn get_supplier(State(state): State<AppState>) -> AppResult<Json<Supplier>> {
    load(&state.db)
        .await?
        .map(Json)
        .ok_or_else(|| AppError::NotFound("Supplier details are not filled in yet".to_string()))
}

/// `PUT /api/supplier` – ověří a uloží údaje, vrací uložený (vyčištěný) stav.
pub async fn put_supplier(
    State(state): State<AppState>,
    Json(input): Json<Supplier>,
) -> AppResult<Json<Supplier>> {
    let supplier = input.normalized();
    supplier.validate().map_err(AppError::Validation)?;

    save(&state.db, &supplier).await?;
    tracing::info!(ico = %supplier.ico, vat_payer = supplier.vat_payer, "Supplier saved");

    Ok(Json(supplier))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{db, test_util};
    use axum::{
        Router,
        http::{Method, StatusCode},
    };
    use shared::{
        BankAccountError, DEFAULT_REGISTRY_NOTE, ErrorResponse, Field, FieldError, FieldErrorKind,
        IcoError,
    };

    fn valid_supplier() -> Supplier {
        Supplier {
            name: "Jan Novák".into(),
            street: "Dlouhá 1".into(),
            city: "Praha".into(),
            postal_code: "110 00".into(),
            ico: "27082440".into(),
            dic: Some("CZ8001011234".into()),
            vat_payer: true,
            bank_account: "19-2000145399/0800".into(),
            registry_note: DEFAULT_REGISTRY_NOTE.into(),
        }
    }

    /// Celá aplikace nad databází v paměti.
    async fn app() -> (Router, SqlitePool) {
        let app = test_util::test_app().await;
        (app.router, app.db)
    }

    /// Pošle požadavek na `/api/supplier`, vrací stavový kód a tělo.
    async fn call(app: &Router, method: Method, body: Option<String>) -> (StatusCode, Vec<u8>) {
        test_util::call(app, method, "/api/supplier", body).await
    }

    async fn put(app: &Router, supplier: &Supplier) -> (StatusCode, Vec<u8>) {
        call(
            app,
            Method::PUT,
            Some(serde_json::to_string(supplier).unwrap()),
        )
        .await
    }

    #[tokio::test]
    async fn load_returns_none_when_empty_and_save_overwrites() {
        let db = db::connect_to("sqlite::memory:").await.unwrap();
        assert_eq!(load(&db).await.unwrap(), None);

        let first = valid_supplier();
        save(&db, &first).await.unwrap();
        assert_eq!(load(&db).await.unwrap(), Some(first));

        let second = Supplier {
            name: "Jana Nováková".into(),
            dic: None,
            vat_payer: false,
            ..valid_supplier()
        };
        save(&db, &second).await.unwrap();
        assert_eq!(load(&db).await.unwrap(), Some(second));

        let (count,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM supplier")
            .fetch_one(&db)
            .await
            .unwrap();
        assert_eq!(count, 1);
    }

    #[tokio::test]
    async fn get_is_404_until_saved() {
        let (app, _db) = app().await;
        let (status, body) = call(&app, Method::GET, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let error: ErrorResponse = serde_json::from_slice(&body).unwrap();
        assert_eq!(error.error, "Supplier details are not filled in yet");
        assert!(error.fields.is_empty());
    }

    #[tokio::test]
    async fn put_normalizes_saves_and_get_returns_it() {
        let (app, _db) = app().await;
        let input = Supplier {
            name: " Jan Novák ".into(),
            ico: "270 82 440".into(),
            bank_account: "000019-2000145399/0800".into(),
            ..valid_supplier()
        };

        let (status, body) = put(&app, &input).await;
        assert_eq!(status, StatusCode::OK);
        let saved: Supplier = serde_json::from_slice(&body).unwrap();
        assert_eq!(saved, valid_supplier());

        let (status, body) = call(&app, Method::GET, None).await;
        assert_eq!(status, StatusCode::OK);
        let loaded: Supplier = serde_json::from_slice(&body).unwrap();
        assert_eq!(loaded, valid_supplier());

        // Druhé uložení přepíše první.
        let changed = Supplier {
            vat_payer: false,
            dic: None,
            ..valid_supplier()
        };
        let (status, _) = put(&app, &changed).await;
        assert_eq!(status, StatusCode::OK);
        let (_, body) = call(&app, Method::GET, None).await;
        assert_eq!(serde_json::from_slice::<Supplier>(&body).unwrap(), changed);
    }

    #[tokio::test]
    async fn put_rejects_invalid_input_with_400_and_field_errors() {
        let (app, db) = app().await;
        let input = Supplier {
            name: String::new(),
            ico: "12345678".into(),
            bank_account: "123456789/0100".into(),
            ..valid_supplier()
        };

        let (status, body) = put(&app, &input).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        let error: ErrorResponse = serde_json::from_slice(&body).unwrap();
        assert_eq!(
            error.error,
            "Name is required; IČO has an invalid checksum; \
             Bank account: account number has an invalid checksum"
        );
        assert_eq!(
            error.fields,
            [
                FieldError {
                    field: Field::Name,
                    kind: FieldErrorKind::Required,
                },
                FieldError {
                    field: Field::Ico,
                    kind: FieldErrorKind::Ico(IcoError::Checksum),
                },
                FieldError {
                    field: Field::BankAccount,
                    kind: FieldErrorKind::BankAccount(BankAccountError::NumberChecksum),
                },
            ]
        );
        assert_eq!(load(&db).await.unwrap(), None);
    }

    #[tokio::test]
    async fn put_rejects_malformed_json() {
        let (app, db) = app().await;
        let (status, _) = call(&app, Method::PUT, Some(r#"{"name": "Jan"}"#.into())).await;
        assert!(status.is_client_error(), "{status}");
        assert_eq!(load(&db).await.unwrap(), None);
    }

    #[tokio::test]
    async fn other_methods_are_not_allowed() {
        let (app, _db) = app().await;
        let (status, _) = call(&app, Method::DELETE, None).await;
        assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    }
}
