//! Formulář faktury: nová faktura a úprava existující.
//!
//! Převod a validace polí jsou v `shared::invoice`, součty v `shared::calc`.
//! Číslo faktury se přiděluje při uložení, formulář jen ukazuje, jaké bude.

use backend::{AppError, AppResult, customers, invoices, number_series, supplier};
use eframe::egui::{self, RichText, TextEdit, Ui};
use shared::{
    Currency, Customer, Field, Invoice, InvoiceForm, InvoiceInput, InvoiceRules, ItemField,
    ItemForm, NumberSeries, ValidationErrors, calc, format, invoice::DEFAULT_VAT_RATE,
};
use sqlx::SqlitePool;
use time::{Date, Duration};

use crate::{
    app::Route,
    calendar,
    form_state::{FormState, field_message, validation_errors},
    messages::error_message,
    pdf::PdfExport,
    services::{Pending, Services},
    theme,
    widgets::{self, field_error as show_field_error, field_label},
};

/// Volba splatnosti.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Due {
    Days(i64),
    /// Vlastní datum v `due_other`.
    Other,
}

/// Jedna položka ve formuláři. `key` drží identitu řádku při přesouvání
/// (id widgetů, aby se při přesunu nepřehodil rozepsaný text).
struct ItemRow {
    key: u64,
    item: ItemForm,
}

/// Hodnoty formuláře.
struct Form {
    series_id: Option<i64>,
    /// Uživatel řadu vybral ručně, změna data vystavení ji už nepřepíše.
    series_touched: bool,
    customer_id: Option<i64>,
    issue_date: calendar::State,
    taxable_date: calendar::State,
    due: Due,
    due_other: calendar::State,
    items: Vec<ItemRow>,
    next_key: u64,
}

impl Form {
    fn empty() -> Self {
        Self {
            series_id: None,
            series_touched: false,
            customer_id: None,
            issue_date: calendar::State::default(),
            taxable_date: calendar::State::default(),
            due: Due::Days(14),
            due_other: calendar::State::default(),
            items: Vec::new(),
            next_key: 0,
        }
    }

    fn row(&mut self, item: ItemForm) -> ItemRow {
        let key = self.next_key;
        self.next_key += 1;
        ItemRow { key, item }
    }

    /// Nová faktura: dnešní data, splatnost 14 dní, jedna prázdná položka.
    fn new_invoice(today: Date) -> Self {
        let mut form = Self::empty();
        form.issue_date = calendar::State::new(Some(today));
        form.taxable_date = calendar::State::new(Some(today));
        let first = form.row(ItemForm {
            quantity: "1".to_owned(),
            vat_rate: DEFAULT_VAT_RATE.to_owned(),
            ..ItemForm::default()
        });
        form.items = vec![first];
        form
    }

    fn existing(invoice: &Invoice) -> Self {
        let mut form = Self::empty();
        form.series_id = Some(invoice.series_id);
        form.customer_id = invoice.customer_id;
        form.issue_date = calendar::State::new(Some(invoice.issue_date));
        form.taxable_date = calendar::State::new(invoice.taxable_date);
        let days = (invoice.due_date - invoice.issue_date).whole_days();
        form.due = match days {
            14 | 30 => Due::Days(days),
            _ => Due::Other,
        };
        form.due_other = calendar::State::new(Some(invoice.due_date));
        form.items = invoice
            .items
            .iter()
            .map(|item| ItemForm {
                quantity: format::decimal_input(item.quantity),
                unit: item.unit.clone(),
                description: item.description.clone(),
                unit_price: format::decimal_input(item.unit_price),
                vat_rate: item.vat_rate.map(format::decimal_input).unwrap_or_default(),
            })
            .collect::<Vec<_>>()
            .into_iter()
            .map(|item| form.row(item))
            .collect();
        form
    }

    /// Datum splatnosti: vypočtené z data vystavení, nebo vlastní.
    fn due_date(&self) -> Option<Date> {
        match self.due {
            Due::Days(days) => self
                .issue_date
                .value
                .and_then(|issue| issue.checked_add(Duration::days(days))),
            Due::Other => self.due_other.value,
        }
    }

