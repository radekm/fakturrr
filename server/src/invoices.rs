//! Faktury: tabulky `invoices` a `invoice_items`.
//!
//! - Číslo faktury přiděluje server jako další číslo ve vybrané číselné řadě,
//!   v jedné transakci s vložením faktury. Po vytvoření se řada ani číslo nemění.
//! - K faktuře se ukládá snímek údajů dodavatele (při vytvoření) a odběratele
//!   (při vytvoření a při změně odběratele), pozdější úpravy adresáře se na ni
//!   nepromítnou.
//! - Smazat jde jen poslední fakturu v řadě, její číslo se tím uvolní.
//!
//! Zapisující operace začínají `BEGIN IMMEDIATE`, aby si zámek databáze vzaly
//! hned a dvě souběžná vytvoření nedostala stejné číslo.

use std::{collections::HashMap, str::FromStr};

use anyhow::{Context, anyhow};
use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use rust_decimal::Decimal;
use serde::Deserialize;
use shared::{
    Currency, CustomerData, Field, FieldError, FieldErrorKind, Invoice, InvoiceInput, InvoiceItem,
    InvoiceNumber, InvoiceRules, InvoiceSummary, Supplier, ValidationErrors, calc,
    series::{MAX_START_FROM, next_seq},
};
use sqlx::{Row, SqliteConnection, sqlite::SqliteRow};

use crate::{
    customers,
    error::{AppError, AppResult},
    number_series,
    routes::AppState,
    supplier,
};

