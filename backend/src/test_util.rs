//! Pomůcky pro testy: databáze v paměti a vložení dat přímo do databáze.

use sqlx::SqlitePool;

use crate::db;

/// Prázdná databáze v paměti s provedenými migracemi.
pub async fn test_db() -> SqlitePool {
    db::connect_to("sqlite::memory:").await.unwrap()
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

/// Vloží minimální fakturu přímo do databáze (bez položek a bez kontrol),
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
