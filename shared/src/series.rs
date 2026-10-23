//! Číselné řady faktur.
//!
//! Každá řada patří k jednomu roku (2000–2099, aby prefix čísla byl dvoumístný).
//! Další číslo se neukládá, ale počítá z faktur v řadě a z hodnoty „začít od“.

use serde::{Deserialize, Serialize};

use crate::{
    number::InvoiceNumber,
    validation::{Field, FieldError, FieldErrorKind, ValidationErrors},
};

/// Povolený rozsah roku řady.
pub const MIN_YEAR: i32 = 2000;
pub const MAX_YEAR: i32 = 2099;

/// Nejvyšší „začít od“. Variabilní symbol (`rr` + pořadí) smí mít nejvýše 10 číslic,
/// na pořadí tedy zbývá 8.
pub const MAX_START_FROM: u32 = 99_999_999;

/// Vstup pro založení nebo úpravu řady.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct NumberSeriesInput {
    pub year: i32,
    pub start_from: u32,
}

/// Uložená řada včetně odvozených údajů.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct NumberSeries {
    pub id: i64,
    pub year: i32,
    pub start_from: u32,
    /// Počet faktur v řadě.
    pub invoice_count: u32,
    /// Nejvyšší použité pořadí, `None` u řady bez faktur.
    pub last_seq: Option<u32>,
    /// Číslo, které dostane příští faktura v řadě.
    pub next_number: InvoiceNumber,
}

impl NumberSeries {
    /// Řadu s fakturami nejde smazat ani jí změnit rok.
    pub fn has_invoices(&self) -> bool {
        self.invoice_count > 0
    }

    /// Číslo, které by dostala příští faktura po změně „začít od“.
    pub fn next_number_with(&self, start_from: u32) -> InvoiceNumber {
        InvoiceNumber::new(self.year, next_seq(self.last_seq, start_from))
    }
}

/// Další pořadové číslo v řadě: vyšší z hodnot „nejvyšší použité + 1“ a „začít od“.
pub fn next_seq(max_used: Option<u32>, start_from: u32) -> u32 {
    match max_used {
        Some(max) => (max + 1).max(start_from),
        None => start_from,
    }
}

fn year_error(year: i32) -> Option<FieldError> {
    (!(MIN_YEAR..=MAX_YEAR).contains(&year)).then_some(FieldError {
        field: Field::Year,
        kind: FieldErrorKind::YearOutOfRange,
    })
}

fn start_from_error(start_from: u32) -> Option<FieldError> {
    (!(1..=MAX_START_FROM).contains(&start_from)).then_some(FieldError {
        field: Field::StartFrom,
        kind: FieldErrorKind::StartFromOutOfRange,
    })
}

/// Celé nezáporné číslo z textového pole (mezery se ignorují).
/// Číslo, které se nevejde do typu, je mimo rozsah (`out_of_range`).
fn parse_number<T: std::str::FromStr>(
    field: Field,
    value: &str,
    out_of_range: FieldErrorKind,
) -> Result<T, FieldError> {
    let value: String = value.chars().filter(|c| !c.is_whitespace()).collect();
    let kind = if value.is_empty() {
        FieldErrorKind::Required
    } else if !value.bytes().all(|b| b.is_ascii_digit()) {
        FieldErrorKind::NotNumber
    } else {
        match value.parse() {
            Ok(number) => return Ok(number),
            Err(_) => out_of_range,
        }
    };
    Err(FieldError { field, kind })
}

impl NumberSeriesInput {
    /// Ověří rozsah roku a „začít od“.
    pub fn validate(&self) -> Result<(), ValidationErrors> {
        let errors: Vec<_> = [year_error(self.year), start_from_error(self.start_from)]
            .into_iter()
            .flatten()
            .collect();
        if errors.is_empty() {
            Ok(())
        } else {
            Err(ValidationErrors(errors))
        }
    }

