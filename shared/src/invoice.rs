//! Validace faktury a převod textových polí formuláře na [`InvoiceInput`].
//!
//! Server ověřuje hotový vstup ([`InvoiceInput::validate`]), klient převádí
//! textová pole formuláře ([`InvoiceInput::from_form`]). Obě cesty používají
//! stejné kontroly jednotlivých polí, takže dávají stejné chyby ve stejném pořadí.

use std::str::FromStr;

use rust_decimal::Decimal;
use time::Date;

use crate::{
    calc,
    model::{Currency, DATE_FORMAT, InvoiceInput, InvoiceItem},
    validation::{Field, FieldError, FieldErrorKind, ItemField, ValidationErrors, into_result},
};

/// Nejvyšší povolená absolutní hodnota počtu a ceny za MJ.
/// Drží součty daleko od přetečení `Decimal`.
pub const MAX_NUMBER: Decimal = Decimal::from_parts(999_999_999, 0, 0, false, 0);
/// Nejvýše desetinných míst u počtu a ceny za MJ.
pub const QUANTITY_DECIMALS: u32 = 4;
pub const PRICE_DECIMALS: u32 = 4;
/// Nejvýše desetinných míst u sazby DPH.
pub const VAT_RATE_DECIMALS: u32 = 2;
/// Sazba DPH, která se předvyplní u nové položky.
pub const DEFAULT_VAT_RATE: &str = "21";

/// Za jakých podmínek se faktura ověřuje.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvoiceRules {
    /// Dodavatel je plátce DPH (rozhoduje snímek dodavatele na faktuře).
    pub vat_payer: bool,
    /// Vytváří se nová faktura: číselná řada a odběratel jsou povinné.
    /// Při úpravě se řada ignoruje a chybějící odběratel znamená beze změny.
    pub creating: bool,
}

/// Textová pole jedné položky ve formuláři.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ItemForm {
    pub quantity: String,
    pub unit: String,
    pub description: String,
    pub unit_price: String,
    pub vat_rate: String,
}

/// Hodnoty formuláře faktury. Data jsou ve tvaru `RRRR-MM-DD`
/// (hodnota `<input type="date">`), prázdný text = nevyplněno.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InvoiceForm {
    pub series_id: Option<i64>,
    pub customer_id: Option<i64>,
    pub issue_date: String,
    pub taxable_date: String,
    pub due_date: String,
    pub currency: Currency,
    pub items: Vec<ItemForm>,
}

/// Desetinné číslo z textového pole.
///
/// Mezery (i nezlomitelné) se ignorují, desetinná čárka i tečka jsou povolené,
/// záporné číslo může začínat `-` nebo `−`. Exponent ani oddělovač tisíců
/// jiný než mezera se nepřijímá.
pub fn parse_decimal(value: &str) -> Result<Decimal, FieldErrorKind> {
    let value: String = value
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| match c {
            ',' => '.',
            '−' => '-',
            c => c,
        })
        .collect();
    if value.is_empty() {
        return Err(FieldErrorKind::Required);
    }

    let digits = value.strip_prefix('-').unwrap_or(&value);
    let (whole, fraction) = match digits.split_once('.') {
        Some((whole, fraction)) => (whole, Some(fraction)),
        None => (digits, None),
    };
    let all_digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if !all_digits(whole) || !fraction.is_none_or(all_digits) {
        return Err(FieldErrorKind::NotDecimal);
    }

    // Text ze samých číslic, který nejde převést, se nevejde do `Decimal`.
    Decimal::from_str(&value)
        .map(|d| d.normalize())
        .map_err(|_| FieldErrorKind::NumberTooLarge)
}

/// Datum z hodnoty `<input type="date">`.
pub fn parse_date(value: &str) -> Result<Date, FieldErrorKind> {
    let value = value.trim();
    if value.is_empty() {
        return Err(FieldErrorKind::Required);
    }
    Date::parse(value, DATE_FORMAT).map_err(|_| FieldErrorKind::InvalidDate)
}

/// Datum jako hodnota `<input type="date">`.
pub fn format_date_input(date: Date) -> String {
    date.format(DATE_FORMAT).unwrap_or_default()
}