    /// Obsah formuláře pro zjištění neuložených změn. Řada předvyplněná podle
    /// data vystavení se nepočítá, dokud ji uživatel nevybral sám.
    fn snapshot(&self, currency: Currency) -> InvoiceForm {
        let mut form = self.to_form(currency);
        if !self.series_touched {
            form.series_id = None;
        }
        form
    }

    fn to_form(&self, currency: Currency) -> InvoiceForm {
        InvoiceForm {
            series_id: self.series_id,
            customer_id: self.customer_id,
            issue_date: self.issue_date.value,
            taxable_date: self.taxable_date.value,
            due_date: self.due_date(),
            currency,
            items: self.items.iter().map(|row| row.item.clone()).collect(),
        }
    }

    /// Přidá položku. MJ a sazbu převezme z poslední položky.
    fn add_item(&mut self) {
        let last = self.items.last().map(|row| row.item.clone());
        let row = self.row(ItemForm {
            quantity: "1".to_owned(),
            unit: last
                .as_ref()
                .map(|item| item.unit.clone())
                .unwrap_or_default(),
            vat_rate: last
                .map(|item| item.vat_rate)
                .unwrap_or_else(|| DEFAULT_VAT_RATE.to_owned()),
            ..ItemForm::default()
        });
        self.items.push(row);
    }
}

/// Řada, která se předvyplní: pro rok data vystavení, jinak nejnovější.
/// Seznam řad je seřazený od nejnovějšího roku.
fn suggested_series(series: &[NumberSeries], issue_date: Option<Date>) -> Option<i64> {
    issue_date
        .and_then(|date| series.iter().find(|s| s.year == date.year()))
        .or_else(|| series.first())
        .map(|s| s.id)
}

/// Data potřebná k formuláři.
struct Context {
    vat_payer: bool,
    series: Vec<NumberSeries>,
    customers: Vec<Customer>,
    /// Upravovaná faktura, `None` u nové.
    invoice: Option<Invoice>,
}

impl Context {
    fn currency(&self) -> Currency {
        self.invoice
            .as_ref()
            .map_or(Currency::default(), |invoice| invoice.currency)
    }
}

/// Proč novou fakturu zatím nejde vystavit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Missing {
    Supplier,
    /// Moje údaje jsou uložené, ale neprojdou kontrolou (plátce bez DIČ).
    SupplierIncomplete,
    Series,
    Customers,
}

/// Výsledek načtení formuláře.
enum Loaded {
    Ready(Box<Context>),
    Blocked(Vec<Missing>),
    NotFound,
}

async fn load_new(db: SqlitePool) -> AppResult<Loaded> {
    let supplier = supplier::load(&db).await?;
    let series = number_series::list(&db).await?;
    let customers = customers::list(&db).await?;

    let missing: Vec<Missing> = [
        match &supplier {
            None => Some(Missing::Supplier),
            Some(supplier) if supplier.validate().is_err() => Some(Missing::SupplierIncomplete),
            Some(_) => None,
        },
        series.is_empty().then_some(Missing::Series),
        customers.is_empty().then_some(Missing::Customers),
    ]
    .into_iter()
    .flatten()
    .collect();
    let Some(supplier) = supplier.filter(|_| missing.is_empty()) else {
        return Ok(Loaded::Blocked(missing));
    };
    Ok(Loaded::Ready(Box::new(Context {
        vat_payer: supplier.vat_payer,
        series,
        customers,
        invoice: None,
    })))
}

async fn load_existing(db: SqlitePool, id: i64) -> AppResult<Loaded> {
    let invoice = match invoices::get(&db, id).await {
        Ok(invoice) => invoice,
        Err(AppError::NotFound(_)) => return Ok(Loaded::NotFound),
        Err(err) => return Err(err),
    };
    let customers = customers::list(&db).await?;
    Ok(Loaded::Ready(Box::new(Context {
        // Rozhoduje snímek dodavatele na faktuře, ne současné Moje údaje.
        vat_payer: invoice.supplier.vat_payer,
        series: Vec::new(),
        customers,
        invoice: Some(invoice),
    })))
}

enum LoadState {
    Loading(Pending<Loaded>),
    Ready(Box<Context>),
    Blocked(Vec<Missing>),
    NotFound,
    Failed(String),
}

