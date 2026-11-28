//! Stránky aplikace.

mod customers;
mod invoice_edit;
mod invoices;
mod number_series;
mod supplier;

pub use customers::{CustomerEditPage, CustomersPage, address_line};
pub use invoice_edit::InvoiceEditPage;
pub use invoices::InvoicesPage;
pub use number_series::NumberSeriesPage;
pub use supplier::SupplierPage;