/// Kontrola velikosti a počtu desetinných míst.
fn number_error(value: Decimal, max_decimals: u32) -> Option<FieldErrorKind> {
    if value.abs() > MAX_NUMBER {
        Some(FieldErrorKind::NumberTooLarge)
    } else if value.normalize().scale() > max_decimals {
        Some(FieldErrorKind::TooManyDecimals(max_decimals))
    } else {
        None
    }
}

fn quantity_error(quantity: Decimal) -> Option<FieldErrorKind> {
    if quantity.is_zero() {
        Some(FieldErrorKind::Zero)
    } else {
        number_error(quantity, QUANTITY_DECIMALS)
    }
}

fn price_error(price: Decimal) -> Option<FieldErrorKind> {
    number_error(price, PRICE_DECIMALS)
}

/// Sazba DPH je u plátce povinná, u neplátce se nekontroluje (zahodí se).
fn vat_rate_error(rate: Option<Decimal>, vat_payer: bool) -> Option<FieldErrorKind> {
    if !vat_payer {
        return None;
    }
    match rate {
        None => Some(FieldErrorKind::Required),
        Some(rate) if rate < Decimal::ZERO || rate > Decimal::ONE_HUNDRED => {
            Some(FieldErrorKind::VatRateOutOfRange)
        }
        Some(rate) => number_error(rate, VAT_RATE_DECIMALS),
    }
}

fn text_error(value: &str) -> Option<FieldErrorKind> {
    value.trim().is_empty().then_some(FieldErrorKind::Required)
}

fn due_error(issue: Date, due: Date) -> Option<FieldErrorKind> {
    (due < issue).then_some(FieldErrorKind::DueBeforeIssue)
}

/// Sbírá chyby polí v pořadí, v jakém jsou ve formuláři.
#[derive(Default)]
struct Errors(Vec<FieldError>);

impl Errors {
    fn push(&mut self, field: Field, kind: Option<FieldErrorKind>) {
        if let Some(kind) = kind {
            self.0.push(FieldError { field, kind });
        }
    }

    /// Výsledek převodu: hodnota, nebo zapsaná chyba (pak `None`).
    fn take<T>(&mut self, field: Field, result: Result<T, FieldErrorKind>) -> Option<T> {
        match result {
            Ok(value) => Some(value),
            Err(kind) => {
                self.0.push(FieldError { field, kind });
                None
            }
        }
    }
}

fn item_field(index: usize, field: ItemField) -> Field {
    Field::Item { index, field }
}

impl InvoiceInput {
    /// Vyčistí vstup: ořízne texty položek a zjednoduší zápis čísel (`1.50` → `1.5`).
    /// U neplátce zahodí sazby DPH a DUZP.
    pub fn normalized(&self, vat_payer: bool) -> InvoiceInput {
        InvoiceInput {
            taxable_date: self.taxable_date.filter(|_| vat_payer),
            items: self
                .items
                .iter()
                .map(|item| InvoiceItem {
                    quantity: item.quantity.normalize(),
                    unit: item.unit.trim().to_string(),
                    description: item.description.trim().to_string(),
                    unit_price: item.unit_price.normalize(),
                    vat_rate: item.vat_rate.filter(|_| vat_payer).map(|r| r.normalize()),
                })
                .collect(),
            ..self.clone()
        }
    }

    /// Ověří fakturu. Volá se na výsledek [`InvoiceInput::normalized`].
    ///
    /// Existenci řady a odběratele ověřuje server sám.
    pub fn validate(&self, rules: InvoiceRules) -> Result<(), ValidationErrors> {
        let mut errors = Errors::default();
        if rules.creating {
            errors.push(
                Field::Series,
                self.series_id.is_none().then_some(FieldErrorKind::Required),
            );
            errors.push(
                Field::Customer,
                self.customer_id
                    .is_none()
                    .then_some(FieldErrorKind::Required),
            );
        }
        if rules.vat_payer {
            errors.push(
                Field::TaxableDate,
                self.taxable_date
                    .is_none()
                    .then_some(FieldErrorKind::Required),
            );
        }
        errors.push(Field::DueDate, due_error(self.issue_date, self.due_date));

        errors.push(
            Field::Items,
            self.items.is_empty().then_some(FieldErrorKind::NoItems),
        );
        for (index, item) in self.items.iter().enumerate() {
            let field = |f| item_field(index, f);
            errors.push(field(ItemField::Quantity), quantity_error(item.quantity));
            errors.push(field(ItemField::Unit), text_error(&item.unit));
            errors.push(field(ItemField::Description), text_error(&item.description));
            errors.push(field(ItemField::UnitPrice), price_error(item.unit_price));
            errors.push(
                field(ItemField::VatRate),
                vat_rate_error(item.vat_rate, rules.vat_payer),
            );
        }

        into_result(errors.0)
    }

