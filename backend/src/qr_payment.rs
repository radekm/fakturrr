//! QR Platba: řetězec ve formátu SPAYD a QR kód jako SVG.
//!
//! `SPD*1.0*ACC:<IBAN>*AM:<částka>*CC:CZK*X-VS:<VS>*MSG:<zpráva>`
//!
//! - částka s tečkou a dvěma desetinnými místy, kladná, nejvýše 10 znaků
//!   (do 9 999 999,99),
//! - zpráva bez znaku `*` (odděluje pole), nejvýše 60 znaků.
//!
//! Pokud platbu nejde zakódovat (nulová nebo záporná částka), QR kód se nevytvoří.

use qrcode2::{EcLevel, QrCode, render::svg};
use rust_decimal::Decimal;
use shared::{Currency, calc::round_money};

/// Nejvyšší částka, která se vejde do pole `AM` (10 znaků).
const MAX_AMOUNT: Decimal = Decimal::from_parts(999_999_999, 0, 0, false, 2);
/// Nejvyšší délka pole `MSG`.
const MAX_MESSAGE_CHARS: usize = 60;

/// Údaje platby pro QR kód.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Payment<'a> {
    /// IBAN bez mezer.
    pub iban: &'a str,
    pub amount: Decimal,
    pub currency: Currency,
    pub variable_symbol: &'a str,
    pub message: &'a str,
}

/// Řetězec SPAYD, `None`, když částka není kladná nebo je příliš velká.
pub fn spayd(payment: &Payment) -> Option<String> {
    let mut amount = round_money(payment.amount);
    if amount <= Decimal::ZERO || amount > MAX_AMOUNT {
        return None;
    }
    amount.rescale(2);

    let iban: String = payment
        .iban
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    let message: String = payment
        .message
        .chars()
        .filter(|c| *c != '*')
        .take(MAX_MESSAGE_CHARS)
        .collect();

    Some(format!(
        "SPD*1.0*ACC:{iban}*AM:{amount}*CC:{}*X-VS:{}*MSG:{}",
        payment.currency.code(),
        payment.variable_symbol,
        message.trim()
    ))
}

/// QR kód jako SVG včetně klidové zóny kolem (bez ní ho čtečky hůř najdou).
/// Úroveň opravy chyb M, jak doporučuje specifikace QR Platby.
pub fn qr_svg(text: &str) -> anyhow::Result<String> {
    let code = QrCode::with_error_correction_level(text, EcLevel::M)?;
    Ok(code.render::<svg::Color>().module_dimensions(4, 4).build())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    fn d(s: &str) -> Decimal {
        Decimal::from_str(s).unwrap()
    }

    fn payment(amount: &str) -> Payment<'static> {
        Payment {
            iban: "CZ65 0800 0000 1920 0014 5399",
            amount: d(amount),
            currency: Currency::CZK,
            variable_symbol: "26015",
            message: "Faktura 26-015",
        }
    }

    #[test]
    fn builds_spayd() {
        assert_eq!(
            spayd(&payment("11495")).as_deref(),
            Some(
                "SPD*1.0*ACC:CZ6508000000192000145399*AM:11495.00*CC:CZK*X-VS:26015*MSG:Faktura 26-015"
            )
        );
        assert!(
            spayd(&payment("3631.505"))
                .unwrap()
                .contains("*AM:3631.51*")
        );
        assert!(spayd(&payment("0.5")).unwrap().contains("*AM:0.50*"));
        assert!(
            spayd(&payment("9999999.99"))
                .unwrap()
                .contains("*AM:9999999.99*")
        );
    }

    #[test]
    fn rejects_amounts_that_cannot_be_paid() {
        assert_eq!(spayd(&payment("0")), None);
        assert_eq!(spayd(&payment("0.004")), None);
        assert_eq!(spayd(&payment("-100")), None);
        assert_eq!(spayd(&payment("10000000")), None);
    }

    #[test]
    fn message_has_no_separators_and_is_limited() {
        let mut p = payment("100");
        p.message = "Faktura *26-015* ";
        assert!(spayd(&p).unwrap().ends_with("*MSG:Faktura 26-015"));

        let long = "x".repeat(100);
        p.message = &long;
        let text = spayd(&p).unwrap();
        assert!(text.ends_with(&format!("*MSG:{}", "x".repeat(60))));
    }

    #[test]
    fn renders_svg() {
        let svg = qr_svg(&spayd(&payment("11495")).unwrap()).unwrap();
        assert!(svg.starts_with("<?xml"));
        assert!(svg.contains("<svg"));
        assert!(svg.contains("<path"));
    }
}
