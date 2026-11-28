//! Validace vstupů: IČO, údaje dodavatele a odběratele, společné typy chyb polí.
//!
//! Chyby jsou strukturované, aby si je aplikace mohla přeložit do češtiny
//! a zobrazit u konkrétního pole. `Display` dává anglickou hlášku pro logy.

use std::fmt;

use crate::{
    bank::{BankAccount, BankAccountError},
    model::{CustomerData, Supplier},
};

/// Důvod, proč IČO není platné.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IcoError {
    /// IČO nemá právě 8 číslic.
    Format,
    /// Nesedí kontrolní číslice (modulo 11).
    Checksum,
}

impl fmt::Display for IcoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            IcoError::Format => "must have exactly 8 digits",
            IcoError::Checksum => "has an invalid checksum",
        })
    }
}

impl std::error::Error for IcoError {}

/// Ověří IČO: 8 číslic, poslední je kontrolní.
///
/// Prvních 7 číslic se násobí váhami 8 až 2, součet se vydělí 11
/// a kontrolní číslice je `(11 - zbytek) mod 10`.
pub fn validate_ico(ico: &str) -> Result<(), IcoError> {
    let digits: Vec<u32> = ico.chars().filter_map(|c| c.to_digit(10)).collect();
    if ico.len() != 8 || digits.len() != 8 {
        return Err(IcoError::Format);
    }

    let sum: u32 = digits[..7]
        .iter()
        .zip((2..=8).rev())
        .map(|(digit, weight)| digit * weight)
        .sum();
    let check = (11 - sum % 11) % 10;

    if digits[7] == check {
        Ok(())
    } else {
        Err(IcoError::Checksum)
    }
}

/// Pole formulářů (Moje údaje, odběratel, číselná řada, faktura).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Field {
    Name,
    Street,
    City,
    PostalCode,
    Ico,
    Dic,
    BankAccount,
    RegistryNote,
    /// Rok číselné řady.
    Year,
    /// „Začít od“ číselné řady.
    StartFrom,
    /// Číselná řada faktury.
    Series,
    /// Odběratel faktury.
    Customer,
    IssueDate,
    /// Datum zdanitelného plnění (DUZP).
    TaxableDate,
    DueDate,
    /// Položky faktury jako celek (např. faktura bez položek).
    Items,
    /// Pole jedné položky faktury, `index` od 0.
    Item {
        index: usize,
        field: ItemField,
    },
}

/// Pole položky faktury.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ItemField {
    Quantity,
    Unit,
    Description,
    UnitPrice,
    VatRate,
}

impl ItemField {
    fn label(self) -> &'static str {
        match self {
            ItemField::Quantity => "quantity",
            ItemField::Unit => "unit",
            ItemField::Description => "description",
            ItemField::UnitPrice => "unit price",
            ItemField::VatRate => "VAT rate",
        }
    }
}

impl fmt::Display for Field {
    /// Název pole v anglických chybových hláškách, položky číslované od 1.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = match self {
            Field::Name => "Name",
            Field::Street => "Street",
            Field::City => "City",
            Field::PostalCode => "Postal code",
            Field::Ico => "IČO",
            Field::Dic => "DIČ",
            Field::BankAccount => "Bank account",
            Field::RegistryNote => "Registry note",
            Field::Year => "Year",
            Field::StartFrom => "Start from",
            Field::Series => "Number series",
            Field::Customer => "Customer",
            Field::IssueDate => "Issue date",
            Field::TaxableDate => "Taxable supply date",
            Field::DueDate => "Due date",
            Field::Items => "Items",
            Field::Item { index, field } => {
                return write!(f, "Item {} {}", index + 1, field.label());
            }
        };
        f.write_str(label)
    }
}

