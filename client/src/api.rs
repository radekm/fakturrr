//! Volání JSON API serveru.
//!
//! Uživatel vidí jen české texty z [`ApiError`]. Anglické hlášky serveru
//! a technické detaily jdou jen do konzole prohlížeče.

use std::fmt;

use gloo_net::http::{Request, Response};
use leptos::logging;
use serde::{Serialize, de::DeserializeOwned};
use shared::{
    Customer, CustomerData, ErrorResponse, HealthResponse, Invoice, InvoiceInput, InvoiceSummary,
    NumberSeries, NumberSeriesInput, Supplier, ValidationErrors,
};

/// Chyba volání API. `Display` dává českou hlášku pro uživatele.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApiError {
    /// Server neodpověděl (neběží, výpadek sítě).
    Unreachable,
    /// Odpověď nejde přečíst.
    InvalidResponse,
    /// Server odmítl neplatný vstup formuláře, chyby jednotlivých polí.
    Validation(ValidationErrors),
    /// Jiná chyba podle stavového kódu.
    Status(u16),
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ApiError::Unreachable => f.write_str("Server není dostupný. Běží?"),
            ApiError::InvalidResponse => f.write_str("Server vrátil odpověď, které nerozumím."),
            ApiError::Validation(_) => {
                f.write_str("Server údaje odmítl, opravte prosím označená pole.")
            }
            ApiError::Status(400) => f.write_str("Server odmítl požadavek jako neplatný."),
            ApiError::Status(404) => f.write_str("Požadovaný záznam neexistuje."),
            ApiError::Status(409) => {
                f.write_str("Operaci nejde provést, protože je v rozporu s uloženými daty.")
            }
            ApiError::Status(502) => f.write_str(
                "Služba, na kterou se server obrací, teď neodpovídá. Zkuste to prosím později.",
            ),
            ApiError::Status(500) => {
                f.write_str("Na serveru došlo k chybě. Podrobnosti jsou v logu serveru.")
            }
            ApiError::Status(status) => {
                write!(f, "Server vrátil neočekávanou odpověď (stav {status}).")
            }
        }
    }
}

pub async fn health() -> Result<HealthResponse, ApiError> {
    get("/api/health").await
}

/// Údaje dodavatele, `None`, pokud ještě nejsou vyplněné (server vrací 404).
pub async fn get_supplier() -> Result<Option<Supplier>, ApiError> {
    let response = send(Request::get("/api/supplier").build()).await?;
    if response.status() == 404 {
        return Ok(None);
    }
    parse(response).await.map(Some)
}

/// Uloží údaje dodavatele, vrací stav uložený na serveru.
pub async fn put_supplier(supplier: &Supplier) -> Result<Supplier, ApiError> {
    put("/api/supplier", supplier).await
}

pub async fn list_customers() -> Result<Vec<Customer>, ApiError> {
    get("/api/customers").await
}

pub async fn get_customer(id: i64) -> Result<Customer, ApiError> {
    get(&format!("/api/customers/{id}")).await
}

pub async fn create_customer(data: &CustomerData) -> Result<Customer, ApiError> {
    let response = send(Request::post("/api/customers").json(data)).await?;
    parse(response).await
}

pub async fn update_customer(id: i64, data: &CustomerData) -> Result<Customer, ApiError> {
    put(&format!("/api/customers/{id}"), data).await
}

pub async fn delete_customer(id: i64) -> Result<(), ApiError> {
    delete(&format!("/api/customers/{id}")).await
}

pub async fn list_series() -> Result<Vec<NumberSeries>, ApiError> {
    get("/api/number-series").await
}

pub async fn create_series(input: &NumberSeriesInput) -> Result<NumberSeries, ApiError> {
    let response = send(Request::post("/api/number-series").json(input)).await?;
    parse(response).await
}

pub async fn update_series(id: i64, input: &NumberSeriesInput) -> Result<NumberSeries, ApiError> {
    put(&format!("/api/number-series/{id}"), input).await
}

pub async fn delete_series(id: i64) -> Result<(), ApiError> {
    delete(&format!("/api/number-series/{id}")).await
}

/// Přehled faktur, volitelně jen z jedné číselné řady.
pub async fn list_invoices(series_id: Option<i64>) -> Result<Vec<InvoiceSummary>, ApiError> {
    match series_id {
        Some(id) => get(&format!("/api/invoices?series={id}")).await,
        None => get("/api/invoices").await,
    }
}

pub async fn get_invoice(id: i64) -> Result<Invoice, ApiError> {
    get(&format!("/api/invoices/{id}")).await
}

/// Vytvoří fakturu, server přidělí číslo.
pub async fn create_invoice(input: &InvoiceInput) -> Result<Invoice, ApiError> {
    let response = send(Request::post("/api/invoices").json(input)).await?;
    parse(response).await
}

pub async fn update_invoice(id: i64, input: &InvoiceInput) -> Result<Invoice, ApiError> {
    put(&format!("/api/invoices/{id}"), input).await
}

pub async fn delete_invoice(id: i64) -> Result<(), ApiError> {
    delete(&format!("/api/invoices/{id}")).await
}

/// Adresa PDF faktury pro obyčejný odkaz ke stažení (`<a download>`).
pub fn invoice_pdf_url(id: i64) -> String {
    format!("/api/invoices/{id}/pdf")
}

/// Údaje firmy z ARES podle IČO. Nic se neukládá.
pub async fn ares(ico: &str) -> Result<CustomerData, ApiError> {
    get(&format!("/api/ares/{ico}")).await
}

async fn get<T: DeserializeOwned>(url: &str) -> Result<T, ApiError> {
    let response = send(Request::get(url).build()).await?;
    parse(response).await
}

async fn put<B: Serialize, T: DeserializeOwned>(url: &str, body: &B) -> Result<T, ApiError> {
    let response = send(Request::put(url).json(body)).await?;
    parse(response).await
}

/// `DELETE`, úspěch je odpověď bez těla (`204`).
async fn delete(url: &str) -> Result<(), ApiError> {
    let response = send(Request::delete(url).build()).await?;
    if response.ok() {
        Ok(())
    } else {
        parse::<()>(response).await
    }
}

async fn send(request: Result<Request, gloo_net::Error>) -> Result<Response, ApiError> {
    let request = request.map_err(|err| {
        logging::error!("Failed to build request: {err}");
        ApiError::InvalidResponse
    })?;
    let url = request.url();
    request.send().await.map_err(|err| {
        logging::error!("Request to {url} failed: {err}");
        ApiError::Unreachable
    })
}

async fn parse<T: DeserializeOwned>(response: Response) -> Result<T, ApiError> {
    let status = response.status();
    if response.ok() {
        return response.json::<T>().await.map_err(|err| {
            logging::error!("Invalid response from {}: {err}", response.url());
            ApiError::InvalidResponse
        });
    }

    // Server vrací chyby jako {"error": "...", "fields": [...]}.
    match response.json::<ErrorResponse>().await {
        Ok(body) => {
            logging::warn!("{} returned {status}: {}", response.url(), body.error);
            if body.fields.is_empty() {
                Err(ApiError::Status(status))
            } else {
                Err(ApiError::Validation(ValidationErrors(body.fields)))
            }
        }
        Err(_) => {
            logging::warn!("{} returned {status}", response.url());
            Err(ApiError::Status(status))
        }
    }
}
