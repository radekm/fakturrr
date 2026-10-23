//! Pomůcky pro testy API: aplikace nad databází v paměti a volání routeru.

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode, header},
};
use sqlx::SqlitePool;
use tower::ServiceExt;

use crate::{ares::AresClient, db, routes};

pub struct TestApp {
    pub router: Router,
    pub db: SqlitePool,
}

/// Aplikace s ARES na adrese, kde nic neposlouchá.
pub async fn test_app() -> TestApp {
    test_app_with_ares("http://127.0.0.1:9").await
}

pub async fn test_app_with_ares(ares_url: &str) -> TestApp {
    let db = db::connect_to("sqlite::memory:").await.unwrap();
    let state = routes::AppState {
        db: db.clone(),
        ares: AresClient::new(ares_url).unwrap(),
    };
    let router = routes::router(state, "nonexistent".as_ref());
    TestApp { router, db }
}

/// Pošle požadavek (volitelně s JSON tělem), vrací stavový kód a tělo odpovědi.
pub async fn call(
    router: &Router,
    method: Method,
    uri: &str,
    json: Option<String>,
) -> (StatusCode, Vec<u8>) {
    let mut request = Request::builder().method(method).uri(uri);
    if json.is_some() {
        request = request.header(header::CONTENT_TYPE, "application/json");
    }
    let request = request
        .body(json.map(Body::from).unwrap_or_else(Body::empty))
        .unwrap();
    let response = router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (status, bytes.to_vec())
}

/// Založí číselnou řadu přímo v databázi, vrací její id.
pub async fn insert_series(db: &SqlitePool, year: i32) -> i64 {
    sqlx::query("INSERT INTO number_series (year) VALUES (?)")
        .bind(year)
        .execute(db)
        .await
        .unwrap()
        .last_insert_rowid()
}

/// Vloží minimální fakturu přímo do databáze (bez položek a bez kontrol API),
/// vrací její id. Hodí se pro testy, které potřebují jen existující fakturu.
pub async fn insert_invoice(
    db: &SqlitePool,
    series_id: i64,
    seq: u32,
    customer_id: Option<i64>,
) -> i64 {
    try_insert_invoice(db, series_id, seq, customer_id)
        .await
        .unwrap()
}

pub async fn try_insert_invoice(
    db: &SqlitePool,
    series_id: i64,
    seq: u32,
    customer_id: Option<i64>,
) -> sqlx::Result<i64> {
    let result = sqlx::query(
        "INSERT INTO invoices (
            series_id, seq, customer_id, issue_date, due_date, currency,
            supplier_name, supplier_street, supplier_city, supplier_postal_code, supplier_ico,
            supplier_vat_payer, supplier_bank_account, supplier_registry_note,
            customer_name, customer_street, customer_city, customer_postal_code, customer_ico
        ) VALUES (?, ?, ?, '2026-10-22', '2026-11-05', 'CZK',
            'Jan Novák', 'Dlouhá 1', 'Praha', '110 00', '27082440',
            0, '19-2000145399/0800', 'Fyzická osoba zapsaná v živnostenském rejstříku',
            'Alza.cz a.s.', 'Jankovcova 1522/53', 'Praha 7', '170 00', '27082440')",
    )
    .bind(series_id)
    .bind(seq)
    .bind(customer_id)
    .execute(db)
    .await?;
    Ok(result.last_insert_rowid())
}
