//! Faktury: tabulky `invoices` a `invoice_items`.
//!
//! - Číslo faktury se přiděluje jako další číslo ve vybrané číselné řadě,
//!   v jedné transakci s vložením faktury. Po vytvoření se řada ani číslo nemění.
//! - K faktuře se ukládá snímek údajů dodavatele (při vytvoření) a odběratele
//!   (při vytvoření a při změně odběratele), pozdější úpravy adresáře se na ni
//!   nepromítnou.
//! - Smazat jde jen poslední fakturu v řadě, její číslo se tím uvolní.
//!
//! Zapisující operace začínají `BEGIN IMMEDIATE` (`db::BEGIN_WRITE`), aby si
//! zámek databáze vzaly hned a dvě souběžná vytvoření nedostala stejné číslo.

use std::{collections::HashMap, str::FromStr};

use anyhow::{Context, anyhow};
use rust_decimal::Decimal;
use shared::{
    Currency, CustomerData, Field, FieldError, FieldErrorKind, Invoice, InvoiceInput, InvoiceItem,
    InvoiceNumber, InvoiceRules, InvoiceSummary, Supplier, ValidationErrors, calc,
    series::{MAX_START_FROM, next_seq},
};
use sqlx::{Row, SqliteConnection, SqlitePool, sqlite::SqliteRow};

use crate::{
    customers,
    db::BEGIN_WRITE,
    error::{AppError, AppResult, Conflict},
    number_series, supplier,
};

/// Desetinné číslo uložené jako text.
fn decimal_column(row: &SqliteRow, column: &str) -> anyhow::Result<Decimal> {
    let text: String = row.try_get(column)?;
    Decimal::from_str(&text).with_context(|| format!("Invalid decimal in {column}: '{text}'"))
}

fn currency_column(row: &SqliteRow) -> anyhow::Result<Currency> {
    let code: String = row.try_get("currency")?;
    Currency::from_code(&code).ok_or_else(|| anyhow!("Unknown currency '{code}'"))
}

fn item_from_row(row: &SqliteRow) -> anyhow::Result<InvoiceItem> {
    let vat_rate = match row.try_get::<Option<String>, _>("vat_rate")? {
        Some(_) => Some(decimal_column(row, "vat_rate")?),
        None => None,
    };
    Ok(InvoiceItem {
        quantity: decimal_column(row, "quantity")?,
        unit: row.try_get("unit")?,
        description: row.try_get("description")?,
        unit_price: decimal_column(row, "unit_price")?,
        vat_rate,
    })
}

fn invoice_from_row(row: &SqliteRow, items: Vec<InvoiceItem>) -> anyhow::Result<Invoice> {
    Ok(Invoice {
        id: row.try_get("id")?,
        series_id: row.try_get("series_id")?,
        number: InvoiceNumber::new(row.try_get("year")?, row.try_get("seq")?),
        customer_id: row.try_get("customer_id")?,
        issue_date: row.try_get("issue_date")?,
        taxable_date: row.try_get("taxable_date")?,
        due_date: row.try_get("due_date")?,
        currency: currency_column(row)?,
        supplier: Supplier {
            name: row.try_get("supplier_name")?,
            street: row.try_get("supplier_street")?,
            city: row.try_get("supplier_city")?,
            postal_code: row.try_get("supplier_postal_code")?,
            ico: row.try_get("supplier_ico")?,
            dic: row.try_get("supplier_dic")?,
            vat_payer: row.try_get("supplier_vat_payer")?,
            bank_account: row.try_get("supplier_bank_account")?,
            registry_note: row.try_get("supplier_registry_note")?,
        },
        customer: CustomerData {
            name: row.try_get("customer_name")?,
            street: row.try_get("customer_street")?,
            city: row.try_get("customer_city")?,
            postal_code: row.try_get("customer_postal_code")?,
            ico: customers::ico_from_db(row.try_get("customer_ico")?),
            dic: row.try_get("customer_dic")?,
        },
        items,
    })
}

