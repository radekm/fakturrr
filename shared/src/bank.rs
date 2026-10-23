//! Číslo bankovního účtu v českém tvaru `předčíslí-číslo/kód banky` a převod na IBAN.
//!
//! Pravidla podle vyhlášky ČNB č. 169/2011 Sb.:
//! - předčíslí má nejvýše 6 číslic a je nepovinné,
//! - základní část má 2–10 číslic (alespoň dvě platné, tedy bez úvodních nul),
//! - kód banky má právě 4 číslice,
//! - předčíslí i základní část musí projít kontrolou modulo 11.

use std::{fmt, str::FromStr};

use serde::{Deserialize, Serialize};

/// Váhy pro kontrolu modulo 11 předčíslí (zarovnaného na 6 číslic).
const PREFIX_WEIGHTS: [u32; 6] = [10, 5, 8, 4, 2, 1];
/// Váhy pro kontrolu modulo 11 základní části (zarovnané na 10 číslic).
const NUMBER_WEIGHTS: [u32; 10] = [6, 3, 7, 9, 10, 5, 8, 4, 2, 1];

/// Rozparsované a ověřené číslo účtu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BankAccount {
    /// Předčíslí, 0 = bez předčíslí.
    prefix: u32,
    /// Základní část čísla účtu.
    number: u64,
    /// Kód banky, vždy 4 číslice (včetně úvodních nul, např. `0100`).
    bank_code: String,
}

/// Důvod, proč číslo účtu není platné.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BankAccountError {
    /// Chybí `/` s kódem banky nebo je tvar jinak nečitelný.
    Format,
    /// Předčíslí není 1–6 číslic.
    PrefixFormat,
    /// Předčíslí neprošlo kontrolou modulo 11.
    PrefixChecksum,
    /// Základní část není 2–10 číslic.
    NumberFormat,
    /// Základní část neprošla kontrolou modulo 11.
    NumberChecksum,
    /// Kód banky není 4 číslice.
    BankCodeFormat,
}

impl fmt::Display for BankAccountError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            BankAccountError::Format => {
                "account number must be in the form prefix-number/bank code (prefix is optional)"
            }
            BankAccountError::PrefixFormat => "account prefix must have 1 to 6 digits",
            BankAccountError::PrefixChecksum => "account prefix has an invalid checksum",
            BankAccountError::NumberFormat => "account number must have 2 to 10 digits",
            BankAccountError::NumberChecksum => "account number has an invalid checksum",
            BankAccountError::BankCodeFormat => "bank code must have exactly 4 digits",
        })
    }
}

impl std::error::Error for BankAccountError {}

impl BankAccount {
    /// Předčíslí, pokud je.
    pub fn prefix(&self) -> Option<u32> {
        (self.prefix != 0).then_some(self.prefix)
    }

    pub fn number(&self) -> u64 {
        self.number
    }

    pub fn bank_code(&self) -> &str {
        &self.bank_code
    }

    /// IBAN bez mezer, např. `CZ6508000000192000145399`.
    ///
    /// `CZkk` + kód banky + předčíslí (6 číslic) + číslo (10 číslic),
    /// kontrolní číslice `kk` podle ISO 7064 (MOD 97-10).
    pub fn to_iban(&self) -> String {
        let bban = format!("{}{:06}{:010}", self.bank_code, self.prefix, self.number);
        // Kontrolní číslice: BBAN + "CZ00" převedené na číslice, 98 - (zbytek po dělení 97).
        let check = 98 - mod97(&format!("{bban}CZ00"));
        format!("CZ{check:02}{bban}")
    }
}

impl FromStr for BankAccount {
    type Err = BankAccountError;

    /// Přijímá `číslo/kód` nebo `předčíslí-číslo/kód`. Mezery se ignorují.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let s: String = s.chars().filter(|c| !c.is_whitespace()).collect();

        let (account, bank_code) = s.split_once('/').ok_or(BankAccountError::Format)?;
        let (prefix, number) = match account.split_once('-') {
            Some((prefix, number)) => (Some(prefix), number),
            None => (None, account),
        };

        if bank_code.len() != 4 || !all_digits(bank_code) {
            return Err(BankAccountError::BankCodeFormat);
        }

        let prefix = match prefix {
            None => 0,
            Some(p) if !p.is_empty() && p.len() <= 6 && all_digits(p) => {
                p.parse().map_err(|_| BankAccountError::PrefixFormat)?
            }
            Some(_) => return Err(BankAccountError::PrefixFormat),
        };

        if number.is_empty() || number.len() > 10 || !all_digits(number) {
            return Err(BankAccountError::NumberFormat);
        }
        let number: u64 = number.parse().map_err(|_| BankAccountError::NumberFormat)?;
        // Alespoň dvě platné číslice.
        if number < 10 {
            return Err(BankAccountError::NumberFormat);
        }

        if !mod11_ok(u64::from(prefix), &PREFIX_WEIGHTS) {
            return Err(BankAccountError::PrefixChecksum);
        }
        if !mod11_ok(number, &NUMBER_WEIGHTS) {
            return Err(BankAccountError::NumberChecksum);
        }

        Ok(BankAccount {
            prefix,
            number,
            bank_code: bank_code.to_string(),
        })
    }
}

