//! Fakturrr! – server.

mod ares;
mod config;
mod customers;
mod db;
mod error;
mod invoices;
mod logging;
mod number_series;
mod pdf;
mod qr_payment;
mod routes;
mod supplier;
#[cfg(test)]
mod test_util;

use std::fs;

use anyhow::anyhow;
use tokio::net::TcpListener;

use crate::config::Config;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let _guard = logging::setup_logger().expect("Unable to setup logger");
    logging::setup_panic_hook();

    let config = fs::read_to_string("Config.json")
        .map_err(|err| anyhow!("Failed to read config: {:?}", err))?;
    let config: Config = serde_json::from_str(config.as_str())
        .map_err(|err| anyhow!("Failed to parse config: {:?}", err))?;

    config.validate()?;
    tracing::info!("Config loaded");

    if !config.server.wwwroot.join("index.html").is_file() {
        tracing::warn!(
            wwwroot = %config.server.wwwroot.display(),
            "Client is not built, only the API will be available"
        );
    }

    let db = db::connect().await?;
    tracing::info!(file = db::DATABASE_FILE, "Database ready");

    let ares = ares::AresClient::new(ares::ARES_URL)?;
    let app = routes::router(routes::AppState { db, ares }, &config.server.wwwroot);

    let listener = TcpListener::bind(&config.server.address)
        .await
        .map_err(|err| anyhow!("Failed to bind {}: {:?}", config.server.address, err))?;
    tracing::info!(address = %config.server.address, "Server listening");

    axum::serve(listener, app).await?;

    Ok(())
}