/// Co je s polem špatně.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldErrorKind {
    /// Povinné pole je prázdné.
    Required,
    Ico(IcoError),
    BankAccount(BankAccountError),
    /// Místo čísla je v poli jiný text.
    NotNumber,
    /// Rok číselné řady není 2000–2099.
    YearOutOfRange,
    /// Pro tento rok už číselná řada existuje.
    YearTaken,
    /// „Začít od“ je mimo povolený rozsah.
    StartFromOutOfRange,
    /// Místo desetinného čísla je v poli jiný text.
    NotDecimal,
    /// Číslo má víc desetinných míst, než je povolený počet (v hodnotě).
    TooManyDecimals(u32),
    /// Číslo je v absolutní hodnotě příliš velké.
    NumberTooLarge,
    /// Počet položky je nula.
    Zero,
    /// Sazba DPH není 0–100 %.
    VatRateOutOfRange,
    /// Splatnost je dřív než datum vystavení.
    DueBeforeIssue,
    /// Faktura nemá žádnou položku.
    NoItems,
    /// Vybraný záznam (číselná řada, odběratel) neexistuje.
    NotFound,
    /// DIČ dodavatele nemá tvar `CZ` + 8 až 10 číslic.
    DicFormat,
}

/// Chyba jednoho pole.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FieldError {
    pub field: Field,
    pub kind: FieldErrorKind,
}

impl fmt::Display for FieldError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = self.field;
        match self.kind {
            FieldErrorKind::Required => write!(f, "{label} is required"),
            FieldErrorKind::Ico(err) => write!(f, "{label} {err}"),
            FieldErrorKind::BankAccount(err) => write!(f, "{label}: {err}"),
            FieldErrorKind::NotNumber => write!(f, "{label} must be a whole number"),
            FieldErrorKind::YearOutOfRange => write!(f, "{label} must be between 2000 and 2099"),
            FieldErrorKind::YearTaken => write!(f, "{label}: number series already exists"),
            FieldErrorKind::StartFromOutOfRange => {
                write!(f, "{label} must be between 1 and 99999999")
            }
            FieldErrorKind::NotDecimal => write!(f, "{label} must be a number"),
            FieldErrorKind::TooManyDecimals(max) => {
                write!(f, "{label} can have at most {max} decimal places")
            }
            FieldErrorKind::NumberTooLarge => write!(f, "{label} is too large"),
            FieldErrorKind::Zero => write!(f, "{label} must not be zero"),
            FieldErrorKind::VatRateOutOfRange => write!(f, "{label} must be between 0 and 100"),
            FieldErrorKind::DueBeforeIssue => write!(f, "{label} must not be before issue date"),
            FieldErrorKind::NoItems => write!(f, "{label}: invoice must have at least one item"),
            FieldErrorKind::NotFound => write!(f, "{label} does not exist"),
            FieldErrorKind::DicFormat => write!(f, "{label} must be CZ followed by 8 to 10 digits"),
        }
    }
}

/// Všechny chyby formuláře najednou, aby šly zobrazit u všech polí.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidationErrors(pub Vec<FieldError>);

impl ValidationErrors {
    /// Chyba daného pole, pokud nějaká je.
    pub fn get(&self, field: Field) -> Option<&FieldError> {
        self.0.iter().find(|err| err.field == field)
    }
}

impl fmt::Display for ValidationErrors {
    /// Hlášky oddělené středníkem, např. `Name is required; IČO has an invalid checksum`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, err) in self.0.iter().enumerate() {
            if i > 0 {
                f.write_str("; ")?;
            }
            write!(f, "{err}")?;
        }
        Ok(())
    }
}

impl std::error::Error for ValidationErrors {}

/// Oříznuté DIČ, prázdné je `None`.
fn normalize_dic(dic: Option<&str>) -> Option<String> {
    dic.map(str::trim)
        .filter(|dic| !dic.is_empty())
        .map(str::to_string)
}

/// DIČ dodavatele bez mezer a velkými písmeny (`cz 8001011234` → `CZ8001011234`),
/// prázdné je `None`.
fn normalize_supplier_dic(dic: Option<&str>) -> Option<String> {
    dic.map(|dic| {
        dic.chars()
            .filter(|c| !c.is_whitespace())
            .collect::<String>()
            .to_uppercase()
    })
    .filter(|dic| !dic.is_empty())
}

