//! Fakturrr! – práce s daty bez uživatelského rozhraní: databáze, číslování
//! faktur, PDF, QR Platba a ARES.
//!
//! Funkce modulů ověří vstup, provedou operaci (případně v transakci)
//! a vrací [`AppError`]. Chyby nelogují, to dělá jednou volající přes
//! [`AppError::log`].

pub mod ares;
pub mod customers;
pub mod db;
pub mod error;
#[cfg(any(test, feature = "test-support"))]
pub mod fake_ares;
pub mod fonts;
pub mod invoices;
pub mod logging;
pub mod number_series;
pub mod pdf;
pub mod qr_payment;
pub mod supplier;
#[cfg(test)]
mod test_util;

pub use error::{AppError, AppResult, Conflict};
