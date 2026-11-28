//! Stránka „Moje údaje“: fakturační údaje uživatele (dodavatele).

use backend::supplier;
use eframe::egui::{self, Ui};
use shared::{BankAccount, Field, Supplier, bank::format_iban};

use crate::{
    form_state::{FormState, field_message, validation_errors},
    messages::error_message,
    services::{Pending, Services},
    widgets::{self, NARROW_WIDTH, TextField},
};

/// Hodnoty formuláře tak, jak je uživatel napsal.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct SupplierForm {
    name: String,
    street: String,
    city: String,
    postal_code: String,
    ico: String,
    dic: String,
    vat_payer: bool,
    bank_account: String,
    registry_note: String,
}

impl SupplierForm {
    fn from_supplier(supplier: Supplier) -> Self {
        Self {
            name: supplier.name,
            street: supplier.street,
            city: supplier.city,
            postal_code: supplier.postal_code,
            ico: supplier.ico,
            dic: supplier.dic.unwrap_or_default(),
            vat_payer: supplier.vat_payer,
            bank_account: supplier.bank_account,
            registry_note: supplier.registry_note,
        }
    }

    /// Údaje z formuláře, vyčištěné stejně jako při uložení.
    fn to_supplier(&self) -> Supplier {
        Supplier {
            name: self.name.clone(),
            street: self.street.clone(),
            city: self.city.clone(),
            postal_code: self.postal_code.clone(),
            ico: self.ico.clone(),
            dic: Some(self.dic.clone()),
            vat_payer: self.vat_payer,
            bank_account: self.bank_account.clone(),
            registry_note: self.registry_note.clone(),
        }
        .normalized()
    }
}

enum LoadState {
    Loading(Pending<Option<Supplier>>),
    /// Údaje jsou načtené (`true`), nebo ještě nejsou vyplněné (`false`).
    Loaded {
        filled: bool,
    },
    Failed(String),
}

enum SaveState {
    Idle,
    Saving(Pending<Supplier>),
    Saved,
    Failed(String),
}

pub struct SupplierPage {
    form: SupplierForm,
    state: FormState<SupplierForm>,
    load: LoadState,
    save: SaveState,
}

impl SupplierPage {
    pub fn new(services: &Services, ctx: &egui::Context) -> Self {
        let db = services.db.clone();
        let pending = services.spawn(ctx, async move { Ok(supplier::load(&db).await?) });
        // Výchozí hodnoty (např. text údaje o zápisu), než se údaje načtou.
        let form = SupplierForm::from_supplier(Supplier::default());
        Self {
            state: FormState::new(form.clone()),
            form,
            load: LoadState::Loading(pending),
            save: SaveState::Idle,
        }
    }

    /// Formulář se liší od načtených nebo uložených údajů.
    pub fn has_unsaved_changes(&self) -> bool {
        matches!(self.load, LoadState::Loaded { .. }) && self.state.is_changed(&self.form)
    }

    /// Probíhá ukládání? Do jeho konce aplikace nedovolí odejít.
    pub fn is_saving(&self) -> bool {
        matches!(self.save, SaveState::Saving(_))
    }

    pub fn ui(&mut self, ui: &mut Ui, services: &Services) {
        self.poll();

        ui.heading("Moje údaje");
        ui.add_space(8.0);
        match &self.load {
            LoadState::Loading(_) => {
                widgets::muted(ui, "Načítám údaje…");
                return;
            }
            LoadState::Failed(message) => {
                widgets::error_notice(ui, format!("Údaje se nepodařilo načíst. {message}"));
                return;
            }
            LoadState::Loaded { filled: false } => widgets::notice(ui, |ui| {
                ui.label(
                    "Údaje ještě nejsou vyplněné. Dokud je neuložíte, nejde vystavit fakturu.",
                );
            }),
            LoadState::Loaded { filled: true } => {}
        }

        self.form_ui(ui, services);
    }

    /// Vyzvedne výsledky načtení a uložení.
    fn poll(&mut self) {
        if let LoadState::Loading(pending) = &mut self.load
            && let Some(result) = pending.poll()
        {
            self.load = match result {
                Ok(Some(supplier)) => {
                    self.form = SupplierForm::from_supplier(supplier);
                    self.state.set_saved(&self.form);
                    LoadState::Loaded { filled: true }
                }
                Ok(None) => LoadState::Loaded { filled: false },
                Err(err) => LoadState::Failed(error_message(&err)),
            };
        }

        if let SaveState::Saving(pending) = &mut self.save
            && let Some(result) = pending.poll()
        {
            self.save = match result {
                Ok(saved) => {
                    self.form = SupplierForm::from_supplier(saved);
                    self.state.set_saved(&self.form);
                    self.load = LoadState::Loaded { filled: true };
                    SaveState::Saved
                }
                Err(err) => {
                    self.state.failed(&self.form, validation_errors(&err));
                    SaveState::Failed(format!("Uložení selhalo. {}", error_message(&err)))
                }
            };
        }
    }