    /// Převede textová pole formuláře na vstup a ověří ho.
    /// Vrací všechny chyby najednou, aby šly ukázat u všech polí.
    pub fn from_form(form: &InvoiceForm, rules: InvoiceRules) -> Result<Self, ValidationErrors> {
        let mut errors = Errors::default();

        let series_id = form.series_id;
        let customer_id = form.customer_id;
        if rules.creating {
            errors.push(
                Field::Series,
                series_id.is_none().then_some(FieldErrorKind::Required),
            );
            errors.push(
                Field::Customer,
                customer_id.is_none().then_some(FieldErrorKind::Required),
            );
        }

        let issue_date = errors.take(Field::IssueDate, parse_date(&form.issue_date));
        let taxable_date = if rules.vat_payer {
            errors
                .take(Field::TaxableDate, parse_date(&form.taxable_date))
                .map(Some)
        } else {
            Some(None)
        };
        let due_date = errors.take(Field::DueDate, parse_date(&form.due_date));
        if let (Some(issue), Some(due)) = (issue_date, due_date) {
            errors.push(Field::DueDate, due_error(issue, due));
        }

        errors.push(
            Field::Items,
            form.items.is_empty().then_some(FieldErrorKind::NoItems),
        );
        let mut items = Vec::with_capacity(form.items.len());
        for (index, item) in form.items.iter().enumerate() {
            let field = |f| item_field(index, f);
            let quantity = errors.take(
                field(ItemField::Quantity),
                parse_decimal(&item.quantity).and_then(|q| quantity_error(q).map_or(Ok(q), Err)),
            );
            errors.push(field(ItemField::Unit), text_error(&item.unit));
            errors.push(field(ItemField::Description), text_error(&item.description));
            let unit_price = errors.take(
                field(ItemField::UnitPrice),
                parse_decimal(&item.unit_price).and_then(|p| price_error(p).map_or(Ok(p), Err)),
            );
            let vat_rate = if rules.vat_payer {
                errors
                    .take(
                        field(ItemField::VatRate),
                        parse_decimal(&item.vat_rate).and_then(|rate| {
                            vat_rate_error(Some(rate), true).map_or(Ok(rate), Err)
                        }),
                    )
                    .map(Some)
            } else {
                Some(None)
            };
            if let (Some(quantity), Some(unit_price), Some(vat_rate)) =
                (quantity, unit_price, vat_rate)
            {
                items.push(InvoiceItem {
                    quantity,
                    unit: item.unit.trim().to_string(),
                    description: item.description.trim().to_string(),
                    unit_price,
                    vat_rate,
                });
            }
        }

        if !errors.0.is_empty() {
            return Err(ValidationErrors(errors.0));
        }
        // Bez chyb jsou všechna pole převedená.
        match (issue_date, taxable_date, due_date) {
            (Some(issue_date), Some(taxable_date), Some(due_date)) => Ok(InvoiceInput {
                series_id,
                customer_id,
                issue_date,
                taxable_date,
                due_date,
                currency: form.currency,
                items,
            }),
            _ => unreachable!("dates are parsed when there are no errors"),
        }
    }
}

impl ItemForm {
    /// Položka pro průběžný výpočet součtů ve formuláři, `None`, když počet
    /// nebo cena nejsou platné. Neplatná sazba se počítá jako 0 %.
    pub fn to_item_lenient(&self) -> Option<InvoiceItem> {
        let quantity = parse_decimal(&self.quantity)
            .ok()
            .filter(|q| quantity_error(*q).is_none())?;
        let unit_price = parse_decimal(&self.unit_price)
            .ok()
            .filter(|p| price_error(*p).is_none())?;
        let vat_rate = parse_decimal(&self.vat_rate)
            .ok()
            .filter(|rate| vat_rate_error(Some(*rate), true).is_none());
        Some(InvoiceItem {
            quantity,
            unit: self.unit.clone(),
            description: self.description.clone(),
            unit_price,
            vat_rate,
        })
    }