/// Položky faktury v uloženém pořadí.
async fn load_items(
    conn: &mut SqliteConnection,
    invoice_id: i64,
) -> anyhow::Result<Vec<InvoiceItem>> {
    let rows = sqlx::query(
        "SELECT quantity, unit, description, unit_price, vat_rate FROM invoice_items
         WHERE invoice_id = ? ORDER BY position",
    )
    .bind(invoice_id)
    .fetch_all(conn)
    .await?;
    rows.iter().map(item_from_row).collect()
}

/// Jedna faktura včetně položek.
pub(crate) async fn find(conn: &mut SqliteConnection, id: i64) -> anyhow::Result<Option<Invoice>> {
    // Sloupce odpovídají `invoice_from_row`.
    let row = sqlx::query(
        "SELECT i.id, i.series_id, s.year, i.seq, i.customer_id,
            i.issue_date, i.taxable_date, i.due_date, i.currency,
            i.supplier_name, i.supplier_street, i.supplier_city, i.supplier_postal_code,
            i.supplier_ico, i.supplier_dic, i.supplier_vat_payer, i.supplier_bank_account,
            i.supplier_registry_note,
            i.customer_name, i.customer_street, i.customer_city, i.customer_postal_code,
            i.customer_ico, i.customer_dic
         FROM invoices i JOIN number_series s ON s.id = i.series_id
         WHERE i.id = ?",
    )
    .bind(id)
    .fetch_optional(&mut *conn)
    .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    let items = load_items(conn, id).await?;
    invoice_from_row(&row, items).map(Some)
}

