//! Připojení k SQLite a migrace schématu.

use std::{str::FromStr, time::Duration};

use anyhow::Context;
use sqlx::{
    SqlitePool,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions},
};

/// Název databázového souboru. Záměrně není v konfiguraci.
pub const DATABASE_FILE: &str = "fakturrr.sqlite";

/// Začátek zapisující transakce. `BEGIN IMMEDIATE` vezme zámek pro zápis
/// hned, ne až při prvním zápisu. Transakce, která nejdřív čte a pak zapisuje
/// (např. přidělení dalšího čísla faktury), tak nemůže skončit chybou
/// „database is locked“ ani pracovat se zastaralými daty, když mezitím zapisuje
/// jiné spojení. Používají ho všechny zapisující transakce.
pub const BEGIN_WRITE: &str = "BEGIN IMMEDIATE";

/// Otevře (případně založí) databázi a provede migrace.
pub async fn connect() -> anyhow::Result<SqlitePool> {
    connect_to(&format!("sqlite://{DATABASE_FILE}")).await
}

pub async fn connect_to(url: &str) -> anyhow::Result<SqlitePool> {
    let options = SqliteConnectOptions::from_str(url)
        .with_context(|| format!("Invalid database URL '{url}'"))?
        .create_if_missing(true)
        .foreign_keys(true)
        .journal_mode(SqliteJournalMode::Wal)
        .busy_timeout(Duration::from_secs(5));

    let pool = SqlitePoolOptions::new()
        .max_connections(5)
        .connect_with(options)
        .await
        .with_context(|| format!("Failed to open database '{url}'"))?;

    sqlx::migrate!("./migrations")
        .run(&pool)
        .await
        .context("Failed to run database migrations")?;

    Ok(pool)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn migrations_create_schema() {
        let pool = connect_to("sqlite::memory:").await.unwrap();

        let tables: Vec<(String,)> = sqlx::query_as(
            "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE '\\_%' ESCAPE '\\' ORDER BY name",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        let tables: Vec<_> = tables.into_iter().map(|(name,)| name).collect();

        assert_eq!(
            tables,
            [
                "customers",
                "invoice_items",
                "invoices",
                "number_series",
                "supplier"
            ]
        );
    }

    #[tokio::test]
    async fn invoice_number_is_unique_per_series() {
        use crate::test_util::{insert_series, try_insert_invoice};

        let pool = connect_to("sqlite::memory:").await.unwrap();
        let s2026 = insert_series(&pool, 2026).await;
        let s2027 = insert_series(&pool, 2027).await;

        try_insert_invoice(&pool, s2026, 1, None).await.unwrap();
        try_insert_invoice(&pool, s2027, 1, None).await.unwrap();
        assert!(try_insert_invoice(&pool, s2026, 1, None).await.is_err());
        // Faktura musí patřit do existující řady.
        assert!(try_insert_invoice(&pool, 999, 1, None).await.is_err());
    }

    #[tokio::test]
    async fn series_year_is_unique_and_in_range() {
        use crate::test_util::insert_series;

        let pool = connect_to("sqlite::memory:").await.unwrap();
        insert_series(&pool, 2026).await;
        for year in [2026, 1999, 2100] {
            assert!(
                sqlx::query("INSERT INTO number_series (year) VALUES (?)")
                    .bind(year)
                    .execute(&pool)
                    .await
                    .is_err(),
                "{year}"
            );
        }
    }
}