    /// Vstup z textových polí formuláře: převod na čísla a validace.
    pub fn from_form(year: &str, start_from: &str) -> Result<Self, ValidationErrors> {
        let year = parse_number::<i32>(Field::Year, year, FieldErrorKind::YearOutOfRange)
            .and_then(|year| year_error(year).map_or(Ok(year), Err));
        let start_from = parse_number::<u32>(
            Field::StartFrom,
            start_from,
            FieldErrorKind::StartFromOutOfRange,
        )
        .and_then(|start| start_from_error(start).map_or(Ok(start), Err));

        match (year, start_from) {
            (Ok(year), Ok(start_from)) => Ok(NumberSeriesInput { year, start_from }),
            (year, start_from) => Err(ValidationErrors(
                [year.err(), start_from.err()]
                    .into_iter()
                    .flatten()
                    .collect(),
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn next_seq_takes_higher_of_used_and_start() {
        assert_eq!(next_seq(None, 1), 1);
        assert_eq!(next_seq(None, 15), 15);
        assert_eq!(next_seq(Some(3), 1), 4);
        // Zvýšené „začít od“ čísla přeskočí.
        assert_eq!(next_seq(Some(3), 15), 15);
        // Snížené „začít od“ nic nerozbije.
        assert_eq!(next_seq(Some(20), 15), 21);
        assert_eq!(next_seq(Some(14), 15), 15);
    }

    #[test]
    fn validates_ranges() {
        let ok = |year, start_from| NumberSeriesInput { year, start_from }.validate();
        assert_eq!(ok(2000, 1), Ok(()));
        assert_eq!(ok(2099, MAX_START_FROM), Ok(()));

        let kinds = |year, start_from| {
            NumberSeriesInput { year, start_from }
                .validate()
                .unwrap_err()
                .0
                .into_iter()
                .map(|e| (e.field, e.kind))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            kinds(1999, 1),
            [(Field::Year, FieldErrorKind::YearOutOfRange)]
        );
        assert_eq!(
            kinds(2100, 0),
            [
                (Field::Year, FieldErrorKind::YearOutOfRange),
                (Field::StartFrom, FieldErrorKind::StartFromOutOfRange),
            ]
        );
        assert_eq!(
            kinds(2026, MAX_START_FROM + 1),
            [(Field::StartFrom, FieldErrorKind::StartFromOutOfRange)]
        );
    }

    fn form_kinds(year: &str, start_from: &str) -> Vec<(Field, FieldErrorKind)> {
        NumberSeriesInput::from_form(year, start_from)
            .unwrap_err()
            .0
            .into_iter()
            .map(|e| (e.field, e.kind))
            .collect()
    }

    #[test]
    fn parses_form() {
        assert_eq!(
            NumberSeriesInput::from_form(" 2026 ", "1 5"),
            Ok(NumberSeriesInput {
                year: 2026,
                start_from: 15
            })
        );
    }

    #[test]
    fn reports_form_errors() {
        assert_eq!(
            form_kinds("", ""),
            [
                (Field::Year, FieldErrorKind::Required),
                (Field::StartFrom, FieldErrorKind::Required),
            ]
        );
        assert_eq!(
            form_kinds("26", "abc"),
            [
                (Field::Year, FieldErrorKind::YearOutOfRange),
                (Field::StartFrom, FieldErrorKind::NotNumber),
            ]
        );
        assert_eq!(
            form_kinds("-2026", "0"),
            [
                (Field::Year, FieldErrorKind::NotNumber),
                (Field::StartFrom, FieldErrorKind::StartFromOutOfRange),
            ]
        );
        // Číslo, které se nevejde do typu.
        assert_eq!(
            form_kinds("2026", "99999999999999999999"),
            [(Field::StartFrom, FieldErrorKind::StartFromOutOfRange)]
        );
        assert_eq!(
            form_kinds("1.5", "1"),
            [(Field::Year, FieldErrorKind::NotNumber)]
        );
    }

    #[test]
    fn series_json_contains_next_number() {
        let series = NumberSeries {
            id: 1,
            year: 2026,
            start_from: 15,
            invoice_count: 0,
            last_seq: None,
            next_number: InvoiceNumber::new(2026, 15),
        };
        let json = serde_json::to_value(series).unwrap();
        assert_eq!(json["next_number"]["year"], 2026);
        assert_eq!(json["next_number"]["seq"], 15);
        assert!(!series.has_invoices());

        let used = NumberSeries {
            invoice_count: 2,
            last_seq: Some(20),
            next_number: InvoiceNumber::new(2026, 21),
            ..series
        };
        assert_eq!(used.next_number_with(1).to_string(), "26-021");
        assert_eq!(used.next_number_with(30).to_string(), "26-030");
    }
}
