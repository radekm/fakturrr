//! České zobrazení čísel, částek a dat (klient, později i PDF).
//!
//! Desetinná čárka, tisíce oddělené nezlomitelnou mezerou: `12 345,50 Kč`.

use rust_decimal::Decimal;
use time::Date;

use crate::{calc::round_money, model::Currency};

/// Nezlomitelná mezera mezi tisíci a před měnou.
const NBSP: char = '\u{a0}';

/// Vloží oddělovače tisíců do celé části (bez znaménka).
fn group_thousands(digits: &str) -> String {
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(NBSP);
        }
        out.push(c);
    }
    out
}

/// Číslo s desetinnou čárkou a oddělovači tisíců, desetinná místa podle hodnoty.
fn format(value: Decimal) -> String {
    let text = value.abs().to_string();
    let (whole, fraction) = match text.split_once('.') {
        Some((whole, fraction)) => (whole, Some(fraction)),
        None => (text.as_str(), None),
    };
    let mut out = String::new();
    if value.is_sign_negative() && !value.is_zero() {
        out.push('-');
    }
    out.push_str(&group_thousands(whole));
    if let Some(fraction) = fraction {
        out.push(',');
        out.push_str(fraction);
    }
    out
}

/// Částka na dvě desetinná místa, např. `12 345,50`.
pub fn money(value: Decimal) -> String {
    let mut value = round_money(value);
    value.rescale(2);
    format(value)
}

/// Částka s měnou, např. `12 345,50 Kč`.
pub fn money_with_currency(value: Decimal, currency: Currency) -> String {
    format!("{}{NBSP}{}", money(value), currency.symbol())
}

/// Cena za MJ: aspoň dvě desetinná místa, víc jen tehdy, když je cena má
/// (např. `0,3333`). Na rozdíl od [`money`] nezaokrouhluje.
pub fn price(value: Decimal) -> String {
    let mut value = value.normalize();
    if value.scale() < 2 {
        value.rescale(2);
    }
    format(value)
}

/// Číslo bez zbytečných nul, např. počet `1,5` nebo sazba `21`.
pub fn decimal(value: Decimal) -> String {
    format(value.normalize())
}

/// Číslo pro textové pole formuláře: desetinná čárka, bez oddělovačů tisíců.
pub fn decimal_input(value: Decimal) -> String {
    value.normalize().to_string().replace('.', ",")
}

/// Datum, např. `23. 10. 2026`.
pub fn date(value: Date) -> String {
    format!(
        "{}. {}. {}",
        value.day(),
        u8::from(value.month()),
        value.year()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;
    use time::macros::date;

    fn d(s: &str) -> Decimal {
        Decimal::from_str(s).unwrap()
    }

    #[test]
    fn formats_money() {
        assert_eq!(money(d("0")), "0,00");
        assert_eq!(money(d("5")), "5,00");
        assert_eq!(money(d("999.5")), "999,50");
        assert_eq!(money(d("1000")), "1\u{a0}000,00");
        assert_eq!(money(d("12345.678")), "12\u{a0}345,68");
        assert_eq!(money(d("1234567.1")), "1\u{a0}234\u{a0}567,10");
        assert_eq!(money(d("-500")), "-500,00");
        assert_eq!(money(d("-1234.5")), "-1\u{a0}234,50");
        assert_eq!(money(d("-0.001")), "0,00");
        assert_eq!(
            money_with_currency(d("13265"), Currency::CZK),
            "13\u{a0}265,00\u{a0}Kč"
        );
    }

    #[test]
    fn formats_prices() {
        assert_eq!(price(d("1000")), "1\u{a0}000,00");
        assert_eq!(price(d("99.9")), "99,90");
        assert_eq!(price(d("0.3333")), "0,3333");
        assert_eq!(price(d("1250.125")), "1\u{a0}250,125");
        assert_eq!(price(d("-500.00")), "-500,00");
    }

    #[test]
    fn formats_decimals() {
        assert_eq!(decimal(d("1.50")), "1,5");
        assert_eq!(decimal(d("21.00")), "21");
        assert_eq!(decimal(d("12000")), "12\u{a0}000");
        assert_eq!(decimal_input(d("12000.50")), "12000,5");
        assert_eq!(decimal_input(d("-0.25")), "-0,25");
        assert_eq!(decimal_input(d("100")), "100");
    }

    #[test]
    fn formats_dates() {
        assert_eq!(date(date!(2026 - 10 - 23)), "23. 10. 2026");
        assert_eq!(date(date!(2027 - 01 - 05)), "5. 1. 2027");
    }
}