enum SaveState {
    Idle,
    /// Formulář neprošel kontrolou. Hláška zmizí, jakmile jsou pole opravená.
    Invalid,
    Saving(Pending<Invoice>),
    /// Uloženo, stránka odchází na přehled.
    Saved,
    Failed(String),
}

/// Vytvoření (`id` je `None`) nebo úprava faktury.
pub struct InvoiceEditPage {
    id: Option<i64>,
    form: Form,
    load: LoadState,
    save: SaveState,
    /// Sleduje obsah formuláře přes [`Form::snapshot`].
    state: FormState<InvoiceForm>,
    pdf: PdfExport,
}

impl InvoiceEditPage {
    pub fn new(services: &Services, ctx: &egui::Context, id: Option<i64>) -> Self {
        let db = services.db.clone();
        let pending = match id {
            None => services.spawn(ctx, load_new(db)),
            Some(id) => services.spawn(ctx, load_existing(db, id)),
        };
        Self {
            id,
            form: Form::empty(),
            load: LoadState::Loading(pending),
            save: SaveState::Idle,
            state: FormState::new(InvoiceForm::default()),
            pdf: PdfExport::default(),
        }
    }

    fn creating(&self) -> bool {
        self.id.is_none()
    }

    /// Formulář se liší od načteného stavu a ještě není uložený.
    pub fn has_unsaved_changes(&self) -> bool {
        let LoadState::Ready(context) = &self.load else {
            return false;
        };
        !matches!(self.save, SaveState::Saved)
            && self
                .state
                .is_changed(&self.form.snapshot(context.currency()))
    }

    /// Probíhá ukládání? Do jeho konce aplikace nedovolí odejít.
    pub fn is_saving(&self) -> bool {
        matches!(self.save, SaveState::Saving(_))
    }

    pub fn ui(&mut self, ui: &mut Ui, services: &Services) -> Option<Route> {
        let mut navigate = self.poll(ui.ctx(), services);

        let title = match &self.load {
            LoadState::Ready(context) => match &context.invoice {
                Some(invoice) => format!("Faktura {}", invoice.number),
                None => "Nová faktura".to_owned(),
            },
            _ if self.creating() => "Nová faktura".to_owned(),
            _ => "Faktura".to_owned(),
        };
        ui.heading(title);
        if let LoadState::Ready(context) = &self.load
            && let Some(invoice) = &context.invoice
        {
            widgets::muted(
                ui,
                format!(
                    "Variabilní symbol {}. Číslo ani řadu faktury už nejde změnit.",
                    invoice.number.variable_symbol()
                ),
            );
        }
        ui.add_space(8.0);

        match &self.load {
            LoadState::Loading(_) => widgets::muted(ui, "Načítám…"),
            LoadState::NotFound => {
                widgets::error_notice(ui, "Faktura neexistuje, možná byla smazána.");
                if widgets::link_button(ui, "Zpět na přehled faktur").clicked() {
                    navigate = Some(Route::Invoices);
                }
            }
            LoadState::Failed(message) => {
                widgets::error_notice(ui, format!("Formulář se nepodařilo načíst. {message}"));
            }
            LoadState::Blocked(missing) => {
                for missing in missing {
                    if let Some(route) = missing_notice(ui, *missing) {
                        navigate = Some(route);
                    }
                }
            }
            LoadState::Ready(_) => {
                if let Some(route) = self.form_ui(ui, services) {
                    navigate = Some(route);
                }
            }
        }
        navigate
    }

    /// Vyzvedne výsledky úloh. Po uložení vrací návrat na přehled.
    fn poll(&mut self, ctx: &egui::Context, services: &Services) -> Option<Route> {
        self.pdf.update(ctx, services);

        if let LoadState::Loading(pending) = &mut self.load
            && let Some(result) = pending.poll()
        {
            self.load = match result {
                Ok(Loaded::Ready(context)) => {
                    self.form = match &context.invoice {
                        Some(invoice) => Form::existing(invoice),
                        None => Form::new_invoice(services.today()),
                    };
                    self.state
                        .set_saved(&self.form.snapshot(context.currency()));
                    LoadState::Ready(context)
                }
                Ok(Loaded::Blocked(missing)) => LoadState::Blocked(missing),
                Ok(Loaded::NotFound) => LoadState::NotFound,
                Err(err) => LoadState::Failed(error_message(&err)),
            };
        }

        if let SaveState::Saving(pending) = &mut self.save
            && let Some(result) = pending.poll()
        {
            match result {
                Ok(_) => {
                    self.save = SaveState::Saved;
                    return Some(Route::Invoices);
                }
                Err(err) => {
                    if let LoadState::Ready(context) = &self.load {
                        let snapshot = self.form.snapshot(context.currency());
                        self.state.failed(&snapshot, validation_errors(&err));
                    }
                    let message = match &err {
                        AppError::NotFound(_) if !self.creating() => {
                            "Faktura mezitím zmizela, možná byla smazána.".to_owned()
                        }
                        _ => error_message(&err),
                    };
                    self.save = SaveState::Failed(format!("Uložení selhalo. {message}"));
                }
            }
        }
        None
    }