impl fmt::Display for BankAccount {
    /// Kanonický tvar bez úvodních nul, např. `19-2000145399/0800`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.prefix != 0 {
            write!(f, "{}-", self.prefix)?;
        }
        write!(f, "{}/{}", self.number, self.bank_code)
    }
}

/// IBAN rozdělený mezerami po čtyřech znacích (pro zobrazení).
pub fn format_iban(iban: &str) -> String {
    let chars: Vec<char> = iban.chars().filter(|c| !c.is_whitespace()).collect();
    chars
        .chunks(4)
        .map(|chunk| chunk.iter().collect::<String>())
        .collect::<Vec<_>>()
        .join(" ")
}

fn all_digits(s: &str) -> bool {
    s.bytes().all(|b| b.is_ascii_digit())
}

/// Vážený součet číslic (zarovnaných zprava na délku vah) musí být dělitelný 11.
fn mod11_ok(value: u64, weights: &[u32]) -> bool {
    let mut value = value;
    let mut sum = 0;
    for weight in weights.iter().rev() {
        sum += (value % 10) as u32 * weight;
        value /= 10;
    }
    sum % 11 == 0
}

/// Zbytek po dělení 97 čísla zapsaného číslicemi a písmeny (A = 10 … Z = 35).
fn mod97(s: &str) -> u32 {
    let mut rem = 0;
    for c in s.chars() {
        let value = c
            .to_digit(36)
            .expect("IBAN contains only digits and letters");
        rem = if value < 10 {
            (rem * 10 + value) % 97
        } else {
            (rem * 100 + value) % 97
        };
    }
    rem
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(s: &str) -> Result<BankAccount, BankAccountError> {
        s.parse()
    }

    #[test]
    fn parses_account_with_prefix() {
        let account = parse("19-2000145399/0800").unwrap();
        assert_eq!(account.prefix(), Some(19));
        assert_eq!(account.number(), 2000145399);
        assert_eq!(account.bank_code(), "0800");
        assert_eq!(account.to_string(), "19-2000145399/0800");
    }

    #[test]
    fn parses_account_without_prefix() {
        let account = parse("2000145399/0800").unwrap();
        assert_eq!(account.prefix(), None);
        assert_eq!(account.to_string(), "2000145399/0800");
    }

    #[test]
    fn ignores_whitespace_and_leading_zeros() {
        let account = parse(" 000019 - 2000145399 / 0800 ").unwrap();
        assert_eq!(account.to_string(), "19-2000145399/0800");
        // Nulové předčíslí je totéž co žádné.
        assert_eq!(parse("0-2000145399/0800").unwrap().prefix(), None);
    }

    #[test]
    fn rejects_bad_format() {
        assert_eq!(parse(""), Err(BankAccountError::Format));
        assert_eq!(parse("2000145399"), Err(BankAccountError::Format));
        assert_eq!(
            parse("2000145399/800"),
            Err(BankAccountError::BankCodeFormat)
        );
        assert_eq!(
            parse("2000145399/08a0"),
            Err(BankAccountError::BankCodeFormat)
        );
        assert_eq!(parse("2000145399/"), Err(BankAccountError::BankCodeFormat));
        assert_eq!(
            parse("-2000145399/0800"),
            Err(BankAccountError::PrefixFormat)
        );
        assert_eq!(
            parse("1234567-2000145399/0800"),
            Err(BankAccountError::PrefixFormat)
        );
        assert_eq!(
            parse("1-2-2000145399/0800"),
            Err(BankAccountError::NumberFormat)
        );
        assert_eq!(parse("19-/0800"), Err(BankAccountError::NumberFormat));
        assert_eq!(
            parse("12345678901/0100"),
            Err(BankAccountError::NumberFormat)
        );
        // Jen jedna platná číslice.
        assert_eq!(
            parse("0000000001/0100"),
            Err(BankAccountError::NumberFormat)
        );
    }

    #[test]
    fn checks_mod11() {
        assert_eq!(
            parse("18-2000145399/0800"),
            Err(BankAccountError::PrefixChecksum)
        );
        assert_eq!(
            parse("19-2000145398/0800"),
            Err(BankAccountError::NumberChecksum)
        );
        assert_eq!(
            parse("123456789/0100"),
            Err(BankAccountError::NumberChecksum)
        );
        // Platné číslo s nulami uvnitř.
        assert!(parse("1000000005/0300").is_ok());
    }

    #[test]
    fn converts_to_iban() {
        // Vzorový příklad České národní banky.
        assert_eq!(
            parse("19-2000145399/0800").unwrap().to_iban(),
            "CZ6508000000192000145399"
        );
        assert_eq!(
            parse("178124-4159/0710").unwrap().to_iban(),
            "CZ6907101781240000004159"
        );
    }

    #[test]
    fn iban_check_digits_validate() {
        // Celý IBAN přesunutý podle ISO 13616 musí dát zbytek 1.
        for account in ["19-2000145399/0800", "1000000005/0300", "178124-4159/0710"] {
            let iban = parse(account).unwrap().to_iban();
            assert_eq!(iban.len(), 24);
            let rearranged = format!("{}{}", &iban[4..], &iban[..4]);
            assert_eq!(mod97(&rearranged), 1, "{iban}");
        }
    }

    #[test]
    fn formats_iban_in_groups() {
        assert_eq!(
            format_iban("CZ6508000000192000145399"),
            "CZ65 0800 0000 1920 0014 5399"
        );
    }
}
