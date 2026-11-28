//! Společný stav formulářů (faktura, odběratel, Moje údaje, číselná řada):
//! neuložené změny, chyby polí a hlášky, které po úpravě přestanou platit.
//!
//! Stránka drží hodnoty formuláře `F` sama a sem jen hlásí, co se stalo
//! (načteno, uloženo, uložení selhalo).

use backend::AppError;
use shared::{Field, ValidationErrors};

use crate::messages;

pub struct FormState<F> {
    /// Obsah po načtení nebo posledním uložení. Odchylka od něj jsou
    /// neuložené změny.
    saved: F,
    /// Obsah, ke kterému patří poslední chyba (uložení, ARES). Když se
    /// formulář od něj změní, hlášky zmizí, už nemusí platit.
    failed: Option<F>,
    /// Uživatel se aspoň jednou pokusil uložit. Od té doby se chyby polí
    /// ukazují a přepočítávají při psaní.
    submitted: bool,
    /// Chyby polí vrácené při uložení (nebo z ARES).
    save_errors: Option<ValidationErrors>,
}

impl<F: Clone + PartialEq> FormState<F> {
    pub fn new(saved: F) -> Self {
        Self {
            saved,
            failed: None,
            submitted: false,
            save_errors: None,
        }
    }

    /// Formulář je načtený nebo uložený v tomto stavu.
    pub fn set_saved(&mut self, form: &F) {
        self.saved = form.clone();
    }

    /// Liší se formulář od načteného nebo uloženého stavu?
    pub fn is_changed(&self, form: &F) -> bool {
        *form != self.saved
    }

    /// Pokus o uložení: od teď se ukazují chyby polí.
    pub fn submit(&mut self) {
        self.submitted = true;
        self.save_errors = None;
    }

    /// Uložení (nebo dotaz do ARES) selhalo pro tento obsah formuláře,
    /// případně s chybami polí.
    pub fn failed(&mut self, form: &F, errors: Option<ValidationErrors>) {
        self.failed = Some(form.clone());
        self.save_errors = errors;
    }

    /// Volá se před vykreslením. Když se formulář od poslední chyby změnil,
    /// zapomene chyby z uložení a vrátí `true`: stránka pak schová i svou
    /// hlášku o chybě.
    pub fn forget_stale(&mut self, form: &F) -> bool {
        let stale = self.failed.as_ref().is_some_and(|failed| failed != form);
        if stale {
            self.failed = None;
            self.save_errors = None;
        }
        stale
    }

    /// Chyby polí k zobrazení. Po prvním pokusu o uložení výsledek kontroly
    /// formuláře (`check`), jinak chyby vrácené při uložení.
    pub fn errors(
        &self,
        check: impl FnOnce() -> Option<ValidationErrors>,
    ) -> Option<ValidationErrors> {
        self.submitted
            .then(check)
            .flatten()
            .or_else(|| self.save_errors.clone())
    }
}

/// Chyby polí z nepovedené operace, pokud jde o chybu vstupu.
pub fn validation_errors(err: &AppError) -> Option<ValidationErrors> {
    match err {
        AppError::Validation(errors) => Some(errors.clone()),
        _ => None,
    }
}

/// Česká hláška k chybě pole, pokud nějakou má.
pub fn field_message(errors: Option<&ValidationErrors>, field: Field) -> Option<&'static str> {
    errors
        .and_then(|errors| errors.get(field))
        .map(|err| messages::field_error(err.kind))
}

#[cfg(test)]
mod tests {
    use super::*;
    use shared::{FieldError, FieldErrorKind};

    fn errors(field: Field) -> ValidationErrors {
        ValidationErrors(vec![FieldError {
            field,
            kind: FieldErrorKind::Required,
        }])
    }

    #[test]
    fn tracks_changes_and_stale_errors() {
        let mut state = FormState::new("a".to_owned());
        assert!(!state.is_changed(&"a".to_owned()));
        assert!(state.is_changed(&"b".to_owned()));

        // Před prvním pokusem o uložení jen chyby z uložení.
        assert_eq!(state.errors(|| Some(errors(Field::Name))), None);
        state.failed(&"b".to_owned(), Some(errors(Field::City)));
        assert_eq!(state.errors(|| None), Some(errors(Field::City)));

        // Stejný obsah: chyby zůstávají. Změněný: zmizí.
        assert!(!state.forget_stale(&"b".to_owned()));
        assert!(state.forget_stale(&"c".to_owned()));
        assert_eq!(state.errors(|| None), None);
        assert!(!state.forget_stale(&"d".to_owned()));

        // Po pokusu o uložení se chyby kontroly přepočítávají.
        state.submit();
        assert_eq!(
            state.errors(|| Some(errors(Field::Name))),
            Some(errors(Field::Name))
        );

        state.set_saved(&"c".to_owned());
        assert!(!state.is_changed(&"c".to_owned()));
    }

    #[test]
    fn field_messages_are_czech() {
        let errors = errors(Field::Name);
        assert_eq!(
            field_message(Some(&errors), Field::Name),
            Some("Toto pole je povinné.")
        );
        assert_eq!(field_message(Some(&errors), Field::City), None);
        assert_eq!(field_message(None, Field::Name), None);
    }
}