    fn form_ui(&mut self, ui: &mut Ui, services: &Services) -> Option<Route> {
        let LoadState::Ready(context) = &self.load else {
            return None;
        };
        let creating = self.id.is_none();
        let form = &mut self.form;
        let rules = InvoiceRules {
            vat_payer: context.vat_payer,
            creating,
        };
        let today = services.today();

        // Po úpravě formuláře zmizí hlášky z nepovedeného uložení.
        if self.state.forget_stale(&form.snapshot(context.currency()))
            && matches!(self.save, SaveState::Failed(_))
        {
            self.save = SaveState::Idle;
        }

        // U nové faktury se řada předvyplní podle roku data vystavení,
        // dokud ji uživatel nevybere sám.
        if creating && !form.series_touched {
            form.series_id = suggested_series(&context.series, form.issue_date.value);
        }

        let parsed = InvoiceInput::from_form(&form.to_form(context.currency()), rules);
        let errors = self.state.errors(|| parsed.as_ref().err().cloned());
        let error = |field: Field| field_message(errors.as_ref(), field);

        let mut navigate = None;
        widgets::section(ui, "Faktura", |ui| {
            if creating {
                series_select(ui, form, &context.series, error(Field::Series));
            }
            customer_select(ui, form, context, error(Field::Customer));
            ui.horizontal_top(|ui| {
                widgets::date_field(
                    ui,
                    "Datum vystavení",
                    &mut form.issue_date,
                    today,
                    error(Field::IssueDate),
                );
                ui.add_space(16.0);
                if context.vat_payer {
                    widgets::date_field(
                        ui,
                        "Datum zdanitelného plnění",
                        &mut form.taxable_date,
                        today,
                        error(Field::TaxableDate),
                    );
                }
            });
            // U nové faktury je upozornění u výběru řady.
            if let Some(invoice) = &context.invoice {
                series_year_warning(ui, invoice.number.year, form.issue_date.value);
            }
            due_ui(ui, form, today, error(Field::DueDate));
            let payer_note = match (&context.invoice, context.vat_payer) {
                (None, true) => "Jste plátce DPH, u položek se uvádí sazba DPH.",
                (None, false) => "Nejste plátce DPH, faktura bude bez DPH.",
                (Some(_), true) => "Faktura je vystavená jako plátce DPH.",
                (Some(_), false) => "Faktura je vystavená jako neplátce DPH.",
            };
            widgets::hint(ui, payer_note);
        });
        ui.add_space(12.0);

        widgets::section(ui, "Položky", |ui| {
            items_ui(ui, form, context.vat_payer, errors.as_ref());
            show_field_error(ui, error(Field::Items));
            if ui.button("Přidat položku").clicked() {
                form.add_item();
            }
            ui.add_space(8.0);
            totals_ui(ui, form, context);
        });
        ui.add_space(12.0);

        let mut submit = false;
        ui.horizontal(|ui| {
            let saving = matches!(self.save, SaveState::Saving(_));
            let text = match () {
                _ if saving => "Ukládám…",
                _ if creating => "Vystavit fakturu",
                _ => "Uložit",
            };
            if widgets::primary_button(ui, text, !saving).clicked() {
                submit = true;
            }
            // PDF existující faktury: uloží se uložená verze, ne neuložené změny.
            let mut pdf = None;
            if let Some(invoice) = &context.invoice {
                let button = ui
                    .add_enabled(!self.pdf.is_busy(), egui::Button::new("Uložit PDF"))
                    .on_hover_text("Uloží uloženou verzi faktury, ne neuložené změny.");
                if button.clicked() {
                    pdf = Some(invoice.id);
                }
            }
            if let Some(id) = pdf {
                self.pdf.start(ui.ctx(), services, id);
            }
            if widgets::link(ui, "Zpět na přehled", theme::ACCENT, !saving).clicked() {
                navigate = Some(Route::Invoices);
            }
            let message = match &self.save {
                SaveState::Failed(message) => Some(message.clone()),
                SaveState::Invalid if parsed.is_err() => {
                    Some("Formulář obsahuje chyby, opravte prosím označená pole.".to_owned())
                }
                _ => None,
            };
            if let Some(message) = message {
                widgets::status_error(ui, message);
            }
        });

        self.pdf.status_ui(ui);

        if submit {
            self.state.submit();
            match parsed {
                Err(_) => self.save = SaveState::Invalid,
                Ok(input) => {
                    let db = services.db.clone();
                    let id = self.id;
                    self.save = SaveState::Saving(services.spawn(ui.ctx(), async move {
                        match id {
                            Some(id) => invoices::update(&db, id, input).await,
                            None => invoices::create(&db, input).await,
                        }
                    }));
                }
            }
        }
        navigate
    }
}