/// Uloží položky v daném pořadí (pozice od 1).
async fn insert_items(
    conn: &mut SqliteConnection,
    invoice_id: i64,
    items: &[InvoiceItem],
) -> sqlx::Result<()> {
    for (position, item) in (1_i64..).zip(items) {
        sqlx::query(
            "INSERT INTO invoice_items
                (invoice_id, position, quantity, unit, description, unit_price, vat_rate)
             VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(invoice_id)
        .bind(position)
        .bind(item.quantity.to_string())
        .bind(&item.unit)
        .bind(&item.description)
        .bind(item.unit_price.to_string())
        .bind(item.vat_rate.map(|rate| rate.to_string()))
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

fn not_found(id: i64) -> AppError {
    AppError::NotFound(format!("Invoice {id} not found"))
}

fn field_error(field: Field, kind: FieldErrorKind) -> FieldError {
    FieldError { field, kind }
}

/// Spojí chyby odkazů (řada, odběratel) s chybami validace. Odkazy jsou
/// ve formuláři nahoře, proto jdou první.
fn check(
    mut reference_errors: Vec<FieldError>,
    validation: Result<(), ValidationErrors>,
) -> AppResult<()> {
    if let Err(errors) = validation {
        reference_errors.extend(errors.0);
    }
    if reference_errors.is_empty() {
        Ok(())
    } else {
        Err(AppError::Validation(ValidationErrors(reference_errors)))
    }
}

/// Přehled faktur, nejnovější nahoře. `series` omezí přehled na jednu
/// číselnou řadu.
pub async fn list(db: &SqlitePool, series: Option<i64>) -> AppResult<Vec<InvoiceSummary>> {
    let mut conn = db.acquire().await?;

    let item_rows = sqlx::query(
        "SELECT invoice_id, quantity, unit, description, unit_price, vat_rate
         FROM invoice_items
         WHERE ?1 IS NULL OR invoice_id IN (SELECT id FROM invoices WHERE series_id = ?1)
         ORDER BY invoice_id, position",
    )
    .bind(series)
    .fetch_all(&mut *conn)
    .await?;
    let mut items: HashMap<i64, Vec<InvoiceItem>> = HashMap::new();
    for row in &item_rows {
        let invoice_id: i64 = row.try_get("invoice_id")?;
        items
            .entry(invoice_id)
            .or_default()
            .push(item_from_row(row)?);
    }

    let rows = sqlx::query(
        "SELECT i.id, s.year, i.seq, i.customer_name, i.issue_date, i.due_date, i.currency,
            i.supplier_vat_payer,
            i.seq = (SELECT MAX(seq) FROM invoices WHERE series_id = i.series_id) AS deletable
         FROM invoices i JOIN number_series s ON s.id = i.series_id
         WHERE ?1 IS NULL OR i.series_id = ?1
         ORDER BY s.year DESC, i.seq DESC",
    )
    .bind(series)
    .fetch_all(&mut *conn)
    .await?;

    let summaries = rows
        .iter()
        .map(|row| -> anyhow::Result<InvoiceSummary> {
            let id: i64 = row.try_get("id")?;
            let vat_payer: bool = row.try_get("supplier_vat_payer")?;
            let items = items.get(&id).map(Vec::as_slice).unwrap_or_default();
            Ok(InvoiceSummary {
                id,
                number: InvoiceNumber::new(row.try_get("year")?, row.try_get("seq")?),
                customer_name: row.try_get("customer_name")?,
                issue_date: row.try_get("issue_date")?,
                due_date: row.try_get("due_date")?,
                currency: currency_column(row)?,
                total_with_vat: calc::totals(items, vat_payer).total_with_vat,
                deletable: row.try_get("deletable")?,
            })
        })
        .collect::<anyhow::Result<Vec<_>>>()?;

    Ok(summaries)
}

/// Jedna faktura včetně položek, neexistující je chyba.
pub async fn get(db: &SqlitePool, id: i64) -> AppResult<Invoice> {
    let mut conn = db.acquire().await?;
    find(&mut conn, id).await?.ok_or_else(|| not_found(id))
}

/// Vytvoří fakturu: přidělí další číslo ve vybrané řadě a uloží snímky
/// údajů dodavatele a odběratele.
pub async fn create(db: &SqlitePool, input: InvoiceInput) -> AppResult<Invoice> {
    let mut tx = db.begin_with(BEGIN_WRITE).await?;

    let supplier = supplier::load(&mut *tx)
        .await?
        .ok_or(Conflict::SupplierMissing)?;
    if supplier.validate().is_err() {
        return Err(Conflict::SupplierIncomplete.into());
    }
    let input = input.normalized(supplier.vat_payer);
    let rules = InvoiceRules {
        vat_payer: supplier.vat_payer,
        creating: true,
    };

    let mut reference_errors = Vec::new();
    let series = match input.series_id {
        Some(series_id) => number_series::find(&mut tx, series_id).await?,
        None => None,
    };
    if input.series_id.is_some() && series.is_none() {
        reference_errors.push(field_error(Field::Series, FieldErrorKind::NotFound));
    }
    let customer = match input.customer_id {
        Some(customer_id) => customers::find(&mut *tx, customer_id).await?,
        None => None,
    };
    if input.customer_id.is_some() && customer.is_none() {
        reference_errors.push(field_error(Field::Customer, FieldErrorKind::NotFound));
    }
    check(reference_errors, input.validate(rules))?;
    let (Some(series), Some(customer)) = (series, customer) else {
        unreachable!("validation requires series and customer");
    };

    let seq = next_seq(series.last_seq, series.start_from);
    if seq > MAX_START_FROM {
        return Err(Conflict::SeriesFull { year: series.year }.into());
    }

    let id = sqlx::query(
        "INSERT INTO invoices (
            series_id, seq, customer_id, issue_date, taxable_date, due_date, currency,
            supplier_name, supplier_street, supplier_city, supplier_postal_code, supplier_ico,
            supplier_dic, supplier_vat_payer, supplier_bank_account, supplier_registry_note,
            customer_name, customer_street, customer_city, customer_postal_code, customer_ico,
            customer_dic
        ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(series.id)
    .bind(seq)
    .bind(customer.id)
    .bind(input.issue_date)
    .bind(input.taxable_date)
    .bind(input.due_date)
    .bind(input.currency.code())
    .bind(&supplier.name)
    .bind(&supplier.street)
    .bind(&supplier.city)
    .bind(&supplier.postal_code)
    .bind(&supplier.ico)
    .bind(&supplier.dic)
    .bind(supplier.vat_payer)
    .bind(&supplier.bank_account)
    .bind(&supplier.registry_note)
    .bind(&customer.data.name)
    .bind(&customer.data.street)
    .bind(&customer.data.city)
    .bind(&customer.data.postal_code)
    .bind(customers::ico_to_db(&customer.data.ico))
    .bind(&customer.data.dic)
    .execute(&mut *tx)
    .await?
    .last_insert_rowid();
    insert_items(&mut tx, id, &input.items).await?;

    let invoice = find(&mut tx, id)
        .await?
        .ok_or_else(|| anyhow!("Inserted invoice {id} not found"))?;
    tx.commit().await?;

    tracing::info!(
        invoice_id = id,
        number = %invoice.number,
        customer_id = customer.id,
        items = invoice.items.len(),
        "Invoice created"
    );
    Ok(invoice)
}

/// Úprava faktury. Řada, číslo a snímek dodavatele se nemění, snímek
/// odběratele jen při změně odběratele. `series_id` ve vstupu se ignoruje.
pub async fn update(db: &SqlitePool, id: i64, input: InvoiceInput) -> AppResult<Invoice> {
    let mut tx = db.begin_with(BEGIN_WRITE).await?;
    let existing = find(&mut tx, id).await?.ok_or_else(|| not_found(id))?;

    let vat_payer = existing.supplier.vat_payer;
    let input = input.normalized(vat_payer);
    let rules = InvoiceRules {
        vat_payer,
        creating: false,
    };

    // Jiný odběratel → nový snímek. Beze změny (nebo `None`) → ponechat stávající.
    let mut reference_errors = Vec::new();
    let mut customer_id = existing.customer_id;
    let mut customer = existing.customer.clone();
    if let Some(new_id) = input
        .customer_id
        .filter(|new_id| Some(*new_id) != existing.customer_id)
    {
        match customers::find(&mut *tx, new_id).await? {
            Some(found) => {
                customer_id = Some(found.id);
                customer = found.data;
            }
            None => reference_errors.push(field_error(Field::Customer, FieldErrorKind::NotFound)),
        }
    }
    check(reference_errors, input.validate(rules))?;

    sqlx::query(
        "UPDATE invoices SET
            customer_id = ?, issue_date = ?, taxable_date = ?, due_date = ?, currency = ?,
            customer_name = ?, customer_street = ?, customer_city = ?, customer_postal_code = ?,
            customer_ico = ?, customer_dic = ?,
            updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
         WHERE id = ?",
    )
    .bind(customer_id)
    .bind(input.issue_date)
    .bind(input.taxable_date)
    .bind(input.due_date)
    .bind(input.currency.code())
    .bind(&customer.name)
    .bind(&customer.street)
    .bind(&customer.city)
    .bind(&customer.postal_code)
    .bind(customers::ico_to_db(&customer.ico))
    .bind(&customer.dic)
    .bind(id)
    .execute(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM invoice_items WHERE invoice_id = ?")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    insert_items(&mut tx, id, &input.items).await?;

    let invoice = find(&mut tx, id).await?.ok_or_else(|| not_found(id))?;
    tx.commit().await?;

    tracing::info!(
        invoice_id = id,
        number = %invoice.number,
        customer_changed = customer_id != existing.customer_id,
        items = invoice.items.len(),
        "Invoice updated"
    );
    Ok(invoice)
}

/// Smaže fakturu, jen poslední v její řadě. Její číslo se tím uvolní.
pub async fn delete(db: &SqlitePool, id: i64) -> AppResult<()> {
    let mut tx = db.begin_with(BEGIN_WRITE).await?;
    let row: Option<(i64, u32, i32, u32)> = sqlx::query_as(
        "SELECT i.series_id, i.seq, s.year,
            (SELECT MAX(seq) FROM invoices WHERE series_id = i.series_id)
         FROM invoices i JOIN number_series s ON s.id = i.series_id
         WHERE i.id = ?",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    let (series_id, seq, year, max_seq) = row.ok_or_else(|| not_found(id))?;
    if seq != max_seq {
        return Err(Conflict::NotLastInvoice.into());
    }

    // Položky smaže databáze kaskádou.
    sqlx::query("DELETE FROM invoices WHERE id = ?")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;

    tracing::info!(
        invoice_id = id,
        series_id,
        number = %InvoiceNumber::new(year, seq),
        "Invoice deleted"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        customers::tests::{alza, ministry},
        test_util::{insert_series, test_db},
    };
    use shared::{DEFAULT_REGISTRY_NOTE, ItemField};
    use time::macros::date;

    fn d(s: &str) -> Decimal {
        Decimal::from_str(s).unwrap()
    }

    fn supplier(vat_payer: bool) -> Supplier {
        Supplier {
            name: "Jan Novák".into(),
            street: "Dlouhá 1".into(),
            city: "Praha".into(),
            postal_code: "110 00".into(),
            ico: "27082440".into(),
            dic: vat_payer.then(|| "CZ8001011234".into()),
            vat_payer,
            bank_account: "19-2000145399/0800".into(),
            registry_note: DEFAULT_REGISTRY_NOTE.into(),
        }
    }

    fn item(quantity: &str, description: &str, unit_price: &str, vat_rate: &str) -> InvoiceItem {
        InvoiceItem {
            quantity: d(quantity),
            unit: "hod".into(),
            description: description.into(),
            unit_price: d(unit_price),
            vat_rate: Some(d(vat_rate)),
        }
    }

    fn input(series_id: i64, customer_id: i64) -> InvoiceInput {
        InvoiceInput {
            series_id: Some(series_id),
            customer_id: Some(customer_id),
            issue_date: date!(2026 - 10 - 23),
            taxable_date: Some(date!(2026 - 10 - 23)),
            due_date: date!(2026 - 11 - 06),
            currency: Currency::CZK,
            items: vec![
                item("10", "Programování", "1000", "21"),
                item("1", "Sleva", "-500", "21"),
            ],
        }
    }

    /// Databáze s vyplněnými údaji dodavatele, dvěma odběrateli a řadou 2026.
    struct Fixture {
        db: SqlitePool,
        series_id: i64,
        alza_id: i64,
        ministry_id: i64,
    }

    async fn fixture(vat_payer: bool) -> Fixture {
        let db = test_db().await;
        supplier::store(&db, &supplier(vat_payer)).await.unwrap();
        let alza_id = customers::insert(&db, &alza()).await.unwrap();
        let ministry_id = customers::insert(&db, &ministry()).await.unwrap();
        let series_id = insert_series(&db, 2026).await;
        Fixture {
            db,
            series_id,
            alza_id,
            ministry_id,
        }
    }

    fn field_errors<T: std::fmt::Debug>(result: AppResult<T>) -> Vec<(Field, FieldErrorKind)> {
        match result {
            Err(AppError::Validation(errors)) => {
                errors.0.into_iter().map(|e| (e.field, e.kind)).collect()
            }
            other => panic!("expected validation error, got {other:?}"),
        }
    }

    async fn invoice_count(db: &SqlitePool) -> i64 {
        let (count,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM invoices")
            .fetch_one(db)
            .await
            .unwrap();
        count
    }

    #[tokio::test]
    async fn creates_invoice_with_next_number_and_snapshots() {
        let f = fixture(true).await;
        sqlx::query("UPDATE number_series SET start_from = 15")
            .execute(&f.db)
            .await
            .unwrap();

        let invoice = create(&f.db, input(f.series_id, f.alza_id)).await.unwrap();
        assert_eq!(invoice.number.to_string(), "26-015");
        assert_eq!(invoice.series_id, f.series_id);
        assert_eq!(invoice.customer_id, Some(f.alza_id));
        assert_eq!(invoice.supplier, supplier(true));
        assert_eq!(invoice.customer, alza());
        assert_eq!(invoice.taxable_date, Some(date!(2026 - 10 - 23)));
        assert_eq!(invoice.items, input(f.series_id, f.alza_id).items);
        assert_eq!(get(&f.db, invoice.id).await.unwrap(), invoice);

        let second = create(&f.db, input(f.series_id, f.ministry_id))
            .await
            .unwrap();
        assert_eq!(second.number.to_string(), "26-016");
        assert_eq!(second.customer, ministry());
    }

    /// Souběžná vytvoření (víc spojení z poolu, víc vláken) nesmí dostat
    /// stejné číslo: hlídá to `BEGIN IMMEDIATE` v `create`.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn concurrent_creates_get_distinct_numbers() {
        let f = fixture(true).await;
        let tasks: Vec<_> = (0..20)
            .map(|_| {
                let db = f.db.clone();
                let input = input(f.series_id, f.alza_id);
                tokio::spawn(async move { create(&db, input).await })
            })
            .collect();
        let mut numbers = Vec::new();
        for task in tasks {
            let invoice = task.await.unwrap().unwrap();
            assert_eq!(invoice.items.len(), 2);
            numbers.push(invoice.number.seq);
        }
        numbers.sort_unstable();
        assert_eq!(numbers, (1..=20).collect::<Vec<u32>>());
        assert_eq!(invoice_count(&f.db).await, 20);
    }

    #[tokio::test]
    async fn customer_without_ico_is_snapshotted() {
        let f = fixture(true).await;
        let foreign = CustomerData {
            ico: None,
            dic: Some("DE123456789".into()),
            ..alza()
        };
        let foreign_id = customers::insert(&f.db, &foreign).await.unwrap();
        let invoice = create(&f.db, input(f.series_id, foreign_id)).await.unwrap();
        assert_eq!(invoice.customer, foreign);
        assert_eq!(get(&f.db, invoice.id).await.unwrap().customer.ico, None);
    }

    #[tokio::test]
    async fn numbers_are_per_series() {
        let f = fixture(true).await;
        let s2027 = insert_series(&f.db, 2027).await;
        let a = create(&f.db, input(f.series_id, f.alza_id)).await.unwrap();
        let b = create(&f.db, input(s2027, f.alza_id)).await.unwrap();
        let c = create(&f.db, input(f.series_id, f.alza_id)).await.unwrap();
        assert_eq!(a.number.to_string(), "26-001");
        assert_eq!(b.number.to_string(), "27-001");
        assert_eq!(c.number.to_string(), "26-002");
    }

    #[tokio::test]
    async fn requires_supplier_details() {
        let db = test_db().await;
        let customer_id = customers::insert(&db, &alza()).await.unwrap();
        let series_id = insert_series(&db, 2026).await;

        let result = create(&db, input(series_id, customer_id)).await;
        assert!(matches!(
            result,
            Err(AppError::Conflict(Conflict::SupplierMissing))
        ));
        assert_eq!(invoice_count(&db).await, 0);

        // Údaje uložené dřív bez kontroly DIČ (plátce bez DIČ).
        let incomplete = Supplier {
            dic: None,
            ..supplier(true)
        };
        supplier::store(&db, &incomplete).await.unwrap();
        let result = create(&db, input(series_id, customer_id)).await;
        assert!(matches!(
            result,
            Err(AppError::Conflict(Conflict::SupplierIncomplete))
        ));
        assert_eq!(invoice_count(&db).await, 0);
    }

    #[tokio::test]
    async fn rejects_invalid_input_with_field_errors() {
        let f = fixture(true).await;
        let mut bad = input(999, 998);
        bad.taxable_date = None;
        bad.due_date = date!(2026 - 10 - 01);
        bad.items[1].description = "  ".into();
        bad.items[1].vat_rate = None;

        assert_eq!(
            field_errors(create(&f.db, bad).await),
            [
                (Field::Series, FieldErrorKind::NotFound),
                (Field::Customer, FieldErrorKind::NotFound),
                (Field::TaxableDate, FieldErrorKind::Required),
                (Field::DueDate, FieldErrorKind::DueBeforeIssue),
                (
                    Field::Item {
                        index: 1,
                        field: ItemField::Description
                    },
                    FieldErrorKind::Required
                ),
                (
                    Field::Item {
                        index: 1,
                        field: ItemField::VatRate
                    },
                    FieldErrorKind::Required
                ),
            ]
        );

        let mut empty = input(f.series_id, f.alza_id);
        empty.series_id = None;
        empty.customer_id = None;
        empty.items.clear();
        assert_eq!(
            field_errors(create(&f.db, empty).await),
            [
                (Field::Series, FieldErrorKind::Required),
                (Field::Customer, FieldErrorKind::Required),
                (Field::Items, FieldErrorKind::NoItems),
            ]
        );
        assert_eq!(invoice_count(&f.db).await, 0);
    }

    #[tokio::test]
    async fn non_payer_invoice_has_no_vat() {
        let f = fixture(false).await;
        // Formulář by neplátci sazby ani DUZP nevyplnil, uložení je pro jistotu zahodí.
        let invoice = create(&f.db, input(f.series_id, f.alza_id)).await.unwrap();
        assert_eq!(invoice.taxable_date, None);
        assert!(invoice.items.iter().all(|item| item.vat_rate.is_none()));
        assert!(!invoice.supplier.vat_payer);

        let mut no_vat = input(f.series_id, f.alza_id);
        no_vat.taxable_date = None;
        for item in &mut no_vat.items {
            item.vat_rate = None;
        }
        create(&f.db, no_vat).await.unwrap();

        let summaries = list(&f.db, None).await.unwrap();
        // 10 × 1000 − 500, bez DPH.
        assert!(summaries.iter().all(|s| s.total_with_vat == d("9500")));
    }

    #[tokio::test]
    async fn snapshots_survive_later_changes() {
        let f = fixture(true).await;
        let invoice = create(&f.db, input(f.series_id, f.alza_id)).await.unwrap();

        // Změna Mých údajů i odběratele v adresáři.
        let mut changed_supplier = supplier(true);
        changed_supplier.street = "Krátká 2".into();
        supplier::store(&f.db, &changed_supplier).await.unwrap();
        let mut changed_alza = alza();
        changed_alza.name = "Alza.cz a.s. (nový název)".into();
        customers::update(&f.db, f.alza_id, changed_alza.clone())
            .await
            .unwrap();

        assert_eq!(get(&f.db, invoice.id).await.unwrap(), invoice);

        // Úprava se stejným odběratelem nemění žádný snímek, řadu ani číslo.
        let s2027 = insert_series(&f.db, 2027).await;
        let mut edit = input(s2027, f.alza_id);
        edit.items = vec![item("2", "Konzultace", "1500", "12")];
        edit.issue_date = date!(2026 - 10 - 24);
        let updated = update(&f.db, invoice.id, edit.clone()).await.unwrap();
        assert_eq!(updated.number, invoice.number);
        assert_eq!(updated.series_id, f.series_id);
        assert_eq!(updated.supplier, supplier(true));
        assert_eq!(updated.customer, alza());
        assert_eq!(updated.issue_date, date!(2026 - 10 - 24));
        assert_eq!(updated.items, edit.items);

        // Změna odběratele pořídí nový snímek z adresáře.
        let mut switch = edit.clone();
        switch.customer_id = Some(f.ministry_id);
        let switched = update(&f.db, invoice.id, switch).await.unwrap();
        assert_eq!(switched.customer_id, Some(f.ministry_id));
        assert_eq!(switched.customer, ministry());

        // A zpět na Alzu: teď už s novým názvem z adresáře.
        let back = update(&f.db, invoice.id, edit).await.unwrap();
        assert_eq!(back.customer, changed_alza);
        assert_eq!(back.supplier, supplier(true));
    }

    #[tokio::test]
    async fn editing_invoice_of_deleted_customer_keeps_snapshot() {
        let f = fixture(true).await;
        let invoice = create(&f.db, input(f.series_id, f.alza_id)).await.unwrap();
        customers::delete(&f.db, f.alza_id).await.unwrap();

        let mut edit = input(f.series_id, f.alza_id);
        edit.customer_id = None;
        edit.due_date = date!(2026 - 11 - 22);
        let updated = update(&f.db, invoice.id, edit).await.unwrap();
        assert_eq!(updated.customer_id, None);
        assert_eq!(updated.customer, alza());
        assert_eq!(updated.due_date, date!(2026 - 11 - 22));

        // Odkaz na smazaného odběratele je chyba pole.
        assert_eq!(
            field_errors(update(&f.db, invoice.id, input(f.series_id, f.alza_id)).await),
            [(Field::Customer, FieldErrorKind::NotFound)]
        );
    }

    #[tokio::test]
    async fn invalid_update_changes_nothing() {
        let f = fixture(true).await;
        let invoice = create(&f.db, input(f.series_id, f.alza_id)).await.unwrap();
        let mut bad = input(f.series_id, f.ministry_id);
        bad.items[0].quantity = Decimal::ZERO;
        assert_eq!(
            field_errors(update(&f.db, invoice.id, bad).await),
            [(
                Field::Item {
                    index: 0,
                    field: ItemField::Quantity
                },
                FieldErrorKind::Zero
            )]
        );
        assert_eq!(get(&f.db, invoice.id).await.unwrap(), invoice);
    }

    #[tokio::test]
    async fn lists_newest_first_with_totals_and_filter() {
        let f = fixture(true).await;
        let s2025 = insert_series(&f.db, 2025).await;
        let a = create(&f.db, input(f.series_id, f.alza_id)).await.unwrap();
        let b = create(&f.db, input(f.series_id, f.ministry_id))
            .await
            .unwrap();
        let old = create(&f.db, input(s2025, f.alza_id)).await.unwrap();

        let all = list(&f.db, None).await.unwrap();
        let numbers: Vec<_> = all.iter().map(|s| s.number.to_string()).collect();
        assert_eq!(numbers, ["26-002", "26-001", "25-001"]);
        assert_eq!(all[0].id, b.id);
        assert_eq!(all[0].customer_name, "Ministerstvo financí");
        assert_eq!(all[0].issue_date, date!(2026 - 10 - 23));
        assert_eq!(all[0].due_date, date!(2026 - 11 - 06));
        // (10 × 1000 − 500) × 1,21
        assert_eq!(all[0].total_with_vat, d("11495.00"));
        // Smazat jde jen poslední fakturu v každé řadě.
        let deletable: Vec<_> = all.iter().map(|s| s.deletable).collect();
        assert_eq!(deletable, [true, false, true]);

        let only_2026 = list(&f.db, Some(f.series_id)).await.unwrap();
        let ids: Vec<_> = only_2026.iter().map(|s| s.id).collect();
        assert_eq!(ids, [b.id, a.id]);
        let only_2025 = list(&f.db, Some(s2025)).await.unwrap();
        assert_eq!(only_2025.len(), 1);
        assert_eq!(only_2025[0].id, old.id);
        assert!(list(&f.db, Some(999)).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn only_last_invoice_in_series_can_be_deleted() {
        let f = fixture(true).await;
        let first = create(&f.db, input(f.series_id, f.alza_id)).await.unwrap();
        let second = create(&f.db, input(f.series_id, f.alza_id)).await.unwrap();

        assert!(matches!(
            delete(&f.db, first.id).await,
            Err(AppError::Conflict(Conflict::NotLastInvoice))
        ));

        delete(&f.db, second.id).await.unwrap();
        let (items,): (i64,) =
            sqlx::query_as("SELECT COUNT(*) FROM invoice_items WHERE invoice_id = ?")
                .bind(second.id)
                .fetch_one(&f.db)
                .await
                .unwrap();
        assert_eq!(items, 0);

        // Uvolněné číslo dostane další faktura.
        let again = create(&f.db, input(f.series_id, f.alza_id)).await.unwrap();
        assert_eq!(again.number.to_string(), "26-002");
        assert!(
            list(&f.db, None)
                .await
                .unwrap()
                .iter()
                .any(|s| s.id == again.id && s.deletable)
        );
    }

    #[tokio::test]
    async fn full_series_is_conflict() {
        let f = fixture(true).await;
        sqlx::query("UPDATE number_series SET start_from = ?")
            .bind(MAX_START_FROM)
            .execute(&f.db)
            .await
            .unwrap();
        let last = create(&f.db, input(f.series_id, f.alza_id)).await.unwrap();
        assert_eq!(last.number.seq, MAX_START_FROM);

        assert!(matches!(
            create(&f.db, input(f.series_id, f.alza_id)).await,
            Err(AppError::Conflict(Conflict::SeriesFull { year: 2026 }))
        ));
    }

    #[tokio::test]
    async fn missing_invoice_is_not_found() {
        let f = fixture(true).await;
        let Err(AppError::NotFound(message)) = get(&f.db, 42).await else {
            panic!("expected not found");
        };
        assert_eq!(message, "Invoice 42 not found");
        assert!(matches!(
            delete(&f.db, 42).await,
            Err(AppError::NotFound(_))
        ));
        assert!(matches!(
            update(&f.db, 42, input(f.series_id, f.alza_id)).await,
            Err(AppError::NotFound(_))
        ));
    }

    #[tokio::test]
    async fn series_with_created_invoice_is_protected() {
        let f = fixture(true).await;
        create(&f.db, input(f.series_id, f.alza_id)).await.unwrap();
        assert!(matches!(
            number_series::delete(&f.db, f.series_id).await,
            Err(AppError::Conflict(Conflict::SeriesInUse))
        ));
    }
}
