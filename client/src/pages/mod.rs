//! Stránky aplikace.

mod customers;
mod invoice_edit;
mod invoices;
mod number_series;
mod supplier;

pub use customers::{CustomerEdit, Customers};
pub use invoice_edit::InvoiceEdit;
pub use invoices::InvoiceList;
pub use number_series::NumberSeriesPage;
pub use supplier::SupplierSettings;