/// Tvar českého DIČ: `CZ` + 8 až 10 číslic (8 u firem, 9–10 u fyzických osob).
/// Kontrolní součet se neověřuje.
pub fn is_czech_dic(dic: &str) -> bool {
    dic.strip_prefix("CZ").is_some_and(|digits| {
        (8..=10).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit())
    })
}

/// IČO bez mezer (i uvnitř, např. `270 82 440`).
fn normalize_ico(ico: &str) -> String {
    ico.chars().filter(|c| !c.is_whitespace()).collect()
}

/// Vyplněné IČO bez mezer, prázdné je `None`.
fn normalize_optional_ico(ico: Option<&str>) -> Option<String> {
    ico.map(normalize_ico).filter(|ico| !ico.is_empty())
}

/// Kontrola IČO. Prázdné je chyba jen u povinného IČO.
fn check_ico(errors: &mut Vec<FieldError>, ico: &str, required: bool) {
    let kind = if ico.trim().is_empty() {
        if !required {
            return;
        }
        FieldErrorKind::Required
    } else if let Err(err) = validate_ico(ico) {
        FieldErrorKind::Ico(err)
    } else {
        return;
    };
    errors.push(FieldError {
        field: Field::Ico,
        kind,
    });
}

/// Kontrola polí společných dodavateli i odběrateli: jméno a adresa.
fn validate_party(
    errors: &mut Vec<FieldError>,
    name: &str,
    street: &str,
    city: &str,
    postal_code: &str,
) {
    let mut push = |field, kind| errors.push(FieldError { field, kind });

    let required = [
        (Field::Name, name),
        (Field::Street, street),
        (Field::City, city),
        (Field::PostalCode, postal_code),
    ];
    for (field, value) in required {
        if value.trim().is_empty() {
            push(field, FieldErrorKind::Required);
        }
    }
}

pub(crate) fn into_result(errors: Vec<FieldError>) -> Result<(), ValidationErrors> {
    if errors.is_empty() {
        Ok(())
    } else {
        Err(ValidationErrors(errors))
    }
}

impl Supplier {
    /// Vyčistí vstup z formuláře: ořízne mezery, z IČO a DIČ odstraní mezery
    /// uvnitř, DIČ převede na velká písmena, prázdné DIČ nahradí `None`
    /// a platné číslo účtu převede na kanonický tvar.
    pub fn normalized(&self) -> Supplier {
        let bank_account = match self.bank_account.parse::<BankAccount>() {
            Ok(account) => account.to_string(),
            Err(_) => self.bank_account.trim().to_string(),
        };

        Supplier {
            name: self.name.trim().to_string(),
            street: self.street.trim().to_string(),
            city: self.city.trim().to_string(),
            postal_code: self.postal_code.trim().to_string(),
            ico: normalize_ico(&self.ico),
            dic: normalize_supplier_dic(self.dic.as_deref()),
            vat_payer: self.vat_payer,
            bank_account,
            registry_note: self.registry_note.trim().to_string(),
        }
    }

    /// Ověří údaje. Volá se na výsledek [`Supplier::normalized`].
    pub fn validate(&self) -> Result<(), ValidationErrors> {
        let mut errors = Vec::new();
        validate_party(
            &mut errors,
            &self.name,
            &self.street,
            &self.city,
            &self.postal_code,
        );
        check_ico(&mut errors, &self.ico, true);

        // Plátce DPH musí mít na daňovém dokladu DIČ. Vyplněné DIČ musí mít
        // český tvar i u neplátce (např. identifikovaná osoba).
        match self
            .dic
            .as_deref()
            .map(str::trim)
            .filter(|dic| !dic.is_empty())
        {
            None if self.vat_payer => errors.push(FieldError {
                field: Field::Dic,
                kind: FieldErrorKind::Required,
            }),
            Some(dic) if !is_czech_dic(dic) => errors.push(FieldError {
                field: Field::Dic,
                kind: FieldErrorKind::DicFormat,
            }),
            _ => {}
        }

        if self.bank_account.trim().is_empty() {
            errors.push(FieldError {
                field: Field::BankAccount,
                kind: FieldErrorKind::Required,
            });
        } else if let Err(err) = self.bank_account.parse::<BankAccount>() {
            errors.push(FieldError {
                field: Field::BankAccount,
                kind: FieldErrorKind::BankAccount(err),
            });
        }

        if self.registry_note.trim().is_empty() {
            errors.push(FieldError {
                field: Field::RegistryNote,
                kind: FieldErrorKind::Required,
            });
        }

        into_result(errors)
    }
}

