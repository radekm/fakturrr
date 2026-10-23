//! Společné části formulářů: textové pole s chybou, české texty chyb polí
//! a dnešní datum.

use leptos::{prelude::*, web_sys::js_sys};
use shared::{BankAccountError, FieldErrorKind, IcoError};
use time::{Date, Month, OffsetDateTime};

/// Textové pole s popiskem a chybou pod ním.
#[component]
pub fn TextField(
    id: &'static str,
    label: &'static str,
    value: RwSignal<String>,
    error: Signal<Option<&'static str>>,
    #[prop(optional)] optional: bool,
    #[prop(optional)] narrow: bool,
    #[prop(optional)] placeholder: &'static str,
    #[prop(optional)] input_mode: &'static str,
    #[prop(optional, into)] disabled: Signal<bool>,
) -> impl IntoView {
    let error_id = format!("{id}-error");
    let described_by = error_id.clone();

    view! {
        <div class="field" class:narrow=narrow>
            <label for=id>
                {label}
                {optional.then(|| view! { <span class="muted">" (nepovinné)"</span> })}
            </label>
            <input
                type="text"
                id=id
                name=id
                placeholder=placeholder
                inputmode=(!input_mode.is_empty()).then_some(input_mode)
                disabled=move || disabled.get()
                aria-invalid=move || error.get().is_some().then_some("true")
                aria-describedby=move || error.get().is_some().then(|| described_by.clone())
                bind:value=value
            />
            {move || {
                error.get().map(|message| view! { <p class="field-error" id=error_id.clone()>{message}</p> })
            }}
        </div>
    }
}

/// Česká hláška k chybě pole.
pub fn error_text(kind: FieldErrorKind) -> &'static str {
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
        FieldErrorKind::InvalidDate => "Zadejte platné datum.",
        FieldErrorKind::DueBeforeIssue => "Splatnost nesmí být dřív než datum vystavení.",
        FieldErrorKind::NoItems => "Faktura musí mít alespoň jednu položku.",
        FieldErrorKind::NotFound => "Vybraný záznam mezitím zmizel. Načtěte prosím stránku znovu.",
    }
}

/// Dnešní datum podle hodin prohlížeče (místní čas, ne UTC).
pub fn today() -> Date {
    let now = js_sys::Date::new_0();
    Month::try_from(now.get_month() as u8 + 1)
        .ok()
        .and_then(|month| {
            Date::from_calendar_date(now.get_full_year() as i32, month, now.get_date() as u8).ok()
        })
        .unwrap_or_else(|| OffsetDateTime::now_utc().date())
}