/// Upozornění na chybějící údaje s odkazem. Vrací stránku po kliknutí.
fn missing_notice(ui: &mut Ui, missing: Missing) -> Option<Route> {
    let (text, link, route) = match missing {
        Missing::Supplier => (
            "Než vystavíte fakturu, vyplňte prosím své fakturační údaje.",
            "Vyplnit Moje údaje",
            Route::Supplier,
        ),
        Missing::SupplierIncomplete => (
            "Moje údaje nejsou úplné (plátce DPH musí mít DIČ). Opravte je, pak půjde \
             fakturu vystavit.",
            "Opravit Moje údaje",
            Route::Supplier,
        ),
        Missing::Series => (
            "Není založená žádná číselná řada, bez ní nejde fakturu očíslovat.",
            "Založit číselnou řadu",
            Route::NumberSeries,
        ),
        Missing::Customers => (
            "Zatím nemáte žádného odběratele.",
            "Přidat odběratele",
            Route::NewCustomer,
        ),
    };
    let mut navigate = None;
    widgets::notice(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(text);
            if widgets::link_button(ui, link).clicked() {
                navigate = Some(route);
            }
        });
    });
    navigate
}

fn series_select(ui: &mut Ui, form: &mut Form, series: &[NumberSeries], error: Option<&str>) {
    let selected = series
        .iter()
        .find(|s| Some(s.id) == form.series_id)
        .copied();
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            let before = form.series_id;
            widgets::combo_field(
                ui,
                "Číselná řada",
                "series",
                selected
                    .map(|s| format!("Řada {}", s.year))
                    .unwrap_or_default(),
                160.0,
                error,
                |ui| {
                    for s in series {
                        ui.selectable_value(
                            &mut form.series_id,
                            Some(s.id),
                            format!("Řada {}", s.year),
                        );
                    }
                },
            );
            if form.series_id != before {
                form.series_touched = true;
            }
        });
        if let Some(series) = selected {
            ui.vertical(|ui| {
                ui.add_space(ui.text_style_height(&egui::TextStyle::Body) + 10.0);
                ui.label(
                    RichText::new(format!("Faktura bude mít číslo {}.", series.next_number))
                        .family(theme::semibold()),
                );
            });
        }
    });

    if let Some(series) = selected {
        series_year_warning(ui, series.year, form.issue_date.value);
    }
}

/// Datum vystavení v dřívějším roce, než je rok řady, je nejspíš omyl.
/// Jen upozornění, uložení neblokuje. Pozdější rok je v pořádku (v lednu
/// faktura za prosinec v řadě minulého roku).
fn series_year_warning(ui: &mut Ui, series_year: i32, issue_date: Option<Date>) {
    if let Some(issue) = issue_date
        && issue.year() < series_year
    {
        widgets::warning(
            ui,
            format!(
                "Datum vystavení je v roce {}, ale řada je pro rok {series_year}. Nejde o omyl?",
                issue.year(),
            ),
        );
    }
}

