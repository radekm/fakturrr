//! Chyba operací nad daty.
//!
//! Hlášky jsou anglicky a jdou jen do logu. Uživatelské rozhraní má k druhům
//! chyb vlastní české texty. Chyba se loguje jednou, volající na ni zavolá
//! [`AppError::log`].

use std::fmt;

use shared::ValidationErrors;

#[derive(Debug)]
pub enum AppError {
    /// Záznam neexistuje (např. mezitím smazaný).
    NotFound(String),
    /// Neplatný vstup formuláře, s chybami jednotlivých polí.
    Validation(ValidationErrors),
    /// Operace je v rozporu s uloženými daty.
    Conflict(Conflict),
    /// Subjekt s tímto IČO v ARES není.
    AresNotFound(String),
    /// ARES neodpověděl nebo odpověděl nečekaně. Detail jen do logu.
    AresUnavailable(anyhow::Error),
    Internal(anyhow::Error),
}

/// Druh rozporu s uloženými daty.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Conflict {
    /// Fakturu nejde vytvořit bez vyplněných Mých údajů.
    SupplierMissing,
    /// Moje údaje neprojdou kontrolou (např. plátce DPH bez DIČ, uložené
    /// před zavedením kontroly). Je potřeba je opravit a uložit znovu.
    SupplierIncomplete,
    /// Řadě s fakturami nejde změnit rok.
    SeriesYearLocked,
    /// Řadu s fakturami nejde smazat.
    SeriesInUse,
    /// V řadě už není volné číslo.
    SeriesFull { year: i32 },
    /// Smazat jde jen poslední fakturu v řadě.
    NotLastInvoice,
}

pub type AppResult<T> = Result<T, AppError>;

impl fmt::Display for Conflict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Conflict::SupplierMissing => f.write_str("Supplier details are not filled in yet"),
            Conflict::SupplierIncomplete => {
                f.write_str("Supplier details are incomplete, they must be saved again")
            }
            Conflict::SeriesYearLocked => {
                f.write_str("Number series has invoices, its year cannot be changed")
            }
            Conflict::SeriesInUse => {
                f.write_str("Number series has invoices and cannot be deleted")
            }
            Conflict::SeriesFull { year } => {
                write!(f, "Number series {year} has no free numbers left")
            }
            Conflict::NotLastInvoice => {
                f.write_str("Only the last invoice in its number series can be deleted")
            }
        }
    }
}

impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AppError::NotFound(message) => f.write_str(message),
            AppError::Validation(errors) => write!(f, "{errors}"),
            AppError::Conflict(conflict) => write!(f, "{conflict}"),
            AppError::AresNotFound(ico) => write!(f, "Subject with IČO {ico} not found in ARES"),
            AppError::AresUnavailable(err) => write!(f, "ARES unavailable: {err:#}"),
            AppError::Internal(err) => write!(f, "Internal error: {err:#}"),
        }
    }
}

impl std::error::Error for AppError {}

impl AppError {
    /// Zaloguje chybu. Očekávané chyby (vstup, rozpor) jako varování,
    /// selhání ARES a interní chyby jako chybu.
    pub fn log(&self) {
        match self {
            AppError::NotFound(message) => tracing::warn!(%message, "Not found"),
            AppError::Validation(errors) => {
                tracing::warn!(message = %errors, "Validation failed")
            }
            AppError::Conflict(conflict) => tracing::warn!(message = %conflict, "Conflict"),
            AppError::AresNotFound(ico) => tracing::warn!(%ico, "Subject not found in ARES"),
            AppError::AresUnavailable(err) => {
                tracing::error!(error = format!("{err:#}"), "External service error")
            }
            AppError::Internal(err) => {
                tracing::error!(error = format!("{err:#}"), "Internal error")
            }
        }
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

impl From<Conflict> for AppError {
    fn from(conflict: Conflict) -> Self {
        AppError::Conflict(conflict)
    }
}