/// Začátek zapisující transakce, viz dokumentace modulu.
const BEGIN_WRITE: &str = "BEGIN IMMEDIATE";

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
            ico: row.try_get("customer_ico")?,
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
pub async fn find(conn: &mut SqliteConnection, id: i64) -> anyhow::Result<Option<Invoice>> {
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

#[derive(Debug, Deserialize)]
pub struct ListQuery {
    /// Jen faktury z dané číselné řady.
    series: Option<i64>,
}

/// `GET /api/invoices?series=<id>` – přehled, nejnovější nahoře.
pub async fn list_invoices(
    State(state): State<AppState>,
    Query(query): Query<ListQuery>,
) -> AppResult<Json<Vec<InvoiceSummary>>> {
    let mut conn = state.db.acquire().await?;

    let item_rows = sqlx::query(
        "SELECT invoice_id, quantity, unit, description, unit_price, vat_rate
         FROM invoice_items
         WHERE ?1 IS NULL OR invoice_id IN (SELECT id FROM invoices WHERE series_id = ?1)
         ORDER BY invoice_id, position",
    )
    .bind(query.series)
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
    .bind(query.series)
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

    Ok(Json(summaries))
}

/// `GET /api/invoices/{id}`
pub async fn get_invoice(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Json<Invoice>> {
    let mut conn = state.db.acquire().await?;
    find(&mut conn, id)
        .await?
        .map(Json)
        .ok_or_else(|| not_found(id))
}

/// `POST /api/invoices` – přidělí číslo, uloží snímky údajů, vrací `201` a fakturu.
pub async fn create_invoice(
    State(state): State<AppState>,
    Json(input): Json<InvoiceInput>,
) -> AppResult<(StatusCode, Json<Invoice>)> {
    let mut tx = state.db.begin_with(BEGIN_WRITE).await?;

    let supplier = supplier::load(&mut *tx)
        .await?
        .ok_or_else(|| AppError::Conflict("Supplier details are not filled in yet".to_string()))?;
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
        return Err(AppError::Conflict(format!(
            "Number series {} has no free numbers left",
            series.year
        )));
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
    .bind(&customer.data.ico)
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
    Ok((StatusCode::CREATED, Json(invoice)))
}

/// `PUT /api/invoices/{id}` – úprava. Řada, číslo a snímek dodavatele se nemění,
/// snímek odběratele jen při změně odběratele.
pub async fn update_invoice(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(input): Json<InvoiceInput>,
) -> AppResult<Json<Invoice>> {
    let mut tx = state.db.begin_with(BEGIN_WRITE).await?;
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
    .bind(&customer.ico)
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
    Ok(Json(invoice))
}

/// `DELETE /api/invoices/{id}` – jen poslední faktura v řadě, vrací `204`.
pub async fn delete_invoice(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<StatusCode> {
    let mut tx = state.db.begin_with(BEGIN_WRITE).await?;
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
        return Err(AppError::Conflict(
            "Only the last invoice in its number series can be deleted".to_string(),
        ));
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
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::{TestApp, call, insert_series, test_app};
    use axum::http::Method;
    use shared::{DEFAULT_REGISTRY_NOTE, ErrorResponse, ItemField};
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

    /// Aplikace s vyplněnými údaji dodavatele, dvěma odběrateli a řadou 2026.
    struct Fixture {
        app: TestApp,
        series_id: i64,
        alza_id: i64,
        ministry_id: i64,
    }

    async fn fixture(vat_payer: bool) -> Fixture {
        let app = test_app().await;
        supplier::save(&app.db, &supplier(vat_payer)).await.unwrap();
        let alza_id = customers::insert(&app.db, &alza()).await.unwrap();
        let ministry_id = customers::insert(&app.db, &ministry()).await.unwrap();
        let series_id = insert_series(&app.db, 2026).await;
        Fixture {
            app,
            series_id,
            alza_id,
            ministry_id,
        }
    }

    fn json<T: serde::Serialize>(value: &T) -> Option<String> {
        Some(serde_json::to_string(value).unwrap())
    }

    async fn create(app: &TestApp, input: &InvoiceInput) -> Invoice {
        let (status, body) = call(&app.router, Method::POST, "/api/invoices", json(input)).await;
        assert_eq!(
            status,
            StatusCode::CREATED,
            "{}",
            String::from_utf8_lossy(&body)
        );
        serde_json::from_slice(&body).unwrap()
    }

    async fn get(app: &TestApp, id: i64) -> Invoice {
        let (status, body) = call(
            &app.router,
            Method::GET,
            &format!("/api/invoices/{id}"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        serde_json::from_slice(&body).unwrap()
    }

    async fn list(app: &TestApp, query: &str) -> Vec<InvoiceSummary> {
        let (status, body) = call(
            &app.router,
            Method::GET,
            &format!("/api/invoices{query}"),
            None,
        )
        .await;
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

    async fn invoice_count(app: &TestApp) -> i64 {
        let (count,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM invoices")
            .fetch_one(&app.db)
            .await
            .unwrap();
        count
    }

    #[tokio::test]
    async fn creates_invoice_with_next_number_and_snapshots() {
        let f = fixture(true).await;
        sqlx::query("UPDATE number_series SET start_from = 15")
            .execute(&f.app.db)
            .await
            .unwrap();

        let invoice = create(&f.app, &input(f.series_id, f.alza_id)).await;
        assert_eq!(invoice.number.to_string(), "26-015");
        assert_eq!(invoice.series_id, f.series_id);
        assert_eq!(invoice.customer_id, Some(f.alza_id));
        assert_eq!(invoice.supplier, supplier(true));
        assert_eq!(invoice.customer, alza());
        assert_eq!(invoice.taxable_date, Some(date!(2026 - 10 - 23)));
        assert_eq!(invoice.items, input(f.series_id, f.alza_id).items);
        assert_eq!(get(&f.app, invoice.id).await, invoice);

        let second = create(&f.app, &input(f.series_id, f.ministry_id)).await;
        assert_eq!(second.number.to_string(), "26-016");
        assert_eq!(second.customer, ministry());
    }

    #[tokio::test]
    async fn numbers_are_per_series() {
        let f = fixture(true).await;
        let s2027 = insert_series(&f.app.db, 2027).await;
        let a = create(&f.app, &input(f.series_id, f.alza_id)).await;
        let b = create(&f.app, &input(s2027, f.alza_id)).await;
        let c = create(&f.app, &input(f.series_id, f.alza_id)).await;
        assert_eq!(a.number.to_string(), "26-001");
        assert_eq!(b.number.to_string(), "27-001");
        assert_eq!(c.number.to_string(), "26-002");
    }

    #[tokio::test]
    async fn requires_supplier_details() {
        let app = test_app().await;
        let customer_id = customers::insert(&app.db, &alza()).await.unwrap();
        let series_id = insert_series(&app.db, 2026).await;

        let (status, body) = call(
            &app.router,
            Method::POST,
            "/api/invoices",
            json(&input(series_id, customer_id)),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT);
        let error: ErrorResponse = serde_json::from_slice(&body).unwrap();
        assert_eq!(error.error, "Supplier details are not filled in yet");
        assert_eq!(invoice_count(&app).await, 0);
    }

    #[tokio::test]
    async fn rejects_invalid_input_with_field_errors() {
        let f = fixture(true).await;
        let mut bad = input(999, 998);
        bad.taxable_date = None;
        bad.due_date = date!(2026 - 10 - 01);
        bad.items[1].description = "  ".into();
        bad.items[1].vat_rate = None;

        let (status, body) = call(&f.app.router, Method::POST, "/api/invoices", json(&bad)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(
            field_errors(&body),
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
        let (status, body) = call(&f.app.router, Method::POST, "/api/invoices", json(&empty)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(
            field_errors(&body),
            [
                (Field::Series, FieldErrorKind::Required),
                (Field::Customer, FieldErrorKind::Required),
                (Field::Items, FieldErrorKind::NoItems),
            ]
        );
        assert_eq!(invoice_count(&f.app).await, 0);
    }

    #[tokio::test]
    async fn non_payer_invoice_has_no_vat() {
        let f = fixture(false).await;
        // Klient by neplátci sazby ani DUZP neposlal, server je pro jistotu zahodí.
        let invoice = create(&f.app, &input(f.series_id, f.alza_id)).await;
        assert_eq!(invoice.taxable_date, None);
        assert!(invoice.items.iter().all(|item| item.vat_rate.is_none()));
        assert!(!invoice.supplier.vat_payer);

        let mut no_vat = input(f.series_id, f.alza_id);
        no_vat.taxable_date = None;
        for item in &mut no_vat.items {
            item.vat_rate = None;
        }
        create(&f.app, &no_vat).await;

        let summaries = list(&f.app, "").await;
        // 10 × 1000 − 500, bez DPH.
        assert!(summaries.iter().all(|s| s.total_with_vat == d("9500")));
    }

    #[tokio::test]
    async fn snapshots_survive_later_changes() {
        let f = fixture(true).await;
        let invoice = create(&f.app, &input(f.series_id, f.alza_id)).await;

        // Změna Mých údajů i odběratele v adresáři.
        let mut changed_supplier = supplier(true);
        changed_supplier.street = "Krátká 2".into();
        supplier::save(&f.app.db, &changed_supplier).await.unwrap();
        let mut changed_alza = alza();
        changed_alza.name = "Alza.cz a.s. (nový název)".into();
        customers::update(&f.app.db, f.alza_id, &changed_alza)
            .await
            .unwrap();

        assert_eq!(get(&f.app, invoice.id).await, invoice);

        // Úprava se stejným odběratelem nemění žádný snímek, řadu ani číslo.
        let s2027 = insert_series(&f.app.db, 2027).await;
        let mut edit = input(s2027, f.alza_id);
        edit.items = vec![item("2", "Konzultace", "1500", "12")];
        edit.issue_date = date!(2026 - 10 - 24);
        let url = format!("/api/invoices/{}", invoice.id);
        let (status, body) = call(&f.app.router, Method::PUT, &url, json(&edit)).await;
        assert_eq!(status, StatusCode::OK);
        let updated: Invoice = serde_json::from_slice(&body).unwrap();
        assert_eq!(updated.number, invoice.number);
        assert_eq!(updated.series_id, f.series_id);
        assert_eq!(updated.supplier, supplier(true));
        assert_eq!(updated.customer, alza());
        assert_eq!(updated.issue_date, date!(2026 - 10 - 24));
        assert_eq!(updated.items, edit.items);

        // Změna odběratele pořídí nový snímek z adresáře.
        let mut switch = edit.clone();
        switch.customer_id = Some(f.ministry_id);
        let (_, body) = call(&f.app.router, Method::PUT, &url, json(&switch)).await;
        let switched: Invoice = serde_json::from_slice(&body).unwrap();
        assert_eq!(switched.customer_id, Some(f.ministry_id));
        assert_eq!(switched.customer, ministry());

        // A zpět na Alzu: teď už s novým názvem z adresáře.
        let (_, body) = call(&f.app.router, Method::PUT, &url, json(&edit)).await;
        let back: Invoice = serde_json::from_slice(&body).unwrap();
        assert_eq!(back.customer, changed_alza);
        assert_eq!(back.supplier, supplier(true));
    }

    #[tokio::test]
    async fn editing_invoice_of_deleted_customer_keeps_snapshot() {
        let f = fixture(true).await;
        let invoice = create(&f.app, &input(f.series_id, f.alza_id)).await;
        customers::delete(&f.app.db, f.alza_id).await.unwrap();

        let url = format!("/api/invoices/{}", invoice.id);
        let mut edit = input(f.series_id, f.alza_id);
        edit.customer_id = None;
        edit.due_date = date!(2026 - 11 - 22);
        let (status, body) = call(&f.app.router, Method::PUT, &url, json(&edit)).await;
        assert_eq!(status, StatusCode::OK);
        let updated: Invoice = serde_json::from_slice(&body).unwrap();
        assert_eq!(updated.customer_id, None);
        assert_eq!(updated.customer, alza());
        assert_eq!(updated.due_date, date!(2026 - 11 - 22));

        // Odkaz na smazaného odběratele je chyba pole.
        let (status, body) = call(
            &f.app.router,
            Method::PUT,
            &url,
            json(&input(f.series_id, f.alza_id)),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(
            field_errors(&body),
            [(Field::Customer, FieldErrorKind::NotFound)]
        );
    }

    #[tokio::test]
    async fn invalid_update_changes_nothing() {
        let f = fixture(true).await;
        let invoice = create(&f.app, &input(f.series_id, f.alza_id)).await;
        let mut bad = input(f.series_id, f.ministry_id);
        bad.items[0].quantity = Decimal::ZERO;
        let (status, body) = call(
            &f.app.router,
            Method::PUT,
            &format!("/api/invoices/{}", invoice.id),
            json(&bad),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(
            field_errors(&body),
            [(
                Field::Item {
                    index: 0,
                    field: ItemField::Quantity
                },
                FieldErrorKind::Zero
            )]
        );
        assert_eq!(get(&f.app, invoice.id).await, invoice);
    }

    #[tokio::test]
    async fn lists_newest_first_with_totals_and_filter() {
        let f = fixture(true).await;
        let s2025 = insert_series(&f.app.db, 2025).await;
        let a = create(&f.app, &input(f.series_id, f.alza_id)).await;
        let b = create(&f.app, &input(f.series_id, f.ministry_id)).await;
        let old = create(&f.app, &input(s2025, f.alza_id)).await;

        let all = list(&f.app, "").await;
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

        let only_2026 = list(&f.app, &format!("?series={}", f.series_id)).await;
        let ids: Vec<_> = only_2026.iter().map(|s| s.id).collect();
        assert_eq!(ids, [b.id, a.id]);
        let only_2025 = list(&f.app, &format!("?series={s2025}")).await;
        assert_eq!(only_2025.len(), 1);
        assert_eq!(only_2025[0].id, old.id);
        assert!(list(&f.app, "?series=999").await.is_empty());
    }

    #[tokio::test]
    async fn only_last_invoice_in_series_can_be_deleted() {
        let f = fixture(true).await;
        let first = create(&f.app, &input(f.series_id, f.alza_id)).await;
        let second = create(&f.app, &input(f.series_id, f.alza_id)).await;

        let (status, body) = call(
            &f.app.router,
            Method::DELETE,
            &format!("/api/invoices/{}", first.id),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT);
        let error: ErrorResponse = serde_json::from_slice(&body).unwrap();
        assert_eq!(
            error.error,
            "Only the last invoice in its number series can be deleted"
        );

        let (status, body) = call(
            &f.app.router,
            Method::DELETE,
            &format!("/api/invoices/{}", second.id),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        assert!(body.is_empty());
        let (items,): (i64,) =
            sqlx::query_as("SELECT COUNT(*) FROM invoice_items WHERE invoice_id = ?")
                .bind(second.id)
                .fetch_one(&f.app.db)
                .await
                .unwrap();
        assert_eq!(items, 0);

        // Uvolněné číslo dostane další faktura.
        let again = create(&f.app, &input(f.series_id, f.alza_id)).await;
        assert_eq!(again.number.to_string(), "26-002");
        assert!(
            list(&f.app, "")
                .await
                .iter()
                .any(|s| s.id == again.id && s.deletable)
        );
    }

    #[tokio::test]
    async fn full_series_is_conflict() {
        let f = fixture(true).await;
        sqlx::query("UPDATE number_series SET start_from = ?")
            .bind(MAX_START_FROM)
            .execute(&f.app.db)
            .await
            .unwrap();
        let last = create(&f.app, &input(f.series_id, f.alza_id)).await;
        assert_eq!(last.number.seq, MAX_START_FROM);

        let (status, _) = call(
            &f.app.router,
            Method::POST,
            "/api/invoices",
            json(&input(f.series_id, f.alza_id)),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT);
    }

    #[tokio::test]
    async fn missing_invoice_is_404() {
        let f = fixture(true).await;
        for method in [Method::GET, Method::DELETE] {
            let (status, body) = call(&f.app.router, method, "/api/invoices/42", None).await;
            assert_eq!(status, StatusCode::NOT_FOUND);
            let error: ErrorResponse = serde_json::from_slice(&body).unwrap();
            assert_eq!(error.error, "Invoice 42 not found");
        }
        let (status, _) = call(
            &f.app.router,
            Method::PUT,
            "/api/invoices/42",
            json(&input(f.series_id, f.alza_id)),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn series_with_created_invoice_is_protected() {
        let f = fixture(true).await;
        create(&f.app, &input(f.series_id, f.alza_id)).await;
        let (status, _) = call(
            &f.app.router,
            Method::DELETE,
            &format!("/api/number-series/{}", f.series_id),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT);
    }
}