impl CustomerData {
    /// Vyčistí vstup z formuláře stejně jako u dodavatele.
    pub fn normalized(&self) -> CustomerData {
        CustomerData {
            name: self.name.trim().to_string(),
            street: self.street.trim().to_string(),
            city: self.city.trim().to_string(),
            postal_code: self.postal_code.trim().to_string(),
            ico: normalize_optional_ico(self.ico.as_deref()),
            dic: normalize_dic(self.dic.as_deref()),
        }
    }

    /// Ověří údaje: název a adresa jsou povinné. IČO je nepovinné (zahraniční
    /// odběratel, soukromá osoba), vyplněné musí projít kontrolou.
    /// Volá se na výsledek [`CustomerData::normalized`].
    pub fn validate(&self) -> Result<(), ValidationErrors> {
        let mut errors = Vec::new();
        validate_party(
            &mut errors,
            &self.name,
            &self.street,
            &self.city,
            &self.postal_code,
        );
        check_ico(&mut errors, self.ico.as_deref().unwrap_or(""), false);
        into_result(errors)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::DEFAULT_REGISTRY_NOTE;

    #[test]
    fn accepts_valid_ico() {
        assert_eq!(validate_ico("27082440"), Ok(()));
        // Zbytek 4 → kontrolní číslice 7, úvodní nuly.
        assert_eq!(validate_ico("00006947"), Ok(()));
        // Zbytek 0 → kontrolní číslice 1.
        assert_eq!(validate_ico("00000001"), Ok(()));
        // Zbytek 10 → kontrolní číslice 1.
        assert_eq!(validate_ico("00000051"), Ok(()));
        // Zbytek 1 → kontrolní číslice 0.
        assert_eq!(validate_ico("00000400"), Ok(()));
    }

    #[test]
    fn rejects_ico_with_wrong_format() {
        assert_eq!(validate_ico(""), Err(IcoError::Format));
        assert_eq!(validate_ico("2708244"), Err(IcoError::Format));
        assert_eq!(validate_ico("270824400"), Err(IcoError::Format));
        assert_eq!(validate_ico("2708244a"), Err(IcoError::Format));
        assert_eq!(validate_ico("2708 2440"), Err(IcoError::Format));
        // Číslice mimo ASCII nejsou číslice IČO.
        assert_eq!(validate_ico("２7082440"), Err(IcoError::Format));
    }

    #[test]
    fn rejects_ico_with_wrong_checksum() {
        assert_eq!(validate_ico("27082441"), Err(IcoError::Checksum));
        assert_eq!(validate_ico("12345678"), Err(IcoError::Checksum));
    }

    fn valid_supplier() -> Supplier {
        Supplier {
            name: "Jan Novák".into(),
            street: "Dlouhá 1".into(),
            city: "Praha".into(),
            postal_code: "110 00".into(),
            ico: "27082440".into(),
            dic: None,
            vat_payer: false,
            bank_account: "19-2000145399/0800".into(),
            registry_note: DEFAULT_REGISTRY_NOTE.into(),
        }
    }

    #[test]
    fn valid_supplier_passes() {
        assert_eq!(valid_supplier().validate(), Ok(()));
    }

    #[test]
    fn checks_supplier_dic() {
        let with_dic = |vat_payer: bool, dic: Option<&str>| {
            Supplier {
                vat_payer,
                dic: dic.map(Into::into),
                ..valid_supplier()
            }
            .normalized()
            .validate()
            .err()
            .and_then(|errors| errors.get(Field::Dic).map(|err| err.kind))
        };

        // Neplátce DIČ mít nemusí, plátce ano.
        assert_eq!(with_dic(false, None), None);
        assert_eq!(with_dic(false, Some("  ")), None);
        assert_eq!(with_dic(true, None), Some(FieldErrorKind::Required));
        assert_eq!(with_dic(true, Some(" ")), Some(FieldErrorKind::Required));

        // CZ + 8 až 10 číslic, mezery a malá písmena se vyčistí.
        for dic in [
            "CZ27082440",
            "CZ800101123",
            "CZ8001011234",
            "cz 8001 011 234",
        ] {
            assert_eq!(with_dic(true, Some(dic)), None, "{dic}");
        }
        for dic in [
            "8001011234",
            "CZ1234567",
            "CZ12345678901",
            "CZ12345678a",
            "SK2020123456",
            "nesmysl",
        ] {
            assert_eq!(
                with_dic(true, Some(dic)),
                Some(FieldErrorKind::DicFormat),
                "{dic}"
            );
            // Tvar se kontroluje i u neplátce, když DIČ vyplní.
            assert_eq!(
                with_dic(false, Some(dic)),
                Some(FieldErrorKind::DicFormat),
                "{dic}"
            );
        }

        let normalized = Supplier {
            dic: Some(" cz 8001 011 234 ".into()),
            ..valid_supplier()
        }
        .normalized();
        assert_eq!(normalized.dic.as_deref(), Some("CZ8001011234"));
    }

    #[test]
    fn normalizes_input() {
        let input = Supplier {
            name: "  Jan Novák ".into(),
            ico: " 270 82 440 ".into(),
            dic: Some("   ".into()),
            bank_account: " 000019-2000145399 / 0800".into(),
            registry_note: format!(" {DEFAULT_REGISTRY_NOTE}\n"),
            ..valid_supplier()
        };
        let normalized = input.normalized();
        assert_eq!(normalized, valid_supplier());
        assert_eq!(normalized.validate(), Ok(()));

        let with_dic = Supplier {
            dic: Some(" CZ8001011234 ".into()),
            ..valid_supplier()
        };
        assert_eq!(with_dic.normalized().dic.as_deref(), Some("CZ8001011234"));
    }

    #[test]
    fn invalid_bank_account_is_kept_for_the_error_message() {
        let input = Supplier {
            bank_account: " 123/0100 ".into(),
            ..valid_supplier()
        };
        assert_eq!(input.normalized().bank_account, "123/0100");
    }

    #[test]
    fn reports_all_errors() {
        let input = Supplier {
            name: " ".into(),
            street: String::new(),
            city: String::new(),
            postal_code: String::new(),
            ico: "12345678".into(),
            dic: None,
            vat_payer: true,
            bank_account: "123456789/0100".into(),
            registry_note: String::new(),
        };
        let errors = input.validate().unwrap_err();

        let fields: Vec<_> = errors.0.iter().map(|err| err.field).collect();
        assert_eq!(
            fields,
            [
                Field::Name,
                Field::Street,
                Field::City,
                Field::PostalCode,
                Field::Ico,
                Field::Dic,
                Field::BankAccount,
                Field::RegistryNote,
            ]
        );
        assert_eq!(
            errors.get(Field::Ico).map(|err| err.kind),
            Some(FieldErrorKind::Ico(IcoError::Checksum))
        );
        assert_eq!(
            errors.get(Field::BankAccount).map(|err| err.kind),
            Some(FieldErrorKind::BankAccount(
                BankAccountError::NumberChecksum
            ))
        );
        // Plátce DPH bez DIČ.
        assert_eq!(
            errors.get(Field::Dic).map(|err| err.kind),
            Some(FieldErrorKind::Required)
        );
    }

    #[test]
    fn empty_ico_and_account_are_reported_as_required() {
        let input = Supplier {
            ico: String::new(),
            bank_account: String::new(),
            ..valid_supplier()
        };
        let errors = input.validate().unwrap_err();
        assert_eq!(
            errors.0,
            [
                FieldError {
                    field: Field::Ico,
                    kind: FieldErrorKind::Required
                },
                FieldError {
                    field: Field::BankAccount,
                    kind: FieldErrorKind::Required
                },
            ]
        );
    }

    fn valid_customer() -> CustomerData {
        CustomerData {
            name: "Alza.cz a.s.".into(),
            street: "Jankovcova 1522/53".into(),
            city: "Praha 7".into(),
            postal_code: "170 00".into(),
            ico: Some("27082440".into()),
            dic: Some("CZ27082440".into()),
        }
    }

    #[test]
    fn valid_customer_passes() {
        assert_eq!(valid_customer().validate(), Ok(()));
        let without_dic = CustomerData {
            dic: None,
            ..valid_customer()
        };
        assert_eq!(without_dic.validate(), Ok(()));
    }

    #[test]
    fn normalizes_customer() {
        let input = CustomerData {
            name: " Alza.cz a.s.\t".into(),
            street: " Jankovcova 1522/53 ".into(),
            city: "Praha 7 ".into(),
            postal_code: " 170 00".into(),
            ico: Some("270 824 40".into()),
            dic: Some(" CZ27082440 ".into()),
        };
        assert_eq!(input.normalized(), valid_customer());
        let empty_dic = CustomerData {
            dic: Some("  ".into()),
            ..valid_customer()
        };
        assert_eq!(empty_dic.normalized().dic, None);
        let empty_ico = CustomerData {
            ico: Some(" ".into()),
            ..valid_customer()
        };
        assert_eq!(empty_ico.normalized().ico, None);
    }

    #[test]
    fn customer_ico_is_optional_but_checked_when_filled() {
        let without_ico = CustomerData {
            ico: None,
            dic: Some("DE123456789".into()),
            ..valid_customer()
        };
        assert_eq!(without_ico.validate(), Ok(()));
        let wrong = CustomerData {
            ico: Some("27082441".into()),
            ..valid_customer()
        };
        assert_eq!(
            wrong.validate().unwrap_err().0,
            [FieldError {
                field: Field::Ico,
                kind: FieldErrorKind::Ico(IcoError::Checksum)
            }]
        );
    }

    #[test]
    fn reports_customer_errors() {
        let input = CustomerData {
            name: String::new(),
            street: " ".into(),
            city: "Praha".into(),
            postal_code: String::new(),
            ico: Some("2708244".into()),
            dic: None,
        };
        assert_eq!(
            input.validate().unwrap_err().0,
            [
                FieldError {
                    field: Field::Name,
                    kind: FieldErrorKind::Required
                },
                FieldError {
                    field: Field::Street,
                    kind: FieldErrorKind::Required
                },
                FieldError {
                    field: Field::PostalCode,
                    kind: FieldErrorKind::Required
                },
                FieldError {
                    field: Field::Ico,
                    kind: FieldErrorKind::Ico(IcoError::Format)
                },
            ]
        );
    }

    #[test]
    fn error_messages_are_readable() {
        let errors = ValidationErrors(vec![
            FieldError {
                field: Field::Name,
                kind: FieldErrorKind::Required,
            },
            FieldError {
                field: Field::Ico,
                kind: FieldErrorKind::Ico(IcoError::Checksum),
            },
            FieldError {
                field: Field::BankAccount,
                kind: FieldErrorKind::BankAccount(BankAccountError::BankCodeFormat),
            },
        ]);
        assert_eq!(
            errors.to_string(),
            "Name is required; IČO has an invalid checksum; \
             Bank account: bank code must have exactly 4 digits"
        );
    }
}
