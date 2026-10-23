//! Datové typy JSON API.

use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use time::Date;

use crate::{number::InvoiceNumber, validation::FieldError};

// Datum se v JSON přenáší jako "RRRR-MM-DD".
time::serde::format_description!(date_format, Date, "[year]-[month]-[day]");

/// Formát data v JSON a v databázi (`RRRR-MM-DD`), i pro hodnotu `<input type="date">`.
pub const DATE_FORMAT: &[time::format_description::BorrowedFormatItem<'static>] =
    time::macros::format_description!("[year]-[month]-[day]");

/// Výchozí text údaje o zápisu v rejstříku.
pub const DEFAULT_REGISTRY_NOTE: &str = "Fyzická osoba zapsaná v živnostenském rejstříku";

/// Odpověď na `GET /api/health`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HealthResponse {
    pub status: String,
    pub version: String,
}

/// Chybová odpověď API.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorResponse {
    /// Anglická hláška pro vývojáře a logy. Klient ji uživateli neukazuje.
    pub error: String,
    /// Chyby jednotlivých polí, pokud server odmítl neplatný vstup formuláře.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<FieldError>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum Currency {
    #[default]
    CZK,
}

impl Currency {
    pub fn code(self) -> &'static str {
        match self {
            Currency::CZK => "CZK",
        }
    }

    /// Značka měny za částkou, např. „Kč“.
    pub fn symbol(self) -> &'static str {
        match self {
            Currency::CZK => "Kč",
        }
    }

    /// Měna podle kódu (`CZK`).
    pub fn from_code(code: &str) -> Option<Currency> {
        match code {
            "CZK" => Some(Currency::CZK),
            _ => None,
        }
    }
}

/// Fakturační údaje uživatele (dodavatele).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Supplier {
    pub name: String,
    pub street: String,
    pub city: String,
    pub postal_code: String,
    pub ico: String,
    pub dic: Option<String>,
    pub vat_payer: bool,
    /// Číslo účtu ve tvaru `předčíslí-číslo/kód banky`.
    pub bank_account: String,
    pub registry_note: String,
}

impl Default for Supplier {
    fn default() -> Self {
        Self {
            name: String::new(),
            street: String::new(),
            city: String::new(),
            postal_code: String::new(),
            ico: String::new(),
            dic: None,
            vat_payer: false,
            bank_account: String::new(),
            registry_note: DEFAULT_REGISTRY_NOTE.to_string(),
        }
    }
}

/// Údaje odběratele bez identifikátoru (vstup formuláře, snímek na faktuře).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct CustomerData {
    pub name: String,
    pub street: String,
    pub city: String,
    pub postal_code: String,
    pub ico: String,
    pub dic: Option<String>,
}

/// Uložený odběratel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Customer {
    pub id: i64,
    #[serde(flatten)]
    pub data: CustomerData,
}

/// Položka faktury.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InvoiceItem {
    pub quantity: Decimal,
    /// Měrná jednotka, volný text (hod, ks, kg…).
    pub unit: String,
    pub description: String,
    pub unit_price: Decimal,
    /// Sazba DPH v procentech. U neplátce DPH `None`.
    pub vat_rate: Option<Decimal>,
}

/// Vstup pro vytvoření nebo úpravu faktury.
///
/// Číslo faktury se nezadává, přiděluje ho server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InvoiceInput {
    /// Číselná řada, povinná u nové faktury. Při úpravě se ignoruje.
    pub series_id: Option<i64>,
    /// Odběratel z adresáře, povinný u nové faktury. Při úpravě `None`
    /// znamená beze změny (hodí se, když byl odběratel z adresáře smazán).
    pub customer_id: Option<i64>,
    #[serde(with = "date_format")]
    pub issue_date: Date,
    #[serde(with = "date_format::option")]
    pub taxable_date: Option<Date>,
    #[serde(with = "date_format")]
    pub due_date: Date,
    pub currency: Currency,
    pub items: Vec<InvoiceItem>,
}

/// Uložená faktura včetně snímku údajů dodavatele a odběratele.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Invoice {
    pub id: i64,
    pub series_id: i64,
    pub number: InvoiceNumber,
    /// Odkaz na odběratele v adresáři. `None`, pokud byl mezitím smazán.
    pub customer_id: Option<i64>,
    #[serde(with = "date_format")]
    pub issue_date: Date,
    #[serde(with = "date_format::option")]
    pub taxable_date: Option<Date>,
    #[serde(with = "date_format")]
    pub due_date: Date,
    pub currency: Currency,
    pub supplier: Supplier,
    pub customer: CustomerData,
    pub items: Vec<InvoiceItem>,
}

/// Řádek přehledu faktur.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InvoiceSummary {
    pub id: i64,
    pub number: InvoiceNumber,
    pub customer_name: String,
    #[serde(with = "date_format")]
    pub issue_date: Date,
    #[serde(with = "date_format")]
    pub due_date: Date,
    pub currency: Currency,
    pub total_with_vat: Decimal,
    /// Smazat lze jen poslední fakturu v číselné řadě.
    pub deletable: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;
    use time::macros::date;

    #[test]
    fn invoice_input_json_uses_iso_dates_and_string_decimals() {
        let input = InvoiceInput {
            series_id: Some(3),
            customer_id: Some(1),
            issue_date: date!(2026 - 10 - 22),
            taxable_date: None,
            due_date: date!(2026 - 11 - 05),
            currency: Currency::CZK,
            items: vec![InvoiceItem {
                quantity: Decimal::from_str("1.5").unwrap(),
                unit: "hod".into(),
                description: "Konzultace".into(),
                unit_price: Decimal::from_str("1000.10").unwrap(),
                vat_rate: Some(Decimal::from(21)),
            }],
        };

        let json = serde_json::to_value(&input).unwrap();
        assert_eq!(json["issue_date"], "2026-10-22");
        assert_eq!(json["taxable_date"], serde_json::Value::Null);
        assert_eq!(json["items"][0]["unit_price"], "1000.10");
        assert_eq!(json["currency"], "CZK");
        assert_eq!(json["series_id"], 3);

        let back: InvoiceInput = serde_json::from_value(json).unwrap();
        assert_eq!(back, input);
    }

    #[test]
    fn currency_codes() {
        assert_eq!(
            Currency::from_code(Currency::CZK.code()),
            Some(Currency::CZK)
        );
        assert_eq!(Currency::from_code("EUR"), None);
        assert_eq!(Currency::CZK.symbol(), "Kč");
    }
}
