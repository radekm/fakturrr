//! Odběratelé: adresář v tabulce `customers`.
//!
//! Faktury mají vlastní snímek údajů odběratele, takže úprava ani smazání
//! odběratele se na ně neprojeví. Při smazání databáze nastaví
//! `invoices.customer_id` na NULL (`ON DELETE SET NULL`).

use shared::{Customer, CustomerData};
use sqlx::{SqliteExecutor, SqlitePool};

use crate::error::{AppError, AppResult};

/// IČO odběratele pro databázi. Chybějící IČO je prázdný text: sloupce
/// `customers.ico` a `invoices.customer_ico` jsou z první migrace `NOT NULL`
/// a přestavba tabulky faktur kvůli tomu nestojí za riziko (smazání tabulky
/// by kaskádou smazalo položky).
pub(crate) fn ico_to_db(ico: &Option<String>) -> &str {
    ico.as_deref().unwrap_or("")
}

/// IČO odběratele z databáze, prázdný text je `None`.
pub(crate) fn ico_from_db(ico: String) -> Option<String> {
    Some(ico).filter(|ico| !ico.is_empty())
}

type CustomerRow = (i64, String, String, String, String, String, Option<String>);

fn from_row((id, name, street, city, postal_code, ico, dic): CustomerRow) -> Customer {
    Customer {
        id,
        data: CustomerData {
            name,
            street,
            city,
            postal_code,
            ico: ico_from_db(ico),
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

pub(crate) async fn insert(db: &SqlitePool, data: &CustomerData) -> sqlx::Result<i64> {
    let result = sqlx::query(
        "INSERT INTO customers (name, street, city, postal_code, ico, dic)
         VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(&data.name)
    .bind(&data.street)
    .bind(&data.city)
    .bind(&data.postal_code)
    .bind(ico_to_db(&data.ico))
    .bind(&data.dic)
    .execute(db)
    .await?;
    Ok(result.last_insert_rowid())
}

/// Přepíše odběratele. Vrací `false`, pokud neexistuje.
async fn store(db: &SqlitePool, id: i64, data: &CustomerData) -> sqlx::Result<bool> {
    let result = sqlx::query(
        "UPDATE customers
         SET name = ?, street = ?, city = ?, postal_code = ?, ico = ?, dic = ?
         WHERE id = ?",
    )
    .bind(&data.name)
    .bind(&data.street)
    .bind(&data.city)
    .bind(&data.postal_code)
    .bind(ico_to_db(&data.ico))
    .bind(&data.dic)
    .bind(id)
    .execute(db)
    .await?;
    Ok(result.rows_affected() > 0)
}

/// Smaže odběratele z databáze. Vrací `false`, pokud neexistuje.
async fn remove(db: &SqlitePool, id: i64) -> sqlx::Result<bool> {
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

/// Jeden odběratel, neexistující je chyba.
pub async fn get(db: &SqlitePool, id: i64) -> AppResult<Customer> {
    find(db, id).await?.ok_or_else(|| not_found(id))
}

/// Založí odběratele, vrací ho i s přiděleným id.
pub async fn create(db: &SqlitePool, input: CustomerData) -> AppResult<Customer> {
    let data = validated(input)?;
    let id = insert(db, &data).await?;
    tracing::info!(
        customer_id = id,
        ico = data.ico.as_deref(),
        "Customer created"
    );
    Ok(Customer { id, data })
}

/// Přepíše údaje odběratele. Faktury mají vlastní snímek, nezmění se.
pub async fn update(db: &SqlitePool, id: i64, input: CustomerData) -> AppResult<Customer> {
    let data = validated(input)?;
    if !store(db, id, &data).await? {
        return Err(not_found(id));
    }
    tracing::info!(
        customer_id = id,
        ico = data.ico.as_deref(),
        "Customer updated"
    );
    Ok(Customer { id, data })
}

/// Smaže odběratele. Jeho faktury zůstanou se snímkem údajů.
pub async fn delete(db: &SqlitePool, id: i64) -> AppResult<()> {
    if !remove(db, id).await? {
        return Err(not_found(id));
    }
    tracing::info!(customer_id = id, "Customer deleted");
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::test_util::{insert_invoice, insert_series, test_db};
    use shared::{Field, FieldErrorKind, IcoError};

    pub fn alza() -> CustomerData {
        CustomerData {
            name: "Alza.cz a.s.".into(),
            street: "Jankovcova 1522/53".into(),
            city: "Praha 7".into(),
            postal_code: "170 00".into(),
            ico: Some("27082440".into()),
            dic: Some("CZ27082440".into()),
        }
    }

    pub fn ministry() -> CustomerData {
        CustomerData {
            name: "Ministerstvo financí".into(),
            street: "Letenská 525/15".into(),
            city: "Praha 1".into(),
            postal_code: "118 00".into(),
            ico: Some("00006947".into()),
            dic: None,
        }
    }

    #[tokio::test]
    async fn crud_roundtrip() {
        let db = test_db().await;
        assert!(list(&db).await.unwrap().is_empty());

        // Založení, vstup se vyčistí.
        let input = CustomerData {
            name: " Ministerstvo financí ".into(),
            ico: Some("000 069 47".into()),
            dic: Some(String::new()),
            ..ministry()
        };
        let created = create(&db, input).await.unwrap();
        assert_eq!(created.data, ministry());

        let alza_id = create(&db, alza()).await.unwrap().id;

        // Seznam je seřazený podle názvu.
        let names: Vec<_> = list(&db)
            .await
            .unwrap()
            .into_iter()
            .map(|c| c.data.name)
            .collect();
        assert_eq!(names, ["Alza.cz a.s.", "Ministerstvo financí"]);

        // Detail a úprava.
        assert_eq!(get(&db, created.id).await.unwrap(), created);
        let changed = CustomerData {
            street: "Letenská 15".into(),
            ..ministry()
        };
        let updated = update(&db, created.id, changed.clone()).await.unwrap();
        assert_eq!(updated.data, changed);
        assert_eq!(get(&db, created.id).await.unwrap().data, changed);

        // Smazání.
        delete(&db, created.id).await.unwrap();
        assert!(matches!(
            get(&db, created.id).await,
            Err(AppError::NotFound(_))
        ));
        assert!(find(&db, alza_id).await.unwrap().is_some());
    }

    #[tokio::test]
    async fn missing_customer_is_not_found() {
        let db = test_db().await;
        let Err(AppError::NotFound(message)) = get(&db, 42).await else {
            panic!("expected not found");
        };
        assert_eq!(message, "Customer 42 not found");
        assert!(matches!(delete(&db, 42).await, Err(AppError::NotFound(_))));
        assert!(matches!(
            update(&db, 42, alza()).await,
            Err(AppError::NotFound(_))
        ));
    }

    #[tokio::test]
    async fn invalid_input_is_rejected_with_field_errors() {
        let db = test_db().await;
        let input = CustomerData {
            name: String::new(),
            ico: Some("27082441".into()),
            ..alza()
        };

        let Err(AppError::Validation(errors)) = create(&db, input.clone()).await else {
            panic!("expected validation error");
        };
        let fields: Vec<_> = errors.0.iter().map(|e| (e.field, e.kind)).collect();
        assert_eq!(
            fields,
            [
                (Field::Name, FieldErrorKind::Required),
                (Field::Ico, FieldErrorKind::Ico(IcoError::Checksum)),
            ]
        );
        assert!(list(&db).await.unwrap().is_empty());

        // Úprava existujícího odběratele se stejně neplatným vstupem nic nezmění.
        let id = insert(&db, &alza()).await.unwrap();
        assert!(matches!(
            update(&db, id, input).await,
            Err(AppError::Validation(_))
        ));
        assert_eq!(get(&db, id).await.unwrap().data, alza());
    }

    #[tokio::test]
    async fn deleting_customer_keeps_invoices() {
        let db = test_db().await;
        let id = insert(&db, &alza()).await.unwrap();

        let series_id = insert_series(&db, 2026).await;
        insert_invoice(&db, series_id, 1, Some(id)).await;

        delete(&db, id).await.unwrap();

        let (customer_id, customer_name): (Option<i64>, String) =
            sqlx::query_as("SELECT customer_id, customer_name FROM invoices")
                .fetch_one(&db)
                .await
                .unwrap();
        assert_eq!(customer_id, None);
        assert_eq!(customer_name, "Alza.cz a.s.");
    }
}
