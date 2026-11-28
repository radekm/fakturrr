//! Datové typy a logika bez databáze a bez uživatelského rozhraní:
//! validace, výpočty, české formátování, číslování faktur.

pub mod bank;
pub mod calc;
pub mod format;
pub mod invoice;
pub mod model;
pub mod number;
pub mod series;
pub mod validation;

pub use bank::{BankAccount, BankAccountError};
pub use calc::{Totals, VatLine};
pub use invoice::{InvoiceForm, InvoiceRules, ItemForm};
pub use model::*;
pub use number::InvoiceNumber;
pub use series::{NumberSeries, NumberSeriesInput};
pub use validation::{
    Field, FieldError, FieldErrorKind, IcoError, ItemField, ValidationErrors, validate_ico,
};
