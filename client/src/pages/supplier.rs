//! Stránka „Moje údaje“: fakturační údaje uživatele (dodavatele).

use leptos::{ev::SubmitEvent, prelude::*, task::spawn_local};
use shared::{BankAccount, Field, Supplier, ValidationErrors, bank::format_iban};

use crate::{
    api,
    form::{TextField, error_text},
};

/// Hodnoty formuláře. Signály jsou `Copy`, takže se formulář dá volně předávat do closures.
#[derive(Clone, Copy)]
struct SupplierForm {
    name: RwSignal<String>,
    street: RwSignal<String>,
    city: RwSignal<String>,
    postal_code: RwSignal<String>,
    ico: RwSignal<String>,
    dic: RwSignal<String>,
    vat_payer: RwSignal<bool>,
    bank_account: RwSignal<String>,
    registry_note: RwSignal<String>,
}

impl SupplierForm {
    /// Prázdný formulář, údaj o zápisu má výchozí text.
    fn new() -> Self {
        let defaults = Supplier::default();
        Self {
            name: RwSignal::new(defaults.name),
            street: RwSignal::new(defaults.street),
            city: RwSignal::new(defaults.city),
            postal_code: RwSignal::new(defaults.postal_code),
            ico: RwSignal::new(defaults.ico),
            dic: RwSignal::new(defaults.dic.unwrap_or_default()),
            vat_payer: RwSignal::new(defaults.vat_payer),
            bank_account: RwSignal::new(defaults.bank_account),
            registry_note: RwSignal::new(defaults.registry_note),
        }
    }

    fn fill(&self, supplier: Supplier) {
        self.name.set(supplier.name);
        self.street.set(supplier.street);
        self.city.set(supplier.city);
        self.postal_code.set(supplier.postal_code);
        self.ico.set(supplier.ico);
        self.dic.set(supplier.dic.unwrap_or_default());
        self.vat_payer.set(supplier.vat_payer);
        self.bank_account.set(supplier.bank_account);
        self.registry_note.set(supplier.registry_note);
    }

    /// Údaje z formuláře, vyčištěné stejně jako na serveru.
    fn to_supplier(self) -> Supplier {
        Supplier {
            name: self.name.get(),
            street: self.street.get(),
            city: self.city.get(),
            postal_code: self.postal_code.get(),
            ico: self.ico.get(),
            dic: Some(self.dic.get()),
            vat_payer: self.vat_payer.get(),
            bank_account: self.bank_account.get(),
            registry_note: self.registry_note.get(),
        }
        .normalized()
    }
}

/// Stav načtení údajů ze serveru.
#[derive(Clone, PartialEq)]
enum LoadState {
    Loading,
    /// Údaje jsou načtené (`true`), nebo ještě nejsou vyplněné (`false`).
    Loaded {
        filled: bool,
    },
    Failed(String),
}

/// Výsledek posledního uložení.
#[derive(Clone, PartialEq)]
enum SaveState {
    Idle,
    Saving,
    Saved,
    Failed(String),
}

