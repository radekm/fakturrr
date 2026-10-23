//! HTTP routy: JSON API pod `/api` a statické soubory klienta.

use std::path::Path;

use axum::{Json, Router, extract::State, routing::get};
use shared::HealthResponse;
use sqlx::SqlitePool;
use tower_http::{
    services::{ServeDir, ServeFile},
    trace::{DefaultMakeSpan, DefaultOnResponse, TraceLayer},
};
use tracing::Level;

use crate::{
    ares::{self, AresClient},
    customers,
    error::{AppError, AppResult},
    invoices, number_series, pdf, supplier,
};

#[derive(Clone)]
pub struct AppState {
    pub db: SqlitePool,
    pub ares: AresClient,
}

pub fn router(state: AppState, wwwroot: &Path) -> Router {
    let api = Router::new()
        .route("/health", get(health))
        .route(
            "/supplier",
            get(supplier::get_supplier).put(supplier::put_supplier),
        )
        .route(
            "/customers",
            get(customers::list_customers).post(customers::create_customer),
        )
        .route(
            "/customers/{id}",
            get(customers::get_customer)
                .put(customers::update_customer)
                .delete(customers::delete_customer),
        )
        .route("/ares/{ico}", get(ares::get_ares))
        .route(
            "/number-series",
            get(number_series::list_series).post(number_series::create_series),
        )
        .route(
            "/number-series/{id}",
            axum::routing::put(number_series::update_series).delete(number_series::delete_series),
        )
        .route(
            "/invoices",
            get(invoices::list_invoices).post(invoices::create_invoice),
        )
        .route(
            "/invoices/{id}",
            get(invoices::get_invoice)
                .put(invoices::update_invoice)
                .delete(invoices::delete_invoice),
        )
        .route("/invoices/{id}/pdf", get(pdf::invoice_pdf))
        .fallback(api_not_found)
        .with_state(state);

    // Neznámé cesty mimo /api vrací index.html, aby fungovalo routování v klientovi.
    let static_files = ServeDir::new(wwwroot).fallback(ServeFile::new(wwwroot.join("index.html")));

    Router::new()
        .nest("/api", api)
        .fallback_service(static_files)
        .layer(
            TraceLayer::new_for_http()
                .make_span_with(DefaultMakeSpan::new().level(Level::INFO))
                .on_response(DefaultOnResponse::new().level(Level::INFO)),
        )
}

async fn health(State(state): State<AppState>) -> AppResult<Json<HealthResponse>> {
    sqlx::query("SELECT 1").execute(&state.db).await?;

    Ok(Json(HealthResponse {
        status: "ok".to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
    }))
}

async fn api_not_found() -> AppError {
    AppError::NotFound("Unknown API endpoint".to_string())
}
