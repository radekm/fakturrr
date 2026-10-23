//! Chyba API a její převod na HTTP odpověď.
//!
//! Chyby se logují jen tady, při převodu na odpověď, aby se neduplikovaly.

use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use shared::{ErrorResponse, ValidationErrors};

#[derive(Debug)]
pub enum AppError {
    NotFound(String),
    /// Neplatný vstup formuláře, klient dostane i chyby jednotlivých polí.
    Validation(ValidationErrors),
    // BadRequest zatím nic nepoužívá, přibude pro chyby mimo formuláře.
    #[allow(dead_code)]
    BadRequest(String),
    Conflict(String),
    /// Externí služba (ARES) neodpověděla. Detail jde jen do logu.
    BadGateway(anyhow::Error),
    Internal(anyhow::Error),
}

pub type AppResult<T> = Result<T, AppError>;

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let mut fields = Vec::new();
        let (status, message) = match self {
            AppError::NotFound(message) => {
                tracing::warn!(%message, "Not found");
                (StatusCode::NOT_FOUND, message)
            }
            AppError::Validation(errors) => {
                let message = errors.to_string();
                tracing::warn!(%message, "Validation failed");
                fields = errors.0;
                (StatusCode::BAD_REQUEST, message)
            }
            AppError::BadRequest(message) => {
                tracing::warn!(%message, "Bad request");
                (StatusCode::BAD_REQUEST, message)
            }
            AppError::Conflict(message) => {
                tracing::warn!(%message, "Conflict");
                (StatusCode::CONFLICT, message)
            }
            AppError::BadGateway(err) => {
                tracing::error!(error = format!("{err:#}"), "External service error");
                (
                    StatusCode::BAD_GATEWAY,
                    "External service unavailable".to_string(),
                )
            }
            AppError::Internal(err) => {
                tracing::error!(error = format!("{err:#}"), "Internal error");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Internal server error".to_string(),
                )
            }
        };

        (
            status,
            Json(ErrorResponse {
                error: message,
                fields,
            }),
        )
            .into_response()
    }
}

impl From<anyhow::Error> for AppError {
    fn from(err: anyhow::Error) -> Self {
        AppError::Internal(err)
    }
}

impl From<sqlx::Error> for AppError {
    fn from(err: sqlx::Error) -> Self {
        AppError::Internal(err.into())
    }
}