fn customer_select(ui: &mut Ui, form: &mut Form, context: &Context, error: Option<&str>) {
    // IČO, nebo aspoň DIČ odlišuje odběratele se stejným názvem.
    let label_text = |customer: &Customer| match (&customer.data.ico, &customer.data.dic) {
        (Some(ico), _) => format!("{} (IČO {ico})", customer.data.name),
        (None, Some(dic)) => format!("{} (DIČ {dic})", customer.data.name),
        (None, None) => customer.data.name.clone(),
    };
    // Odběratel faktury mezitím smazaný z adresáře.
    let deleted = context
        .invoice
        .as_ref()
        .filter(|invoice| invoice.customer_id.is_none())
        .map(|invoice| format!("{} (smazán z adresáře)", invoice.customer.name));
    let selected = match form.customer_id {
        Some(id) => context
            .customers
            .iter()
            .find(|c| c.id == id)
            .map(label_text)
            .unwrap_or_default(),
        None => deleted
            .clone()
            .unwrap_or_else(|| "Vyberte odběratele".to_owned()),
    };

    widgets::combo_field(ui, "Odběratel", "customer", selected, 420.0, error, |ui| {
        if let Some(deleted) = &deleted {
            ui.selectable_value(&mut form.customer_id, None, deleted.as_str());
        }
        for customer in &context.customers {
            ui.selectable_value(
                &mut form.customer_id,
                Some(customer.id),
                label_text(customer),
            );
        }
    });
    if context.invoice.is_some() {
        widgets::hint(
            ui,
            "Na faktuře zůstávají údaje odběratele z doby vystavení. Když vyberete jiného \
             odběratele, převezmou se jeho aktuální údaje z adresáře.",
        );
    }
}

fn due_ui(ui: &mut Ui, form: &mut Form, today: Date, error: Option<&str>) {
    field_label(ui, "Splatnost", false);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 16.0;
        for (choice, label) in [
            (Due::Days(14), "14 dní"),
            (Due::Days(30), "30 dní"),
            (Due::Other, "Jiné datum"),
        ] {
            let before = form.due;
            if ui.radio(form.due == choice, label).clicked() && before != choice {
                if choice == Due::Other {
                    // Vlastní datum začne od dosud vypočtené splatnosti.
                    form.due_other.value = form.due_date();
                }
                form.due = choice;
            }
        }
    });
    if form.due == Due::Other {
        widgets::date_field(ui, "Datum splatnosti", &mut form.due_other, today, error);
    } else {
        if let Some(due) = form.due_date() {
            widgets::hint(ui, format!("Splatnost {}", format::date(due)));
        }
        show_field_error(ui, error);
    }
}

/// Šířky sloupců tabulky položek.
const DESCRIPTION_WIDTH: f32 = 250.0;
const QUANTITY_WIDTH: f32 = 70.0;
const UNIT_WIDTH: f32 = 60.0;
const PRICE_WIDTH: f32 = 100.0;
const VAT_WIDTH: f32 = 60.0;
const BASE_WIDTH: f32 = 110.0;