    /// Základ položky pro zobrazení ve formuláři.
    pub fn base_lenient(&self) -> Option<Decimal> {
        self.to_item_lenient().map(|item| calc::item_base(&item))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::date;

    fn d(s: &str) -> Decimal {
        Decimal::from_str(s).unwrap()
    }

    const PAYER_NEW: InvoiceRules = InvoiceRules {
        vat_payer: true,
        creating: true,
    };
    const NON_PAYER_NEW: InvoiceRules = InvoiceRules {
        vat_payer: false,
        creating: true,
    };

    #[test]
    fn parses_decimals() {
        assert_eq!(parse_decimal("1"), Ok(d("1")));
        assert_eq!(parse_decimal(" 1,5 "), Ok(d("1.5")));
        assert_eq!(parse_decimal("1.50"), Ok(d("1.5")));
        assert_eq!(parse_decimal("12 345,60"), Ok(d("12345.6")));
        assert_eq!(parse_decimal("12\u{a0}345"), Ok(d("12345")));
        assert_eq!(parse_decimal("-100"), Ok(d("-100")));
        assert_eq!(parse_decimal("−0,5"), Ok(d("-0.5")));
        assert_eq!(parse_decimal("0"), Ok(Decimal::ZERO));
    }

    #[test]
    fn rejects_invalid_decimals() {
        assert_eq!(parse_decimal(""), Err(FieldErrorKind::Required));
        assert_eq!(parse_decimal("  "), Err(FieldErrorKind::Required));
        for value in [
            "abc",
            "1,2,3",
            "1.",
            ",5",
            "-",
            "--1",
            "+1",
            "1e3",
            "1'000",
            "1 000.0.0",
            "12a",
        ] {
            assert_eq!(
                parse_decimal(value),
                Err(FieldErrorKind::NotDecimal),
                "{value}"
            );
        }
        assert_eq!(
            parse_decimal("99999999999999999999999999999999"),
            Err(FieldErrorKind::NumberTooLarge)
        );
    }

    #[test]
    fn parses_dates() {
        assert_eq!(parse_date("2026-10-23"), Ok(date!(2026 - 10 - 23)));
        assert_eq!(parse_date(""), Err(FieldErrorKind::Required));
        assert_eq!(parse_date("23. 10. 2026"), Err(FieldErrorKind::InvalidDate));
        assert_eq!(parse_date("2026-02-30"), Err(FieldErrorKind::InvalidDate));
        assert_eq!(format_date_input(date!(2026 - 01 - 05)), "2026-01-05");
    }

    fn item_form(quantity: &str, unit_price: &str, vat_rate: &str) -> ItemForm {
        ItemForm {
            quantity: quantity.into(),
            unit: "hod".into(),
            description: "Programování".into(),
            unit_price: unit_price.into(),
            vat_rate: vat_rate.into(),
        }
    }

    fn form() -> InvoiceForm {
        InvoiceForm {
            series_id: Some(1),
            customer_id: Some(2),
            issue_date: "2026-10-23".into(),
            taxable_date: "2026-10-23".into(),
            due_date: "2026-11-06".into(),
            currency: Currency::CZK,
            items: vec![item_form("10", "1 000", "21"), item_form("1", "-500", "21")],
        }
    }

    fn kinds(result: Result<InvoiceInput, ValidationErrors>) -> Vec<(Field, FieldErrorKind)> {
        result
            .unwrap_err()
            .0
            .into_iter()
            .map(|e| (e.field, e.kind))
            .collect()
    }

    fn quantity(index: usize) -> Field {
        item_field(index, ItemField::Quantity)
    }

    #[test]
    fn converts_valid_form() {
        let input = InvoiceInput::from_form(&form(), PAYER_NEW).unwrap();
        assert_eq!(input.series_id, Some(1));
        assert_eq!(input.customer_id, Some(2));
        assert_eq!(input.issue_date, date!(2026 - 10 - 23));
        assert_eq!(input.taxable_date, Some(date!(2026 - 10 - 23)));
        assert_eq!(input.due_date, date!(2026 - 11 - 06));
        assert_eq!(input.items.len(), 2);
        assert_eq!(input.items[0].unit_price, d("1000"));
        assert_eq!(input.items[1].unit_price, d("-500"));
        assert_eq!(input.items[0].vat_rate, Some(d("21")));
        // Výsledek převodu projde i serverovou validací.
        assert_eq!(input.validate(PAYER_NEW), Ok(()));
        assert_eq!(input.normalized(true), input);
    }

    #[test]
    fn non_payer_drops_vat_and_taxable_date() {
        let mut form = form();
        form.taxable_date = String::new();
        form.items[0].vat_rate = "nesmysl".into();
        let input = InvoiceInput::from_form(&form, NON_PAYER_NEW).unwrap();
        assert_eq!(input.taxable_date, None);
        assert!(input.items.iter().all(|item| item.vat_rate.is_none()));
        assert_eq!(input.validate(NON_PAYER_NEW), Ok(()));

        // Server zahodí sazby a DUZP, které neplátci pošle klient.
        let with_vat = InvoiceInput::from_form(&self::form(), PAYER_NEW).unwrap();
        let normalized = with_vat.normalized(false);
        assert_eq!(normalized.taxable_date, None);
        assert!(normalized.items.iter().all(|item| item.vat_rate.is_none()));
    }

    #[test]
    fn reports_all_form_errors_in_order() {
        let form = InvoiceForm {
            series_id: None,
            customer_id: None,
            issue_date: String::new(),
            taxable_date: "zítra".into(),
            due_date: String::new(),
            currency: Currency::CZK,
            items: vec![
                ItemForm {
                    quantity: "0".into(),
                    unit: " ".into(),
                    description: String::new(),
                    unit_price: "abc".into(),
                    vat_rate: String::new(),
                },
                ItemForm {
                    quantity: "1,23456".into(),
                    unit: "ks".into(),
                    description: "Myš".into(),
                    unit_price: "1000000000".into(),
                    vat_rate: "101".into(),
                },
                item_form("1", "1", "12,345"),
            ],
        };
        assert_eq!(
            kinds(InvoiceInput::from_form(&form, PAYER_NEW)),
            [
                (Field::Series, FieldErrorKind::Required),
                (Field::Customer, FieldErrorKind::Required),
                (Field::IssueDate, FieldErrorKind::Required),
                (Field::TaxableDate, FieldErrorKind::InvalidDate),
                (Field::DueDate, FieldErrorKind::Required),
                (quantity(0), FieldErrorKind::Zero),
                (item_field(0, ItemField::Unit), FieldErrorKind::Required),
                (
                    item_field(0, ItemField::Description),
                    FieldErrorKind::Required
                ),
                (
                    item_field(0, ItemField::UnitPrice),
                    FieldErrorKind::NotDecimal
                ),
                (item_field(0, ItemField::VatRate), FieldErrorKind::Required),
                (quantity(1), FieldErrorKind::TooManyDecimals(4)),
                (
                    item_field(1, ItemField::UnitPrice),
                    FieldErrorKind::NumberTooLarge
                ),
                (
                    item_field(1, ItemField::VatRate),
                    FieldErrorKind::VatRateOutOfRange
                ),
                (
                    item_field(2, ItemField::VatRate),
                    FieldErrorKind::TooManyDecimals(2)
                ),
            ]
        );
    }

    #[test]
    fn editing_does_not_require_series_and_customer() {
        let mut form = form();
        form.series_id = None;
        form.customer_id = None;
        let rules = InvoiceRules {
            vat_payer: true,
            creating: false,
        };
        let input = InvoiceInput::from_form(&form, rules).unwrap();
        assert_eq!(input.validate(rules), Ok(()));
        assert_eq!(
            kinds(InvoiceInput::from_form(&form, PAYER_NEW)),
            [
                (Field::Series, FieldErrorKind::Required),
                (Field::Customer, FieldErrorKind::Required),
            ]
        );
    }

    #[test]
    fn due_date_must_not_be_before_issue_date() {
        let mut form = form();
        form.due_date = "2026-10-22".into();
        assert_eq!(
            kinds(InvoiceInput::from_form(&form, PAYER_NEW)),
            [(Field::DueDate, FieldErrorKind::DueBeforeIssue)]
        );
        // Splatnost v den vystavení je v pořádku.
        form.due_date = "2026-10-23".into();
        assert!(InvoiceInput::from_form(&form, PAYER_NEW).is_ok());
    }

    #[test]
    fn invoice_needs_items() {
        let mut form = form();
        form.items.clear();
        assert_eq!(
            kinds(InvoiceInput::from_form(&form, PAYER_NEW)),
            [(Field::Items, FieldErrorKind::NoItems)]
        );
    }

    #[test]
    fn validate_matches_form_checks() {
        let valid = InvoiceInput::from_form(&form(), PAYER_NEW).unwrap();

        let mut input = valid.clone();
        input.series_id = None;
        input.taxable_date = None;
        input.due_date = date!(2026 - 10 - 01);
        input.items[0].quantity = Decimal::ZERO;
        input.items[0].unit = String::new();
        input.items[1].unit_price = d("0.00001");
        input.items[1].vat_rate = None;
        assert_eq!(
            kinds(input.validate(PAYER_NEW).map(|()| valid.clone())),
            [
                (Field::Series, FieldErrorKind::Required),
                (Field::TaxableDate, FieldErrorKind::Required),
                (Field::DueDate, FieldErrorKind::DueBeforeIssue),
                (quantity(0), FieldErrorKind::Zero),
                (item_field(0, ItemField::Unit), FieldErrorKind::Required),
                (
                    item_field(1, ItemField::UnitPrice),
                    FieldErrorKind::TooManyDecimals(4)
                ),
                (item_field(1, ItemField::VatRate), FieldErrorKind::Required),
            ]
        );

        let mut input = valid.clone();
        input.items.clear();
        input.items.push(InvoiceItem {
            vat_rate: Some(d("-1")),
            quantity: d("-1000000000"),
            ..valid.items[0].clone()
        });
        assert_eq!(
            kinds(input.validate(PAYER_NEW).map(|()| valid.clone())),
            [
                (quantity(0), FieldErrorKind::NumberTooLarge),
                (
                    item_field(0, ItemField::VatRate),
                    FieldErrorKind::VatRateOutOfRange
                ),
            ]
        );
    }

    #[test]
    fn normalizes_texts_and_numbers() {
        let mut input = InvoiceInput::from_form(&form(), PAYER_NEW).unwrap();
        input.items[0].unit = " hod ".into();
        input.items[0].description = "\tProgramování ".into();
        input.items[0].quantity = d("10.00");
        input.items[0].vat_rate = Some(d("21.0"));
        let normalized = input.normalized(true);
        assert_eq!(normalized.items[0].unit, "hod");
        assert_eq!(normalized.items[0].description, "Programování");
        assert_eq!(normalized.items[0].quantity.to_string(), "10");
        assert_eq!(normalized.items[0].vat_rate.unwrap().to_string(), "21");
    }

    #[test]
    fn lenient_item_for_live_totals() {
        let item = item_form("1,5", "100", "21");
        assert_eq!(item.base_lenient(), Some(d("150")));
        assert_eq!(item.to_item_lenient().unwrap().vat_rate, Some(d("21")));
        assert_eq!(item_form("", "100", "21").base_lenient(), None);
        assert_eq!(item_form("1", "abc", "21").base_lenient(), None);
        // Obří čísla se do výpočtu nepustí, aby nepřetekla.
        assert_eq!(item_form("999999999999", "1", "21").base_lenient(), None);
        assert_eq!(
            item_form("1", "100", "x")
                .to_item_lenient()
                .unwrap()
                .vat_rate,
            None
        );
    }

    #[test]
    fn item_field_errors_have_stable_json_and_messages() {
        let error = FieldError {
            field: item_field(2, ItemField::UnitPrice),
            kind: FieldErrorKind::TooManyDecimals(4),
        };
        let json = serde_json::to_value(error).unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "field": {"item": {"index": 2, "field": "unit_price"}},
                "kind": {"too_many_decimals": 4},
            })
        );
        assert_eq!(serde_json::from_value::<FieldError>(json).unwrap(), error);
        assert_eq!(
            error.to_string(),
            "Item 3 unit price can have at most 4 decimal places"
        );
        assert_eq!(
            FieldError {
                field: Field::DueDate,
                kind: FieldErrorKind::DueBeforeIssue
            }
            .to_string(),
            "Due date must not be before issue date"
        );
        assert_eq!(
            serde_json::to_value(Field::TaxableDate).unwrap(),
            "taxable_date"
        );
    }
}
