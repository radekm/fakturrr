//! České texty pro uživatele: chyby operací a chyby polí formulářů.
//!
//! Anglické hlášky z `backend` jdou jen do logu, uživatel vidí tyhle.

use backend::{AppError, Conflict};
use shared::{BankAccountError, FieldErrorKind, IcoError};

/// Česká hláška k chybě operace.
pub fn error_message(err: &AppError) -> String {
    match err {
        AppError::NotFound(_) => "Záznam už neexistuje, mohl být mezitím smazán.".to_owned(),
        AppError::Validation(_) => {
            "Údaje nejsou v pořádku, opravte prosím označená pole.".to_owned()
        }
        AppError::Conflict(conflict) => conflict_message(*conflict),
        AppError::AresNotFound(_) => "Subjekt s tímto IČO v ARES není.".to_owned(),
        AppError::AresUnavailable(_) => {
            "ARES teď neodpovídá. Zkuste to prosím později, nebo údaje vyplňte ručně.".to_owned()
        }
        AppError::Internal(_) => {
            "Došlo k neočekávané chybě. Podrobnosti jsou v logu ve složce logs.".to_owned()
        }
    }
}

fn conflict_message(conflict: Conflict) -> String {
    match conflict {
        Conflict::SupplierMissing => {
            "Nejdřív vyplňte Moje údaje, bez nich nejde fakturu vystavit.".to_owned()
        }
        Conflict::SupplierIncomplete => "Moje údaje nejsou úplné (plátce DPH musí mít DIČ). \
                                         Opravte je a uložte znovu."
            .to_owned(),
        Conflict::SeriesYearLocked => "Řada už má faktury, rok jí nejde změnit.".to_owned(),
        Conflict::SeriesInUse => "Řada už má faktury, nejde ji smazat.".to_owned(),
        Conflict::SeriesFull { year } => {
            format!("V číselné řadě {year} už nejsou volná čísla.")
        }
        Conflict::NotLastInvoice => "Smazat jde jen poslední fakturu v číselné řadě.".to_owned(),
    }
}

/// Česká hláška k chybě pole.
pub fn field_error(kind: FieldErrorKind) -> &'static str {
    match kind {
        FieldErrorKind::Required => "Toto pole je povinné.",
        FieldErrorKind::Ico(IcoError::Format) => "IČO musí mít právě 8 číslic.",
        FieldErrorKind::Ico(IcoError::Checksum) => {
            "IČO nemá platnou kontrolní číslici. Zkontrolujte, zda je opsané správně."
        }
        FieldErrorKind::BankAccount(err) => match err {
            BankAccountError::Format => {
                "Zadejte číslo účtu ve tvaru předčíslí-číslo/kód banky, předčíslí je nepovinné."
            }
            BankAccountError::PrefixFormat => "Předčíslí může mít nejvýše 6 číslic.",
            BankAccountError::PrefixChecksum => {
                "Předčíslí nemá platný kontrolní součet. Zkontrolujte, zda je opsané správně."
            }
            BankAccountError::NumberFormat => "Číslo účtu musí mít 2 až 10 číslic.",
            BankAccountError::NumberChecksum => {
                "Číslo účtu nemá platný kontrolní součet. Zkontrolujte, zda je opsané správně."
            }
            BankAccountError::BankCodeFormat => "Kód banky musí mít 4 číslice.",
        },
        FieldErrorKind::NotNumber => "Zadejte celé číslo.",
        FieldErrorKind::YearOutOfRange => "Rok musí být mezi 2000 a 2099.",
        FieldErrorKind::YearTaken => "Řada pro tento rok už existuje.",
        FieldErrorKind::StartFromOutOfRange => "Zadejte číslo od 1 do 99 999 999.",
        FieldErrorKind::NotDecimal => "Zadejte číslo, desetinná místa oddělte čárkou.",
        FieldErrorKind::TooManyDecimals(2) => "Zadejte nejvýše 2 desetinná místa.",
        FieldErrorKind::TooManyDecimals(4) => "Zadejte nejvýše 4 desetinná místa.",
        FieldErrorKind::TooManyDecimals(_) => "Číslo má příliš mnoho desetinných míst.",
        FieldErrorKind::NumberTooLarge => "Číslo je příliš velké.",
        FieldErrorKind::Zero => "Počet nesmí být nula.",
        FieldErrorKind::VatRateOutOfRange => "Sazba DPH musí být od 0 do 100 %.",
        FieldErrorKind::DueBeforeIssue => "Splatnost nesmí být dřív než datum vystavení.",
        FieldErrorKind::NoItems => "Faktura musí mít alespoň jednu položku.",
        FieldErrorKind::NotFound => "Vybraný záznam mezitím zmizel. Vyberte prosím jiný.",
        FieldErrorKind::DicFormat => "DIČ musí mít tvar CZ a 8 až 10 číslic, např. CZ12345678.",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::anyhow;
    use shared::ValidationErrors;

    /// Žádná hláška pro uživatele nesmí prozradit anglický detail z logu.
    #[test]
    fn messages_do_not_leak_english_details() {
        let errors = [
            AppError::NotFound("Invoice 42 not found".into()),
            AppError::Validation(ValidationErrors(Vec::new())),
            AppError::Conflict(Conflict::SeriesFull { year: 2026 }),
            AppError::AresNotFound("27082440".into()),
            AppError::AresUnavailable(anyhow!("connection refused")),
            AppError::Internal(anyhow!("database is locked")),
        ];
        for err in &errors {
            let message = error_message(err);
            for english in [
                "not found",
                "Invoice",
                "connection",
                "database",
                "ARES unavailable",
            ] {
                assert!(!message.contains(english), "{message}");
            }
        }
        assert_eq!(
            error_message(&errors[2]),
            "V číselné řadě 2026 už nejsou volná čísla."
        );
    }
}