fn items_ui(ui: &mut Ui, form: &mut Form, vat_payer: bool, errors: Option<&ValidationErrors>) {
    let item_error =
        |index: usize, field: ItemField| field_message(errors, Field::Item { index, field });

    // Akce se provedou až po vykreslení tabulky.
    enum Action {
        Up(usize),
        Down(usize),
        Remove(usize),
    }
    let mut action = None;
    let count = form.items.len();

    // Sloupce mají pevnou šířku, řádky jsou obyčejné vodorovné řady (ne `Grid`):
    // chyby položky jsou na samostatném řádku pod ní přes celou šířku, v úzkých
    // sloupcích by se lámaly.
    let columns: Vec<(ItemField, &str, f32, bool)> = [
        (ItemField::Description, "Popis", DESCRIPTION_WIDTH, false),
        (ItemField::Quantity, "Počet", QUANTITY_WIDTH, true),
        (ItemField::Unit, "MJ", UNIT_WIDTH, false),
        (ItemField::UnitPrice, "Cena za MJ", PRICE_WIDTH, true),
        (ItemField::VatRate, "Sazba DPH", VAT_WIDTH, true),
    ]
    .into_iter()
    .filter(|(field, ..)| vat_payer || *field != ItemField::VatRate)
    .collect();

    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
        ui.horizontal(|ui| {
            for (field, name, width, numeric) in &columns {
                let header = if *field == ItemField::VatRate {
                    "DPH %"
                } else {
                    name
                };
                let text = RichText::new(header).family(theme::semibold());
                if *numeric {
                    widgets::right_cell(ui, *width, text);
                } else {
                    widgets::left_cell(ui, *width, text);
                }
            }
            widgets::right_cell(
                ui,
                BASE_WIDTH,
                RichText::new("Celkem bez DPH").family(theme::semibold()),
            );
        });

        for (index, row) in form.items.iter_mut().enumerate() {
            let n = index + 1;
            ui.horizontal(|ui| {
                for (field, name, width, numeric) in &columns {
                    let value = match field {
                        ItemField::Description => &mut row.item.description,
                        ItemField::Quantity => &mut row.item.quantity,
                        ItemField::Unit => &mut row.item.unit,
                        ItemField::UnitPrice => &mut row.item.unit_price,
                        ItemField::VatRate => &mut row.item.vat_rate,
                    };
                    ui.scope(|ui| {
                        if item_error(index, *field).is_some() {
                            widgets::error_stroke(ui);
                        }
                        let mut edit = TextEdit::singleline(value)
                            .id_salt(("item", row.key, *name))
                            .desired_width(*width);
                        if *numeric {
                            edit = edit.align(egui::Align2::RIGHT_CENTER);
                        }
                        ui.add(edit).accessible_name(format!("{name}, položka {n}"));
                    });
                }
                let base = row
                    .item
                    .base_lenient()
                    .map(format::money)
                    .unwrap_or_default();
                widgets::right_cell(ui, BASE_WIDTH, base);
                ui.add_space(4.0);
                ui.spacing_mut().item_spacing.x = 2.0;
                let icon = |ui: &mut Ui, text: &str, enabled: bool, hint: &str| {
                    ui.add_enabled(enabled, egui::Button::new(text).small())
                        .on_hover_text(hint)
                        .accessible_name(format!("{hint}, položka {n}"))
                        .clicked()
                };
                if icon(ui, "↑", index > 0, "Posunout nahoru") {
                    action = Some(Action::Up(index));
                }
                if icon(ui, "↓", index + 1 < count, "Posunout dolů") {
                    action = Some(Action::Down(index));
                }
                if icon(ui, "×", true, "Odebrat položku") {
                    action = Some(Action::Remove(index));
                }
            });

            // Chyby položky pod ní, v pořadí sloupců.
            let messages: Vec<String> = columns
                .iter()
                .filter_map(|(field, name, ..)| {
                    item_error(index, *field).map(|message| format!("{name}: {message}"))
                })
                .collect();
            if !messages.is_empty() {
                ui.label(
                    RichText::new(messages.join("  "))
                        .color(theme::DANGER)
                        .small(),
                );
            }
        }
    });

    match action {
        Some(Action::Up(index)) => form.items.swap(index, index - 1),
        Some(Action::Down(index)) => form.items.swap(index, index + 1),
        Some(Action::Remove(index)) => {
            form.items.remove(index);
        }
        None => {}
    }
}

/// Šířky sloupců součtů.
const RATE_WIDTH: f32 = 70.0;
const AMOUNT_WIDTH: f32 = 130.0;
/// Šířka bloku součtů (tři sloupce rekapitulace s mezerami).
const TOTALS_WIDTH: f32 = RATE_WIDTH + 2.0 * AMOUNT_WIDTH + 2.0 * 16.0;

