//! Odběratelé: seznam a formulář pro přidání a úpravu, s načtením údajů z ARES.

use backend::{AppError, ares, customers};
use eframe::egui::{self, Ui};
use shared::{
    Customer, CustomerData, Field, FieldError, FieldErrorKind, ValidationErrors, validate_ico,
};

use crate::{
    app::Route,
    form_state::{FormState, field_message, validation_errors},
    messages::error_message,
    services::{Pending, Services},
    theme,
    widgets::{self, Deletion, NARROW_WIDTH, TextField},
};

/// Adresa na jednom řádku, např. „Jankovcova 1522/53, 170 00 Praha 7“.
pub fn address_line(data: &CustomerData) -> String {
    let city = [data.postal_code.as_str(), data.city.as_str()]
        .iter()
        .filter(|part| !part.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join(" ");
    [data.street.clone(), city]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(", ")
}

enum ListState {
    Loading(Pending<Vec<Customer>>),
    Loaded(Vec<Customer>),
    Failed(String),
}

/// Adresář odběratelů.
pub struct CustomersPage {
    list: ListState,
    deletion: Deletion<Customer>,
    delete_error: Option<String>,
}

impl CustomersPage {
    pub fn new(services: &Services, ctx: &egui::Context) -> Self {
        let db = services.db.clone();
        Self {
            list: ListState::Loading(
                services.spawn(ctx, async move { Ok(customers::list(&db).await?) }),
            ),
            deletion: Deletion::default(),
            delete_error: None,
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, services: &Services) -> Option<Route> {
        self.poll();
        let mut navigate = None;

        if widgets::page_header(ui, "Odběratelé", "Přidat odběratele").clicked() {
            navigate = Some(Route::NewCustomer);
        }
        ui.add_space(12.0);
        if let Some(message) = &self.delete_error {
            widgets::error_notice(ui, message.as_str());
        }

        match &self.list {
            ListState::Loading(_) => widgets::muted(ui, "Načítám odběratele…"),
            ListState::Failed(message) => {
                widgets::error_notice(ui, format!("Odběratele se nepodařilo načíst. {message}"));
            }
            ListState::Loaded(list) if list.is_empty() => widgets::muted(
                ui,
                "Zatím tu nejsou žádní odběratelé. Přidejte prvního, údaje můžete načíst z ARES podle IČO.",
            ),
            ListState::Loaded(list) => {
                let (open, delete) = customer_table(ui, list, self.deletion.running_id());
                if let Some(id) = open {
                    navigate = Some(Route::EditCustomer(id));
                }
                if let Some(customer) = delete {
                    self.deletion.ask(customer);
                }
            }
        }

        let ctx = ui.ctx();
        let confirmed = self.deletion.dialog_ui(
            ctx,
            |customer| {
                format!(
                    "Opravdu smazat odběratele „{}“? Vystavené faktury zůstanou beze změny.",
                    customer.data.name
                )
            },
            |customer| {
                let (id, db) = (customer.id, services.db.clone());
                (
                    id,
                    services.spawn(ctx, async move { customers::delete(&db, id).await }),
                )
            },
        );
        if confirmed {
            self.delete_error = None;
        }

        navigate
    }

    fn poll(&mut self) {
        if let ListState::Loading(pending) = &mut self.list
            && let Some(result) = pending.poll()
        {
            self.list = match result {
                Ok(list) => ListState::Loaded(list),
                Err(err) => ListState::Failed(error_message(&err)),
            };
        }

        if let Some((id, result)) = self.deletion.poll() {
            match result {
                Ok(()) => {
                    if let ListState::Loaded(list) = &mut self.list {
                        list.retain(|customer| customer.id != id);
                    }
                }
                Err(err) => {
                    self.delete_error =
                        Some(format!("Smazání se nepovedlo. {}", error_message(&err)));
                }
            }
        }
    }
}

/// Tabulka odběratelů. Vrací id odběratele k otevření a odběratele ke smazání.
fn customer_table(
    ui: &mut Ui,
    list: &[Customer],
    deleting: Option<i64>,
) -> (Option<i64>, Option<Customer>) {
    let mut open = None;
    let mut delete = None;
    widgets::table(ui, "customers", 5, 16.0, |ui| {
        for header in ["Název", "IČO", "DIČ", "Adresa", ""] {
            widgets::table_header(ui, header);
        }
        ui.end_row();

        for customer in list {
            if widgets::link_button(ui, &customer.data.name).clicked() {
                open = Some(customer.id);
            }
            ui.label(customer.data.ico.as_deref().unwrap_or(""));
            ui.label(customer.data.dic.as_deref().unwrap_or(""));
            ui.label(address_line(&customer.data));
            widgets::row_actions(ui, |ui| {
                if widgets::link_button(ui, "Upravit").clicked() {
                    open = Some(customer.id);
                }
                let reason = (deleting == Some(customer.id)).then_some("Mažu…");
                if widgets::danger_link(ui, "Smazat", reason).clicked() {
                    delete = Some(customer.clone());
                }
            });
            ui.end_row();
        }
    });
    (open, delete)
}

/// Hodnoty formuláře odběratele tak, jak je uživatel napsal.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct CustomerForm {
    name: String,
    street: String,
    city: String,
    postal_code: String,
    ico: String,
    dic: String,
}

impl CustomerForm {
    /// Formulář s uloženými údaji nebo s údaji z ARES.
    fn from_data(data: CustomerData) -> Self {
        Self {
            name: data.name,
            street: data.street,
            city: data.city,
            postal_code: data.postal_code,
            ico: data.ico.unwrap_or_default(),
            dic: data.dic.unwrap_or_default(),
        }
    }

    fn to_data(&self) -> CustomerData {
        CustomerData {
            name: self.name.clone(),
            street: self.street.clone(),
            city: self.city.clone(),
            postal_code: self.postal_code.clone(),
            ico: Some(self.ico.clone()),
            dic: Some(self.dic.clone()),
        }
        .normalized()
    }
}

enum LoadState {
    Loading(Pending<Customer>),
    Ready,
    NotFound,
    Failed(String),
}

enum AresState {
    Idle,
    Loading(Pending<CustomerData>),
    Loaded,
    /// Chyba, která nepatří k poli (nenalezeno, ARES nedostupný).
    Failed(String),
}

enum SaveState {
    Idle,
    Saving(Pending<Customer>),
    /// Uloženo, stránka odchází na seznam.
    Saved,
    Failed(String),
}

/// Přidání (`id` je `None`) nebo úprava odběratele.
pub struct CustomerEditPage {
    id: Option<i64>,
    form: CustomerForm,
    /// Chyby z uložení i z dotazu do ARES.
    state: FormState<CustomerForm>,
    load: LoadState,
    ares: AresState,
    save: SaveState,
}

impl CustomerEditPage {
    pub fn new(services: &Services, ctx: &egui::Context, id: Option<i64>) -> Self {
        let load = match id {
            None => LoadState::Ready,
            Some(id) => {
                let db = services.db.clone();
                LoadState::Loading(
                    services.spawn(ctx, async move { customers::get(&db, id).await }),
                )
            }
        };
        Self {
            id,
            form: CustomerForm::default(),
            state: FormState::new(CustomerForm::default()),
            load,
            ares: AresState::Idle,
            save: SaveState::Idle,
        }
    }

    /// Formulář se liší od načtených údajů a ještě není uložený.
    pub fn has_unsaved_changes(&self) -> bool {
        matches!(self.load, LoadState::Ready)
            && !matches!(self.save, SaveState::Saved)
            && self.state.is_changed(&self.form)
    }

    /// Probíhá ukládání? Do jeho konce aplikace nedovolí odejít.
    pub fn is_saving(&self) -> bool {
        matches!(self.save, SaveState::Saving(_))
    }

    pub fn ui(&mut self, ui: &mut Ui, services: &Services) -> Option<Route> {
        let mut navigate = self.poll();

        ui.heading(if self.id.is_none() {
            "Nový odběratel"
        } else {
            "Úprava odběratele"
        });
        ui.add_space(8.0);
        match &self.load {
            LoadState::Loading(_) => widgets::muted(ui, "Načítám odběratele…"),
            LoadState::NotFound => {
                widgets::error_notice(ui, "Odběratel neexistuje, možná byl mezitím smazán.");
                if widgets::link_button(ui, "Zpět na seznam odběratelů").clicked() {
                    navigate = Some(Route::Customers);
                }
            }
            LoadState::Failed(message) => {
                widgets::error_notice(ui, format!("Odběratele se nepodařilo načíst. {message}"));
            }
            LoadState::Ready => {
                if let Some(route) = self.form_ui(ui, services) {
                    navigate = Some(route);
                }
            }
        }
        navigate
    }

    /// Vyzvedne výsledky úloh. Po uložení vrací návrat na seznam.
    fn poll(&mut self) -> Option<Route> {
        if let LoadState::Loading(pending) = &mut self.load
            && let Some(result) = pending.poll()
        {
            self.load = match result {
                Ok(customer) => {
                    self.form = CustomerForm::from_data(customer.data);
                    self.state.set_saved(&self.form);
                    LoadState::Ready
                }
                Err(AppError::NotFound(_)) => LoadState::NotFound,
                Err(err) => LoadState::Failed(error_message(&err)),
            };
        }

        if let AresState::Loading(pending) = &mut self.ares
            && let Some(result) = pending.poll()
        {
            self.ares = match result {
                Ok(data) => {
                    self.form = CustomerForm::from_data(data);
                    AresState::Loaded
                }
                Err(err) => {
                    self.state.failed(&self.form, validation_errors(&err));
                    match err {
                        AppError::Validation(_) => AresState::Idle,
                        AppError::AresNotFound(_) => AresState::Failed(
                            "Subjekt s tímto IČO v ARES není. Zkontrolujte IČO, nebo údaje \
                             vyplňte ručně."
                                .to_owned(),
                        ),
                        err => AresState::Failed(error_message(&err)),
                    }
                }
            };
        }

        if let SaveState::Saving(pending) = &mut self.save
            && let Some(result) = pending.poll()
        {
            if let Err(err) = &result {
                self.state.failed(&self.form, validation_errors(err));
            }
            match result {
                Ok(_) => {
                    self.save = SaveState::Saved;
                    return Some(Route::Customers);
                }
                Err(AppError::NotFound(_)) => {
                    self.save = SaveState::Failed(
                        "Uložení selhalo. Odběratel mezitím zmizel, možná byl smazán.".to_owned(),
                    );
                }
                Err(err) => {
                    self.save =
                        SaveState::Failed(format!("Uložení selhalo. {}", error_message(&err)));
                }
            }
        }
        None
    }

    fn form_ui(&mut self, ui: &mut Ui, services: &Services) -> Option<Route> {
        // Po úpravě zmizí hlášky z nepovedeného uložení nebo dotazu do ARES,
        // už se týkají jiného obsahu.
        if self.state.forget_stale(&self.form) {
            if matches!(self.save, SaveState::Failed(_)) {
                self.save = SaveState::Idle;
            }
            if matches!(self.ares, AresState::Failed(_)) {
                self.ares = AresState::Idle;
            }
        }
        let mut navigate = None;
        let errors = self.state.errors(|| self.form.to_data().validate().err());
        let error = |field: Field| field_message(errors.as_ref(), field);

        let mut load_from_ares = false;
        // Během dotazu do ARES a ukládání jsou pole zamčená: výsledek ARES
        // formulář přepíše a uložení by neodpovídalo tomu, co je vidět.
        let ares_loading = matches!(self.ares, AresState::Loading(_));
        let saving = matches!(self.save, SaveState::Saving(_));
        let locked = ares_loading || saving;
        widgets::section(ui, "Odběratel", |ui| {
            let form = &mut self.form;
            ui.horizontal_top(|ui| {
                TextField::new("IČO").optional().enabled(!locked).show(
                    ui,
                    &mut form.ico,
                    error(Field::Ico),
                );
                ui.vertical(|ui| {
                    // Tlačítko v úrovni pole, ne popisku.
                    ui.add_space(ui.text_style_height(&egui::TextStyle::Body) + 6.0);
                    let text = if ares_loading {
                        "Načítám…"
                    } else {
                        "Načíst z ARES"
                    };
                    if ui.add_enabled(!locked, egui::Button::new(text)).clicked() {
                        load_from_ares = true;
                    }
                });
            });
            match &self.ares {
                AresState::Loaded => widgets::status_ok(
                    ui,
                    "Údaje jsou načtené z ARES. Před uložením je můžete upravit.",
                ),
                AresState::Failed(message) => widgets::status_error(ui, message.as_str()),
                AresState::Idle | AresState::Loading(_) => {}
            }
            TextField::new("Název nebo jméno").enabled(!locked).show(
                ui,
                &mut form.name,
                error(Field::Name),
            );
            TextField::new("Ulice a číslo").enabled(!locked).show(
                ui,
                &mut form.street,
                error(Field::Street),
            );
            ui.horizontal_top(|ui| {
                TextField::new("Město").enabled(!locked).show(
                    ui,
                    &mut form.city,
                    error(Field::City),
                );
                TextField::new("PSČ")
                    .width(NARROW_WIDTH)
                    .enabled(!locked)
                    .show(ui, &mut form.postal_code, error(Field::PostalCode));
            });
            TextField::new("DIČ").optional().enabled(!locked).show(
                ui,
                &mut form.dic,
                error(Field::Dic),
            );
            if ares_loading {
                widgets::muted(ui, "Načítám údaje z ARES, pole jsou do té doby zamčená.");
            }
        });
        if load_from_ares {
            self.load_from_ares(ui.ctx(), services);
        }
        ui.add_space(12.0);

        ui.horizontal(|ui| {
            let text = if saving { "Ukládám…" } else { "Uložit" };
            if widgets::primary_button(ui, text, !locked).clicked() {
                self.submit(ui.ctx(), services);
            }
            if widgets::link(ui, "Zpět na seznam", theme::ACCENT, !saving).clicked() {
                navigate = Some(Route::Customers);
            }
            if let SaveState::Failed(message) = &self.save {
                widgets::status_error(ui, message.as_str());
            }
        });
        navigate
    }

    fn load_from_ares(&mut self, ctx: &egui::Context, services: &Services) {
        let ico = self.form.to_data().ico.unwrap_or_default();
        // IČO se ověří hned, bez zbytečného dotazu do ARES. Pro ARES je
        // povinné, i když u odběratele jinak ne.
        if let Err(err) = validate_ico(&ico) {
            let kind = if ico.is_empty() {
                FieldErrorKind::Required
            } else {
                FieldErrorKind::Ico(err)
            };
            let errors = ValidationErrors(vec![FieldError {
                field: Field::Ico,
                kind,
            }]);
            self.state.failed(&self.form, Some(errors));
            self.ares = AresState::Idle;
            return;
        }

        let client = services.ares.clone();
        self.ares = AresState::Loading(
            services.spawn(ctx, async move { ares::lookup(&client, &ico).await }),
        );
    }

    fn submit(&mut self, ctx: &egui::Context, services: &Services) {
        self.state.submit();

        let data = self.form.to_data();
        if data.validate().is_err() {
            self.state.failed(&self.form, None);
            self.save = SaveState::Failed(
                "Formulář obsahuje chyby, opravte prosím označená pole.".to_owned(),
            );
            return;
        }

        let db = services.db.clone();
        let id = self.id;
        self.save = SaveState::Saving(services.spawn(ctx, async move {
            match id {
                Some(id) => customers::update(&db, id, data).await,
                None => customers::create(&db, data).await,
            }
        }));
    }
}
