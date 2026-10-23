//! Výpočet součtů faktury a rekapitulace DPH.
//!
//! - Základ položky = počet × cena za MJ, zaokrouhleno na haléře.
//! - DPH se počítá z rekapitulace: součet základů dané sazby × sazba / 100,
//!   zaokrouhleno na haléře.
//! - Částka k úhradě zůstává na haléře, na celé koruny se nezaokrouhluje.

use rust_decimal::{Decimal, RoundingStrategy};
use serde::{Deserialize, Serialize};

use crate::model::InvoiceItem;

/// Jeden řádek rekapitulace DPH.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VatLine {
    /// Sazba v procentech.
    pub rate: Decimal,
    pub base: Decimal,
    pub vat: Decimal,
}

/// Součty faktury.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Totals {
    /// Rekapitulace po sazbách, seřazená vzestupně podle sazby.
    /// U neplátce DPH prázdná.
    pub vat_lines: Vec<VatLine>,
    pub total_without_vat: Decimal,
    pub total_vat: Decimal,
    pub total_with_vat: Decimal,
}

/// Zaokrouhlení na haléře, polovina od nuly (obchodní zaokrouhlení).
pub fn round_money(value: Decimal) -> Decimal {
    value.round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero)
}

/// Základ položky (bez DPH).
pub fn item_base(item: &InvoiceItem) -> Decimal {
    round_money(item.quantity * item.unit_price)
}

/// Spočítá součty faktury.
///
/// `vat_payer` určuje, zda se počítá DPH (bere se ze snímku dodavatele).
/// U plátce se položka bez sazby počítá jako 0 %.
pub fn totals(items: &[InvoiceItem], vat_payer: bool) -> Totals {
    let total_without_vat: Decimal = items.iter().map(item_base).sum();

    if !vat_payer {
        return Totals {
            vat_lines: Vec::new(),
            total_without_vat,
            total_vat: Decimal::ZERO,
            total_with_vat: total_without_vat,
        };
    }

    let mut vat_lines: Vec<VatLine> = Vec::new();
    for item in items {
        let rate = item.vat_rate.unwrap_or(Decimal::ZERO).normalize();
        let base = item_base(item);
        match vat_lines.iter_mut().find(|line| line.rate == rate) {
            Some(line) => line.base += base,
            None => vat_lines.push(VatLine {
                rate,
                base,
                vat: Decimal::ZERO,
            }),
        }
    }

    vat_lines.sort_by_key(|line| line.rate);
    for line in &mut vat_lines {
        line.vat = round_money(line.base * line.rate / Decimal::ONE_HUNDRED);
    }

    let total_vat: Decimal = vat_lines.iter().map(|line| line.vat).sum();

    Totals {
        vat_lines,
        total_without_vat,
        total_vat,
        total_with_vat: total_without_vat + total_vat,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    fn d(s: &str) -> Decimal {
        Decimal::from_str(s).unwrap()
    }

    fn item(quantity: &str, unit_price: &str, vat_rate: Option<&str>) -> InvoiceItem {
        InvoiceItem {
            quantity: d(quantity),
            unit: "ks".into(),
            description: "Položka".into(),
            unit_price: d(unit_price),
            vat_rate: vat_rate.map(d),
        }
    }

    #[test]
    fn item_base_rounds_to_hellers() {
        assert_eq!(item_base(&item("3", "0.333", None)), d("1.00"));
        assert_eq!(item_base(&item("1", "0.005", None)), d("0.01"));
        assert_eq!(item_base(&item("1.5", "1000", None)), d("1500"));
    }

    #[test]
    fn non_payer_has_no_vat() {
        let items = [item("2", "500", None), item("1", "99.90", None)];
        let t = totals(&items, false);
        assert!(t.vat_lines.is_empty());
        assert_eq!(t.total_without_vat, d("1099.90"));
        assert_eq!(t.total_vat, Decimal::ZERO);
        assert_eq!(t.total_with_vat, d("1099.90"));
    }

    #[test]
    fn payer_groups_by_rate() {
        let items = [
            item("10", "1000", Some("21")),
            item("1", "500", Some("12")),
            item("2", "250", Some("21.0")),
        ];
        let t = totals(&items, true);

        assert_eq!(
            t.vat_lines,
            vec![
                VatLine {
                    rate: d("12"),
                    base: d("500"),
                    vat: d("60.00")
                },
                VatLine {
                    rate: d("21"),
                    base: d("10500"),
                    vat: d("2205.00")
                },
            ]
        );
        assert_eq!(t.total_without_vat, d("11000"));
        assert_eq!(t.total_vat, d("2265.00"));
        assert_eq!(t.total_with_vat, d("13265.00"));
    }

    #[test]
    fn vat_is_computed_from_summed_base_not_per_item() {
        // Deset položek po 0,07 Kč se sazbou 21 %:
        // po položkách by vyšlo 10 × round(0,0147) = 10 × 0,01 = 0,10 Kč,
        // ze součtu základů round(0,70 × 0,21 = 0,147) = 0,15 Kč.
        let items: Vec<_> = (0..10).map(|_| item("1", "0.07", Some("21"))).collect();
        let t = totals(&items, true);
        assert_eq!(t.total_without_vat, d("0.70"));
        assert_eq!(t.total_vat, d("0.15"));
        assert_eq!(t.total_with_vat, d("0.85"));
    }

    #[test]
    fn payer_item_without_rate_counts_as_zero_percent() {
        let t = totals(&[item("1", "100", None)], true);
        assert_eq!(
            t.vat_lines,
            vec![VatLine {
                rate: d("0"),
                base: d("100"),
                vat: d("0")
            }]
        );
        assert_eq!(t.total_with_vat, d("100"));
    }

    #[test]
    fn empty_invoice_is_zero() {
        let t = totals(&[], true);
        assert!(t.vat_lines.is_empty());
        assert_eq!(t.total_with_vat, Decimal::ZERO);
    }
}