/// Živé součty a rekapitulace DPH vpravo pod položkami.
fn totals_ui(ui: &mut Ui, form: &Form, context: &Context) {
    let items: Vec<_> = form
        .items
        .iter()
        .filter_map(|row| row.item.to_item_lenient())
        .collect();
    let totals = calc::totals(&items, context.vat_payer);
    let currency = context.currency();
    let money = |value| format::money_with_currency(value, currency);

    ui.horizontal(|ui| {
        ui.add_space((ui.available_width() - TOTALS_WIDTH).max(0.0));
        ui.vertical(|ui| {
            ui.set_width(TOTALS_WIDTH);
            if !context.vat_payer {
                widgets::muted(ui, "Faktura je bez DPH (neplátce DPH).");
            } else if !totals.vat_lines.is_empty() {
                ui.label(RichText::new("Rekapitulace DPH").family(theme::semibold()));
                egui::Grid::new("vat_recap")
                    .num_columns(3)
                    .spacing([16.0, 2.0])
                    .show(ui, |ui| {
                        let muted = |text: &str| RichText::new(text).color(theme::MUTED);
                        widgets::right_cell(ui, RATE_WIDTH, muted("Sazba"));
                        widgets::right_cell(ui, AMOUNT_WIDTH, muted("Základ"));
                        widgets::right_cell(ui, AMOUNT_WIDTH, muted("DPH"));
                        ui.end_row();
                        for line in &totals.vat_lines {
                            widgets::right_cell(
                                ui,
                                RATE_WIDTH,
                                format!("{} %", format::decimal(line.rate)),
                            );
                            widgets::right_cell(ui, AMOUNT_WIDTH, money(line.base));
                            widgets::right_cell(ui, AMOUNT_WIDTH, money(line.vat));
                            ui.end_row();
                        }
                    });
                ui.add_space(8.0);
            }
            egui::Grid::new("totals")
                .num_columns(2)
                .spacing([16.0, 2.0])
                .show(ui, |ui| {
                    let label_width = TOTALS_WIDTH - AMOUNT_WIDTH - 16.0;
                    if context.vat_payer {
                        widgets::right_cell(ui, label_width, "Celkem bez DPH");
                        widgets::right_cell(ui, AMOUNT_WIDTH, money(totals.total_without_vat));
                        ui.end_row();
                        widgets::right_cell(ui, label_width, "DPH celkem");
                        widgets::right_cell(ui, AMOUNT_WIDTH, money(totals.total_vat));
                        ui.end_row();
                    }
                    widgets::right_cell(
                        ui,
                        label_width,
                        RichText::new("Celkem k úhradě").family(theme::bold()),
                    );
                    widgets::right_cell(
                        ui,
                        AMOUNT_WIDTH,
                        RichText::new(money(totals.total_with_vat))
                            .family(theme::bold())
                            .size(17.0),
                    );
                    ui.end_row();
                });
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use shared::InvoiceNumber;
    use time::macros::date;

    fn series(id: i64, year: i32) -> NumberSeries {
        NumberSeries {
            id,
            year,
            start_from: 1,
            invoice_count: 0,
            last_seq: None,
            next_number: InvoiceNumber::new(year, 1),
        }
    }

    #[test]
    fn suggests_series_for_issue_year_or_newest() {
        let all = [series(3, 2027), series(2, 2026), series(1, 2025)];
        assert_eq!(suggested_series(&all, Some(date!(2026 - 01 - 10))), Some(2));
        assert_eq!(suggested_series(&all, Some(date!(2030 - 01 - 10))), Some(3));
        assert_eq!(suggested_series(&all, None), Some(3));
        assert_eq!(suggested_series(&[], Some(date!(2026 - 01 - 10))), None);
    }

    #[test]
    fn due_date_follows_choice() {
        let mut form = Form::new_invoice(date!(2026 - 10 - 23));
        assert_eq!(form.due_date(), Some(date!(2026 - 11 - 06)));
        form.due = Due::Days(30);
        assert_eq!(form.due_date(), Some(date!(2026 - 11 - 22)));
        form.due = Due::Other;
        assert_eq!(form.due_date(), None);
        form.due_other.value = Some(date!(2026 - 12 - 01));
        assert_eq!(form.due_date(), Some(date!(2026 - 12 - 01)));
    }

    #[test]
    fn new_item_takes_unit_and_rate_from_last() {
        let mut form = Form::new_invoice(date!(2026 - 10 - 23));
        form.items[0].item.unit = "hod".into();
        form.items[0].item.vat_rate = "12".into();
        form.add_item();
        assert_eq!(form.items.len(), 2);
        assert_eq!(form.items[1].item.unit, "hod");
        assert_eq!(form.items[1].item.vat_rate, "12");
        assert_eq!(form.items[1].item.quantity, "1");
        assert_ne!(form.items[0].key, form.items[1].key);
    }
}