/// Fakturační údaje uživatele.
#[component]
pub fn SupplierSettings() -> impl IntoView {
    let form = SupplierForm::new();
    let load_state = RwSignal::new(LoadState::Loading);
    let save_state = RwSignal::new(SaveState::Idle);
    // Chyby polí se ukazují až po prvním pokusu o uložení, pak se přepočítávají při psaní.
    let submitted = RwSignal::new(false);
    // Chyby polí, které vrátil server. Klient validuje stejným kódem, takže by měly
    // nastat jen výjimečně (např. starší verze klienta proti novějšímu serveru).
    let server_errors = RwSignal::new(None::<ValidationErrors>);

    spawn_local(async move {
        match api::get_supplier().await {
            Ok(Some(supplier)) => {
                form.fill(supplier);
                load_state.set(LoadState::Loaded { filled: true });
            }
            Ok(None) => load_state.set(LoadState::Loaded { filled: false }),
            Err(err) => load_state.set(LoadState::Failed(err.to_string())),
        }
    });

    let errors: Memo<Option<ValidationErrors>> = Memo::new(move |_| {
        submitted
            .get()
            .then(|| form.to_supplier().validate().err())
            .flatten()
            .or_else(|| server_errors.get())
    });
    let error_for = move |field: Field| {
        Signal::derive(move || {
            errors
                .get()
                .and_then(|errors| errors.get(field).map(|err| error_text(err.kind)))
        })
    };

    // IBAN se ukazuje průběžně, jakmile je číslo účtu platné.
    let iban = Memo::new(move |_| {
        form.bank_account
            .get()
            .parse::<BankAccount>()
            .ok()
            .map(|account| format_iban(&account.to_iban()))
    });

    let on_submit = move |ev: SubmitEvent| {
        ev.prevent_default();
        submitted.set(true);
        server_errors.set(None);

        let supplier = form.to_supplier();
        if supplier.validate().is_err() {
            save_state.set(SaveState::Failed(
                "Formulář obsahuje chyby, opravte prosím označená pole.".to_string(),
            ));
            return;
        }

        save_state.set(SaveState::Saving);
        spawn_local(async move {
            match api::put_supplier(&supplier).await {
                Ok(saved) => {
                    form.fill(saved);
                    load_state.set(LoadState::Loaded { filled: true });
                    save_state.set(SaveState::Saved);
                }
                Err(err) => {
                    if let api::ApiError::Validation(errors) = &err {
                        server_errors.set(Some(errors.clone()));
                    }
                    save_state.set(SaveState::Failed(format!("Uložení selhalo. {err}")));
                }
            }
        });
    };

    let form_view = move || {
        view! {
            <form class="form" on:submit=on_submit novalidate>
                <fieldset>
                    <legend>"Dodavatel"</legend>
                    <TextField
                        id="name"
                        label="Jméno a příjmení"
                        value=form.name
                        error=error_for(Field::Name)
                    />
                    <TextField
                        id="street"
                        label="Ulice a číslo"
                        value=form.street
                        error=error_for(Field::Street)
                    />
                    <div class="row">
                        <TextField
                            id="city"
                            label="Město"
                            value=form.city
                            error=error_for(Field::City)
                        />
                        <TextField
                            id="postal_code"
                            label="PSČ"
                            value=form.postal_code
                            error=error_for(Field::PostalCode)
                            narrow=true
                        />
                    </div>
                    <div class="row">
                        <TextField
                            id="ico"
                            label="IČO"
                            value=form.ico
                            error=error_for(Field::Ico)
                            input_mode="numeric"
                        />
                        <TextField
                            id="dic"
                            label="DIČ"
                            value=form.dic
                            error=error_for(Field::Dic)
                            optional=true
                        />
                    </div>
                    <label class="checkbox">
                        <input type="checkbox" bind:checked=form.vat_payer />
                        "Jsem plátce DPH"
                    </label>
                </fieldset>

                <fieldset>
                    <legend>"Platba"</legend>
                    <TextField
                        id="bank_account"
                        label="Číslo účtu"
                        value=form.bank_account
                        error=error_for(Field::BankAccount)
                        placeholder="předčíslí-číslo/kód banky"
                    />
                    <p class="hint">
                        {move || match iban.get() {
                            Some(iban) => format!("IBAN: {iban}"),
                            None => "Například 19-2000145399/0800. Předčíslí je nepovinné."
                                .to_string(),
                        }}
                    </p>
                </fieldset>

                <fieldset>
                    <legend>"Údaj o zápisu"</legend>
                    <TextField
                        id="registry_note"
                        label="Údaj o zápisu v rejstříku"
                        value=form.registry_note
                        error=error_for(Field::RegistryNote)
                    />
                    <p class="hint">"Tiskne se na fakturu pod údaji dodavatele."</p>
                </fieldset>

                <div class="actions">
                    <button type="submit" disabled=move || save_state.get() == SaveState::Saving>
                        {move || {
                            if save_state.get() == SaveState::Saving { "Ukládám…" } else { "Uložit" }
                        }}
                    </button>
                    {move || match save_state.get() {
                        SaveState::Saved => {
                            Some(view! { <span class="status ok">"Údaje jsou uložené."</span> }.into_any())
                        }
                        SaveState::Failed(message) => {
                            Some(view! { <span class="status error">{message}</span> }.into_any())
                        }
                        SaveState::Idle | SaveState::Saving => None,
                    }}
                </div>
            </form>
        }
    };

    view! {
        <h1>"Moje údaje"</h1>
        {move || match load_state.get() {
            LoadState::Loading => view! { <p class="muted">"Načítám údaje…"</p> }.into_any(),
            LoadState::Failed(message) => {
                view! { <p class="notice error">"Údaje se nepodařilo načíst. " {message}</p> }
                    .into_any()
            }
            LoadState::Loaded { filled } => {
                view! {
                    <Show when=move || !filled>
                        <p class="notice">
                            "Údaje ještě nejsou vyplněné. Dokud je neuložíte, nejde vystavit fakturu."
                        </p>
                    </Show>
                }
                    .into_any()
            }
        }}
        <Show when=move || matches!(load_state.get(), LoadState::Loaded { .. })>
            {form_view}
        </Show>
    }
}
