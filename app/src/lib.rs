//! Fakturrr! – desktopová aplikace v egui.
//!
//! Data a logika jsou v crates `backend` a `shared`, tady je jen
//! uživatelské rozhraní.

pub mod app;
pub mod calendar;
pub mod form_state;
pub mod messages;
pub mod pages;
pub mod pdf;
pub mod services;
pub mod theme;
pub mod widgets;

#[cfg(test)]
mod tests;

pub use app::FakturrrApp;
pub use services::Services;
