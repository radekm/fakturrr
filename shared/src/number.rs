//! Číslo faktury `rr-xxx` a variabilní symbol `rrxxx`.

use std::fmt;

/// Číslo faktury: rok číselné řady a pořadové číslo v řadě. Rok řady se
/// nemusí shodovat s rokem data vystavení (lednová faktura v řadě minulého roku).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct InvoiceNumber {
    /// Celý rok číselné řady, např. 2026.
    pub year: i32,
    /// Pořadové číslo v řadě, od 1.
    pub seq: u32,
}

impl InvoiceNumber {
    pub fn new(year: i32, seq: u32) -> Self {
        Self { year, seq }
    }

    /// Poslední dvojčíslí roku.
    pub fn short_year(&self) -> i32 {
        self.year.rem_euclid(100)
    }

    /// Variabilní symbol, např. `26001`.
    pub fn variable_symbol(&self) -> String {
        format!("{:02}{:03}", self.short_year(), self.seq)
    }
}

impl fmt::Display for InvoiceNumber {
    /// Číslo faktury, např. `26-001`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:02}-{:03}", self.short_year(), self.seq)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_number_and_variable_symbol() {
        let n = InvoiceNumber::new(2026, 1);
        assert_eq!(n.to_string(), "26-001");
        assert_eq!(n.variable_symbol(), "26001");
    }

    #[test]
    fn keeps_leading_zero_in_year() {
        let n = InvoiceNumber::new(2105, 42);
        assert_eq!(n.to_string(), "05-042");
        assert_eq!(n.variable_symbol(), "05042");
    }

    #[test]
    fn grows_beyond_three_digits() {
        let n = InvoiceNumber::new(2026, 1234);
        assert_eq!(n.to_string(), "26-1234");
        assert_eq!(n.variable_symbol(), "261234");
    }
}
