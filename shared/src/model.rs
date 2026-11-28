//! Datové typy: Moje údaje, odběratelé, faktury.

use rust_decimal::Decimal;
use time::Date;

use crate::number::InvoiceNumber;

/// Výchozí text údaje o zápisu v rejstříku.
pub const DEFAULT_REGISTRY_NOTE: &str = "Fyzická osoba zapsaná v živnostenském rejstříku";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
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
#[derive(Debug, Clone, PartialEq, Eq)]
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
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CustomerData {
    pub name: String,
    pub street: String,
    pub city: String,
    pub postal_code: String,
    /// Nepovinné: zahraniční odběratel nebo soukromá osoba IČO nemá.
    pub ico: Option<String>,
    pub dic: Option<String>,
}

/// Uložený odběratel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Customer {
    pub id: i64,
    pub data: CustomerData,
}

/// Položka faktury.
#[derive(Debug, Clone, PartialEq, Eq)]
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
/// Číslo faktury se nezadává, přiděluje se při vytvoření faktury.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvoiceInput {
    /// Číselná řada, povinná u nové faktury. Při úpravě se ignoruje.
    pub series_id: Option<i64>,
    /// Odběratel z adresáře, povinný u nové faktury. Při úpravě `None`
    /// znamená beze změny (hodí se, když byl odběratel z adresáře smazán).
    pub customer_id: Option<i64>,
    pub issue_date: Date,
    pub taxable_date: Option<Date>,
    pub due_date: Date,
    pub currency: Currency,
    pub items: Vec<InvoiceItem>,
}

/// Uložená faktura včetně snímku údajů dodavatele a odběratele.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invoice {
    pub id: i64,
    pub series_id: i64,
    pub number: InvoiceNumber,
    /// Odkaz na odběratele v adresáři. `None`, pokud byl mezitím smazán.
    pub customer_id: Option<i64>,
    pub issue_date: Date,
    pub taxable_date: Option<Date>,
    pub due_date: Date,
    pub currency: Currency,
    pub supplier: Supplier,
    pub customer: CustomerData,
    pub items: Vec<InvoiceItem>,
}

/// Řádek přehledu faktur.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvoiceSummary {
    pub id: i64,
    pub number: InvoiceNumber,
    pub customer_name: String,
    pub issue_date: Date,
    pub due_date: Date,
    pub currency: Currency,
    pub total_with_vat: Decimal,
    /// Smazat lze jen poslední fakturu v číselné řadě.
    pub deletable: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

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