    fn form_ui(&mut self, ui: &mut Ui, services: &Services) {
        // Po úpravě zmizí „Údaje jsou uložené.“ a hlášky z nepovedeného
        // uložení, už se týkají jiného obsahu.
        let stale = match self.save {
            SaveState::Saved => self.state.is_changed(&self.form),
            SaveState::Failed(_) => self.state.forget_stale(&self.form),
            SaveState::Idle | SaveState::Saving(_) => false,
        };
        if stale {
            self.save = SaveState::Idle;
        }
        let errors = self
            .state
            .errors(|| self.form.to_supplier().validate().err());
        let error = |field: Field| field_message(errors.as_ref(), field);
        let form = &mut self.form;

        widgets::section(ui, "Dodavatel", |ui| {
            TextField::new("Jméno a příjmení").show(ui, &mut form.name, error(Field::Name));
            TextField::new("Ulice a číslo").show(ui, &mut form.street, error(Field::Street));
            ui.horizontal_top(|ui| {
                TextField::new("Město").show(ui, &mut form.city, error(Field::City));
                TextField::new("PSČ").width(NARROW_WIDTH).show(
                    ui,
                    &mut form.postal_code,
                    error(Field::PostalCode),
                );
            });
            ui.horizontal_top(|ui| {
                TextField::new("IČO").show(ui, &mut form.ico, error(Field::Ico));
                // Plátce DPH musí mít DIČ, neplátce ho mít nemusí.
                let mut dic = TextField::new("DIČ").hint("CZ12345678");
                if !form.vat_payer {
                    dic = dic.optional();
                }
                dic.show(ui, &mut form.dic, error(Field::Dic));
            });
            ui.add_space(4.0);
            ui.checkbox(&mut form.vat_payer, "Jsem plátce DPH");
        });
        ui.add_space(12.0);

        widgets::section(ui, "Platba", |ui| {
            TextField::new("Číslo účtu")
                .hint("předčíslí-číslo/kód banky")
                .show(ui, &mut form.bank_account, error(Field::BankAccount));
            // IBAN se ukazuje průběžně, jakmile je číslo účtu platné.
            match form.bank_account.parse::<BankAccount>() {
                Ok(account) => {
                    widgets::hint(ui, format!("IBAN: {}", format_iban(&account.to_iban())))
                }
                Err(_) => {
                    widgets::hint(ui, "Například 19-2000145399/0800. Předčíslí je nepovinné.")
                }
            }
        });
        ui.add_space(12.0);

        widgets::section(ui, "Údaj o zápisu", |ui| {
            TextField::new("Údaj o zápisu v rejstříku")
                .width(480.0)
                .show(ui, &mut form.registry_note, error(Field::RegistryNote));
            widgets::hint(ui, "Tiskne se na fakturu pod údaji dodavatele.");
        });
        ui.add_space(12.0);

        ui.horizontal(|ui| {
            let saving = matches!(self.save, SaveState::Saving(_));
            let text = if saving { "Ukládám…" } else { "Uložit" };
            if widgets::primary_button(ui, text, !saving).clicked() {
                self.submit(ui.ctx(), services);
            }
            match &self.save {
                SaveState::Saved => widgets::status_ok(ui, "Údaje jsou uložené."),
                SaveState::Failed(message) => widgets::status_error(ui, message.as_str()),
                SaveState::Idle | SaveState::Saving(_) => {}
            }
        });
    }

    fn submit(&mut self, ctx: &egui::Context, services: &Services) {
        self.state.submit();

        let supplier = self.form.to_supplier();
        if supplier.validate().is_err() {
            self.state.failed(&self.form, None);
            self.save = SaveState::Failed(
                "Formulář obsahuje chyby, opravte prosím označená pole.".to_owned(),
            );
            return;
        }

        let db = services.db.clone();
        self.save = SaveState::Saving(
            services.spawn(ctx, async move { supplier::save(&db, supplier).await }),
        );
    }
}
