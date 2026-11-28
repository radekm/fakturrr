//! Moje údaje: údaje dodavatele v tabulce `supplier` (jediný řádek s id = 1).

use shared::Supplier;
use sqlx::{SqliteExecutor, SqlitePool};

use crate::error::{AppError, AppResult};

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

/// Zapíše údaje dodavatele bez kontroly (vloží, nebo přepíše jediný řádek).
pub(crate) async fn store(db: &SqlitePool, supplier: &Supplier) -> sqlx::Result<()> {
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

/// Vyčistí a ověří údaje a uloží je. Vrací uložený (vyčištěný) stav.
pub async fn save(db: &SqlitePool, input: Supplier) -> AppResult<Supplier> {
    let supplier = input.normalized();
    supplier.validate().map_err(AppError::Validation)?;

    store(db, &supplier).await?;
    tracing::info!(ico = %supplier.ico, vat_payer = supplier.vat_payer, "Supplier saved");

    Ok(supplier)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::test_db;
    use shared::{
        BankAccountError, DEFAULT_REGISTRY_NOTE, Field, FieldError, FieldErrorKind, IcoError,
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

    #[tokio::test]
    async fn load_returns_none_when_empty_and_store_overwrites() {
        let db = test_db().await;
        assert_eq!(load(&db).await.unwrap(), None);

        let first = valid_supplier();
        store(&db, &first).await.unwrap();
        assert_eq!(load(&db).await.unwrap(), Some(first));

        let second = Supplier {
            name: "Jana Nováková".into(),
            dic: None,
            vat_payer: false,
            ..valid_supplier()
        };
        store(&db, &second).await.unwrap();
        assert_eq!(load(&db).await.unwrap(), Some(second));

        let (count,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM supplier")
            .fetch_one(&db)
            .await
            .unwrap();
        assert_eq!(count, 1);
    }

    #[tokio::test]
    async fn save_normalizes_and_overwrites() {
        let db = test_db().await;
        let input = Supplier {
            name: " Jan Novák ".into(),
            ico: "270 82 440".into(),
            bank_account: "000019-2000145399/0800".into(),
            ..valid_supplier()
        };

        let saved = save(&db, input).await.unwrap();
        assert_eq!(saved, valid_supplier());
        assert_eq!(load(&db).await.unwrap(), Some(valid_supplier()));

        // Druhé uložení přepíše první.
        let changed = Supplier {
            vat_payer: false,
            dic: None,
            ..valid_supplier()
        };
        save(&db, changed.clone()).await.unwrap();
        assert_eq!(load(&db).await.unwrap(), Some(changed));
    }

    #[tokio::test]
    async fn save_rejects_invalid_input_with_field_errors() {
        let db = test_db().await;
        let input = Supplier {
            name: String::new(),
            ico: "12345678".into(),
            bank_account: "123456789/0100".into(),
            ..valid_supplier()
        };

        let Err(AppError::Validation(errors)) = save(&db, input).await else {
            panic!("expected validation error");
        };
        assert_eq!(
            errors.to_string(),
            "Name is required; IČO has an invalid checksum; \
             Bank account: account number has an invalid checksum"
        );
        assert_eq!(
            errors.0,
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
}
