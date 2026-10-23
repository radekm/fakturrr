//! Formulář faktury: nová faktura (`/faktury/nova`) a úprava (`/faktury/:id`).
//!
//! Převod a validace polí jsou v `shared::invoice`, součty v `shared::calc`.
//! Číslo faktury přiděluje server, formulář jen ukazuje, jaké bude.

use leptos::{ev::SubmitEvent, prelude::*, task::spawn_local};
use leptos_router::{
    components::A,
    hooks::{use_navigate, use_params_map},
};
use shared::{
    Currency, Customer, Field, Invoice, InvoiceForm, InvoiceInput, InvoiceRules, ItemField,
    ItemForm, NumberSeries, ValidationErrors, calc, format,
    invoice::{DEFAULT_VAT_RATE, format_date_input, parse_date},
};
use time::{Date, Duration};

use crate::{
    api::{self, ApiError},
    form::{error_text, today},
};

/// Volba splatnosti.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Due {
    Days(i64),
    /// Vlastní datum v `due_other`.
    Other,
}

/// Jedna položka ve formuláři. `key` drží identitu řádku při přesouvání.
#[derive(Clone, Copy)]
struct ItemRow {
    key: u64,
    quantity: RwSignal<String>,
    unit: RwSignal<String>,
    description: RwSignal<String>,
    unit_price: RwSignal<String>,
    vat_rate: RwSignal<String>,
}

impl ItemRow {
    fn new(key: u64, item: ItemForm) -> Self {
        Self {
            key,
            quantity: RwSignal::new(item.quantity),
            unit: RwSignal::new(item.unit),
            description: RwSignal::new(item.description),
            unit_price: RwSignal::new(item.unit_price),
            vat_rate: RwSignal::new(item.vat_rate),
        }
    }

    fn to_form(self) -> ItemForm {
        ItemForm {
            quantity: self.quantity.get(),
            unit: self.unit.get(),
            description: self.description.get(),
            unit_price: self.unit_price.get(),
            vat_rate: self.vat_rate.get(),
        }
    }
}

/// Hodnoty formuláře.
#[derive(Clone, Copy)]
struct FormState {
    series_id: RwSignal<Option<i64>>,
    /// Uživatel řadu vybral ručně, změna data vystavení ji už nepřepíše.
    series_touched: RwSignal<bool>,
    customer_id: RwSignal<Option<i64>>,
    issue_date: RwSignal<String>,
    taxable_date: RwSignal<String>,
    due: RwSignal<Due>,
    due_other: RwSignal<String>,
    items: RwSignal<Vec<ItemRow>>,
    next_key: StoredValue<u64>,
}

impl FormState {
    fn new() -> Self {
        Self {
            series_id: RwSignal::new(None),
            series_touched: RwSignal::new(false),
            customer_id: RwSignal::new(None),
            issue_date: RwSignal::new(String::new()),
            taxable_date: RwSignal::new(String::new()),
            due: RwSignal::new(Due::Days(14)),
            due_other: RwSignal::new(String::new()),
            items: RwSignal::new(Vec::new()),
            next_key: StoredValue::new(0),
        }
    }

    fn row(&self, item: ItemForm) -> ItemRow {
        let key = self.next_key.get_value();
        self.next_key.set_value(key + 1);
        ItemRow::new(key, item)
    }

    /// Nová faktura: dnešní data, splatnost 14 dní, jedna prázdná položka.
    fn fill_new(&self) {
        let today = format_date_input(today());
        self.issue_date.set(today.clone());
        self.taxable_date.set(today);
        self.due.set(Due::Days(14));
        let first = self.row(ItemForm {
            quantity: "1".to_string(),
            vat_rate: DEFAULT_VAT_RATE.to_string(),
            ..ItemForm::default()
        });
        self.items.set(vec![first]);
    }

    fn fill_existing(&self, invoice: &Invoice) {
        self.series_id.set(Some(invoice.series_id));
        self.customer_id.set(invoice.customer_id);
        self.issue_date.set(format_date_input(invoice.issue_date));
        self.taxable_date.set(
            invoice
                .taxable_date
                .map(format_date_input)
                .unwrap_or_default(),
        );
        let days = (invoice.due_date - invoice.issue_date).whole_days();
        self.due.set(match days {
            14 | 30 => Due::Days(days),
            _ => Due::Other,
        });
        self.due_other.set(format_date_input(invoice.due_date));
        let rows = invoice
            .items
            .iter()
            .map(|item| {
                self.row(ItemForm {
                    quantity: format::decimal_input(item.quantity),
                    unit: item.unit.clone(),
                    description: item.description.clone(),
                    unit_price: format::decimal_input(item.unit_price),
                    vat_rate: item.vat_rate.map(format::decimal_input).unwrap_or_default(),
                })
            })
            .collect();
        self.items.set(rows);
    }

    /// Datum splatnosti jako text pole: vypočtené z data vystavení, nebo vlastní.
    fn due_date(&self) -> String {
        match self.due.get() {
            Due::Days(days) => parse_date(&self.issue_date.get())
                .ok()
                .and_then(|issue| issue.checked_add(Duration::days(days)))
                .map(format_date_input)
                .unwrap_or_default(),
            Due::Other => self.due_other.get(),
        }
    }

    fn to_form(self, currency: Currency) -> InvoiceForm {
        InvoiceForm {
            series_id: self.series_id.get(),
            customer_id: self.customer_id.get(),
            issue_date: self.issue_date.get(),
            taxable_date: self.taxable_date.get(),
            due_date: self.due_date(),
            currency,
            items: self.items.get().into_iter().map(ItemRow::to_form).collect(),
        }
    }

    /// Přidá položku. MJ a sazbu převezme z poslední položky.
    fn add_item(&self) {
        let last = self.items.get_untracked().last().copied();
        let row = self.row(ItemForm {
            quantity: "1".to_string(),
            unit: last.map(|r| r.unit.get_untracked()).unwrap_or_default(),
            vat_rate: last
                .map(|r| r.vat_rate.get_untracked())
                .unwrap_or_else(|| DEFAULT_VAT_RATE.to_string()),
            ..ItemForm::default()
        });
        self.items.update(|items| items.push(row));
    }

    fn remove_item(&self, key: u64) {
        self.items.update(|items| items.retain(|r| r.key != key));
    }

    /// Posune položku o `offset` (−1 nahoru, +1 dolů).
    fn move_item(&self, key: u64, offset: isize) {
        self.items.update(|items| {
            let Some(from) = items.iter().position(|r| r.key == key) else {
                return;
            };
            let Some(to) = from
                .checked_add_signed(offset)
                .filter(|to| *to < items.len())
            else {
                return;
            };
            items.swap(from, to);
        });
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
#[derive(Clone, PartialEq)]
struct Context {
    vat_payer: bool,
    series: Vec<NumberSeries>,
    customers: Vec<Customer>,
    /// Upravovaná faktura, `None` u nové.
    invoice: Option<Invoice>,
}

/// Proč novou fakturu zatím nejde vystavit.
#[derive(Clone, Copy, PartialEq)]
enum Missing {
    Supplier,
    Series,
    Customers,
}

#[derive(Clone)]
enum LoadState {
    Loading,
    Ready(Box<Context>),
    Blocked(Vec<Missing>),
    NotFound,
    Failed(String),
}

#[derive(Clone, PartialEq)]
enum SaveState {
    Idle,
    /// Formulář neprošel kontrolou v klientovi. Hláška zmizí, jakmile jsou pole opravená.
    Invalid,
    Saving,
    Failed(String),
}

async fn load_new() -> Result<LoadState, ApiError> {
    let supplier = api::get_supplier().await?;
    let series = api::list_series().await?;
    let customers = api::list_customers().await?;

    let missing: Vec<Missing> = [
        supplier.is_none().then_some(Missing::Supplier),
        series.is_empty().then_some(Missing::Series),
        customers.is_empty().then_some(Missing::Customers),
    ]
    .into_iter()
    .flatten()
    .collect();
    let Some(supplier) = supplier.filter(|_| missing.is_empty()) else {
        return Ok(LoadState::Blocked(missing));
    };
    Ok(LoadState::Ready(Box::new(Context {
        vat_payer: supplier.vat_payer,
        series,
        customers,
        invoice: None,
    })))
}

async fn load_existing(id: i64) -> Result<LoadState, ApiError> {
    let invoice = match api::get_invoice(id).await {
        Ok(invoice) => invoice,
        Err(ApiError::Status(404)) => return Ok(LoadState::NotFound),
        Err(err) => return Err(err),
    };
    let customers = api::list_customers().await?;
    Ok(LoadState::Ready(Box::new(Context {
        // Rozhoduje snímek dodavatele na faktuře, ne současné Moje údaje.
        vat_payer: invoice.supplier.vat_payer,
        series: Vec::new(),
        customers,
        invoice: Some(invoice),
    })))
}

fn missing_notice(missing: Missing) -> impl IntoView {
    let (text, href, link) = match missing {
        Missing::Supplier => (
            "Než vystavíte fakturu, vyplňte prosím své fakturační údaje. ",
            "/moje-udaje",
            "Vyplnit Moje údaje",
        ),
        Missing::Series => (
            "Není založená žádná číselná řada, bez ní nejde fakturu očíslovat. ",
            "/ciselne-rady",
            "Založit číselnou řadu",
        ),
        Missing::Customers => (
            "Zatím nemáte žádného odběratele. ",
            "/odberatele/novy",
            "Přidat odběratele",
        ),
    };
    view! {
        <p class="notice">{text} <A href=href>{link}</A></p>
    }
}

/// Vytvoření nebo úprava faktury.
#[component]
pub fn InvoiceEdit() -> impl IntoView {
    let params = use_params_map();
    // `None` = nová faktura. Neplatné id se chová jako neexistující faktura.
    let id: Option<Result<i64, ()>> = params
        .get_untracked()
        .get("id")
        .map(|id| id.parse::<i64>().map_err(|_| ()));
    let creating = id.is_none();

    let form = FormState::new();
    let load_state = RwSignal::new(LoadState::Loading);
    let save_state = RwSignal::new(SaveState::Idle);
    let submitted = RwSignal::new(false);
    let server_errors = RwSignal::new(None::<ValidationErrors>);
    let navigate = use_navigate();

    spawn_local(async move {
        let result = match id {
            None => load_new().await,
            Some(Ok(id)) => load_existing(id).await,
            Some(Err(())) => Ok(LoadState::NotFound),
        };
        let state = match result {
            Ok(state) => state,
            Err(err) => LoadState::Failed(err.to_string()),
        };
        if let LoadState::Ready(context) = &state {
            match &context.invoice {
                Some(invoice) => form.fill_existing(invoice),
                None => form.fill_new(),
            }
        }
        load_state.set(state);
    });

    let context = Memo::new(move |_| match load_state.get() {
        LoadState::Ready(context) => Some(*context),
        _ => None,
    });
    let vat_payer = move || context.with(|c| c.as_ref().is_some_and(|c| c.vat_payer));
    let currency = move || {
        context.with(|c| {
            c.as_ref()
                .and_then(|c| c.invoice.as_ref())
                .map_or(Currency::default(), |invoice| invoice.currency)
        })
    };
    let rules = move || InvoiceRules {
        vat_payer: vat_payer(),
        creating,
    };

    // U nové faktury se řada předvyplní podle roku data vystavení,
    // dokud ji uživatel nevybere sám.
    Effect::new(move |_| {
        let issue_date = parse_date(&form.issue_date.get()).ok();
        if !creating || form.series_touched.get_untracked() {
            return;
        }
        context.with(|c| {
            if let Some(c) = c {
                form.series_id.set(suggested_series(&c.series, issue_date));
            }
        });
    });

    let parsed = Memo::new(move |_| InvoiceInput::from_form(&form.to_form(currency()), rules()));
    let errors = Memo::new(move |_| {
        submitted
            .get()
            .then(|| parsed.get().err())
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
    // Chyba pole položky. Index se dopočítává, protože se řádky dají přesouvat.
    let item_error = move |key: u64, field: ItemField| {
        Signal::derive(move || {
            let index = form
                .items
                .with(|items| items.iter().position(|r| r.key == key))?;
            errors.get().and_then(|errors| {
                errors
                    .get(Field::Item { index, field })
                    .map(|err| error_text(err.kind))
            })
        })
    };

    let totals = Memo::new(move |_| {
        let items: Vec<_> = form
            .items
            .get()
            .into_iter()
            .filter_map(|row| row.to_form().to_item_lenient())
            .collect();
        calc::totals(&items, vat_payer())
    });

    let selected_series = Memo::new(move |_| {
        let id = form.series_id.get()?;
        context.with(|c| c.as_ref()?.series.iter().find(|s| s.id == id).copied())
    });

    // Datum vystavení v dřívějším roce, než je rok řady, je nejspíš omyl.
    let year_warning = move || {
        let series = selected_series.get()?;
        let issue = parse_date(&form.issue_date.get()).ok()?;
        (issue.year() < series.year).then(|| {
            format!(
                "Datum vystavení je v roce {}, ale řada je pro rok {}. Nejde o omyl?",
                issue.year(),
                series.year
            )
        })
    };

    let due_preview = move || {
        if form.due.get() == Due::Other {
            return None;
        }
        parse_date(&form.due_date())
            .ok()
            .map(|due| format!("Splatnost {}", format::date(due)))
    };

    let on_submit = move |ev: SubmitEvent| {
        ev.prevent_default();
        submitted.set(true);
        server_errors.set(None);

        let Ok(input) = parsed.get_untracked() else {
            save_state.set(SaveState::Invalid);
            return;
        };

        save_state.set(SaveState::Saving);
        let navigate = navigate.clone();
        spawn_local(async move {
            let result = match id {
                Some(Ok(id)) => api::update_invoice(id, &input).await,
                _ => api::create_invoice(&input).await,
            };
            match result {
                Ok(_) => navigate("/", Default::default()),
                Err(err) => {
                    let message = match &err {
                        ApiError::Validation(errors) => {
                            server_errors.set(Some(errors.clone()));
                            err.to_string()
                        }
                        ApiError::Status(409) if creating => {
                            "Fakturu teď nejde vystavit. Zkontrolujte, zda jsou vyplněné Moje údaje \
                             a zda v číselné řadě zbývají volná čísla."
                                .to_string()
                        }
                        ApiError::Status(404) if !creating => {
                            "Faktura mezitím zmizela, možná byla smazána.".to_string()
                        }
                        _ => err.to_string(),
                    };
                    save_state.set(SaveState::Failed(format!("Uložení selhalo. {message}")));
                }
            }
        });
    };

    let series_select = move |series: Vec<NumberSeries>| {
        view! {
            <div class="row">
                <div class="field">
                    <label for="series">"Číselná řada"</label>
                    <select
                        id="series"
                        aria-invalid=move || error_for(Field::Series).get().is_some().then_some("true")
                        on:change=move |ev| {
                            form.series_touched.set(true);
                            form.series_id.set(event_target_value(&ev).parse::<i64>().ok());
                        }
                    >
                        {series
                            .into_iter()
                            .map(|s| {
                                view! {
                                    <option
                                        value=s.id.to_string()
                                        prop:selected=move || form.series_id.get() == Some(s.id)
                                    >
                                        {format!("Řada {}", s.year)}
                                    </option>
                                }
                            })
                            .collect_view()}
                    </select>
                    {move || {
                        error_for(Field::Series)
                            .get()
                            .map(|message| view! { <p class="field-error">{message}</p> })
                    }}
                </div>
                <p class="field-note preview">
                    {move || {
                        selected_series
                            .get()
                            .map(|s| format!("Faktura bude mít číslo {}.", s.next_number))
                    }}
                </p>
            </div>
            {move || year_warning().map(|text| view! { <p class="hint warning">{text}</p> })}
        }
    };

    let customer_select = move |context: &Context| {
        let customers = context.customers.clone();
        // Odběratel faktury mezitím smazaný z adresáře.
        let deleted = context
            .invoice
            .as_ref()
            .filter(|invoice| invoice.customer_id.is_none())
            .map(|invoice| invoice.customer.name.clone());
        let editing = context.invoice.is_some();
        view! {
            <div class="field">
                <label for="customer">"Odběratel"</label>
                <select
                    id="customer"
                    aria-invalid=move || error_for(Field::Customer).get().is_some().then_some("true")
                    on:change=move |ev| {
                        form.customer_id.set(event_target_value(&ev).parse::<i64>().ok());
                    }
                >
                    {match deleted {
                        Some(name) => {
                            view! {
                                <option value="" prop:selected=move || form.customer_id.get().is_none()>
                                    {format!("{name} (smazán z adresáře)")}
                                </option>
                            }
                                .into_any()
                        }
                        None if !editing => {
                            view! {
                                <option value="" prop:selected=move || form.customer_id.get().is_none()>
                                    "Vyberte odběratele"
                                </option>
                            }
                                .into_any()
                        }
                        None => ().into_any(),
                    }}
                    {customers
                        .into_iter()
                        .map(|c| {
                            view! {
                                <option
                                    value=c.id.to_string()
                                    prop:selected=move || form.customer_id.get() == Some(c.id)
                                >
                                    {format!("{} (IČO {})", c.data.name, c.data.ico)}
                                </option>
                            }
                        })
                        .collect_view()}
                </select>
                {move || {
                    error_for(Field::Customer)
                        .get()
                        .map(|message| view! { <p class="field-error">{message}</p> })
                }}
            </div>
            {editing
                .then(|| {
                    view! {
                        <p class="hint">
                            "Na faktuře zůstávají údaje odběratele z doby vystavení. "
                            "Když vyberete jiného odběratele, převezmou se jeho aktuální údaje z adresáře."
                        </p>
                    }
                })}
        }
    };

    let date_field = move |id: &'static str,
                           label: &'static str,
                           value: RwSignal<String>,
                           field: Field| {
        let error = error_for(field);
        view! {
            <div class="field narrow-date">
                <label for=id>{label}</label>
                <input
                    type="date"
                    id=id
                    name=id
                    aria-invalid=move || error.get().is_some().then_some("true")
                    bind:value=value
                />
                {move || error.get().map(|message| view! { <p class="field-error">{message}</p> })}
            </div>
        }
    };

    let due_radio = move |choice: Due, label: &'static str| {
        view! {
            <label class="radio">
                <input
                    type="radio"
                    name="due"
                    prop:checked=move || form.due.get() == choice
                    on:change=move |_| {
                        if choice == Due::Other && form.due.get_untracked() != Due::Other {
                            // Vlastní datum začne od dosud vypočtené splatnosti.
                            form.due_other.set(form.due_date());
                        }
                        form.due.set(choice);
                    }
                />
                {label}
            </label>
        }
    };

    let item_input = move |row_key: u64,
                           value: RwSignal<String>,
                           field: ItemField,
                           label: &'static str,
                           numeric: bool| {
        let error = item_error(row_key, field);
        let aria_label = move || {
            let index = form
                .items
                .with(|items| items.iter().position(|r| r.key == row_key))
                .unwrap_or(0);
            format!("{label}, položka {}", index + 1)
        };
        view! {
            <input
                type="text"
                class:num=numeric
                inputmode=numeric.then_some("decimal")
                aria-label=aria_label
                aria-invalid=move || error.get().is_some().then_some("true")
                bind:value=value
            />
            {move || error.get().map(|message| view! { <p class="field-error">{message}</p> })}
        }
    };

    let items_table = move || {
        let payer = vat_payer();
        view! {
            <table class="items">
                <thead>
                    <tr>
                        <th class="description">"Popis"</th>
                        <th class="quantity num">"Počet"</th>
                        <th class="unit">"MJ"</th>
                        <th class="price num">"Cena za MJ"</th>
                        {payer.then(|| view! { <th class="vat num">"DPH %"</th> })}
                        <th class="base num">"Celkem bez DPH"</th>
                        <th class="row-actions">
                            <span class="visually-hidden">"Akce"</span>
                        </th>
                    </tr>
                </thead>
                <tbody>
                    <For each=move || form.items.get() key=|row| row.key let:row>
                        {
                            let key = row.key;
                            let position = Memo::new(move |_| {
                                form.items.with(|items| {
                                    let index = items.iter().position(|r| r.key == key);
                                    (index, items.len())
                                })
                            });
                            let is_first = move || position.get().0 == Some(0);
                            let is_last = move || {
                                let (index, len) = position.get();
                                index.is_some_and(|i| i + 1 == len)
                            };
                            view! {
                                <tr>
                                    <td class="description" data-label="Popis">
                                        {item_input(key, row.description, ItemField::Description, "Popis", false)}
                                    </td>
                                    <td class="quantity" data-label="Počet">
                                        {item_input(key, row.quantity, ItemField::Quantity, "Počet", true)}
                                    </td>
                                    <td class="unit" data-label="MJ">
                                        {item_input(key, row.unit, ItemField::Unit, "MJ", false)}
                                    </td>
                                    <td class="price" data-label="Cena za MJ">
                                        {item_input(key, row.unit_price, ItemField::UnitPrice, "Cena za MJ", true)}
                                    </td>
                                    {payer
                                        .then(|| {
                                            view! {
                                                <td class="vat" data-label="DPH %">
                                                    {item_input(key, row.vat_rate, ItemField::VatRate, "Sazba DPH", true)}
                                                </td>
                                            }
                                        })}
                                    <td class="base num" data-label="Celkem bez DPH">
                                        {move || {
                                            row.to_form()
                                                .base_lenient()
                                                .map(format::money)
                                                .unwrap_or_default()
                                        }}
                                    </td>
                                    <td class="row-actions">
                                        <button
                                            type="button"
                                            class="icon-button"
                                            title="Posunout nahoru"
                                            aria-label="Posunout nahoru"
                                            disabled=is_first
                                            on:click=move |_| form.move_item(key, -1)
                                        >
                                            "↑"
                                        </button>
                                        <button
                                            type="button"
                                            class="icon-button"
                                            title="Posunout dolů"
                                            aria-label="Posunout dolů"
                                            disabled=is_last
                                            on:click=move |_| form.move_item(key, 1)
                                        >
                                            "↓"
                                        </button>
                                        <button
                                            type="button"
                                            class="icon-button danger"
                                            title="Odebrat položku"
                                            aria-label="Odebrat položku"
                                            on:click=move |_| form.remove_item(key)
                                        >
                                            "✕"
                                        </button>
                                    </td>
                                </tr>
                            }
                        }
                    </For>
                </tbody>
            </table>
            {move || {
                error_for(Field::Items)
                    .get()
                    .map(|message| view! { <p class="field-error">{message}</p> })
            }}
            <p>
                <button type="button" class="secondary" on:click=move |_| form.add_item()>
                    "Přidat položku"
                </button>
            </p>
        }
    };

    let totals_view = move || {
        let currency = currency();
        let money = move |value| format::money_with_currency(value, currency);
        let t = totals.get();
        if !vat_payer() {
            return view! {
                <div class="totals">
                    <p class="muted">"Faktura je bez DPH (neplátce DPH)."</p>
                    <dl>
                        <dt class="grand">"Celkem k úhradě"</dt>
                        <dd class="grand">{money(t.total_with_vat)}</dd>
                    </dl>
                </div>
            }
            .into_any();
        }
        let recap = (!t.vat_lines.is_empty()).then(|| view! {
                <table class="vat-recap">
                    <caption>"Rekapitulace DPH"</caption>
                    <thead>
                        <tr>
                            <th class="num">"Sazba"</th>
                            <th class="num">"Základ"</th>
                            <th class="num">"DPH"</th>
                        </tr>
                    </thead>
                    <tbody>
                        {t
                            .vat_lines
                            .iter()
                            .map(|line| {
                                view! {
                                    <tr>
                                        <td class="num">{format!("{} %", format::decimal(line.rate))}</td>
                                        <td class="num">{money(line.base)}</td>
                                        <td class="num">{money(line.vat)}</td>
                                    </tr>
                                }
                            })
                            .collect_view()}
                    </tbody>
                </table>
        });
        view! {
            <div class="totals">
                {recap}
                <dl>
                    <dt>"Celkem bez DPH"</dt>
                    <dd>{money(t.total_without_vat)}</dd>
                    <dt>"DPH celkem"</dt>
                    <dd>{money(t.total_vat)}</dd>
                    <dt class="grand">"Celkem k úhradě"</dt>
                    <dd class="grand">{money(t.total_with_vat)}</dd>
                </dl>
            </div>
        }
        .into_any()
    };

    let form_view = move |context: Context| {
        let payer = context.vat_payer;
        // PDF existující faktury. Stáhne se uložená verze, ne neuložené změny.
        let pdf_link = context.invoice.as_ref().map(|invoice| {
            view! {
                <a
                    class="button secondary"
                    href=api::invoice_pdf_url(invoice.id)
                    download=""
                    rel="external"
                    title="Stáhne uloženou verzi faktury."
                >
                    "Stáhnout PDF"
                </a>
            }
        });
        let payer_note = match (&context.invoice, payer) {
            (None, true) => "Jste plátce DPH, u položek se uvádí sazba DPH.",
            (None, false) => "Nejste plátce DPH, faktura bude bez DPH.",
            (Some(_), true) => "Faktura je vystavená jako plátce DPH.",
            (Some(_), false) => "Faktura je vystavená jako neplátce DPH.",
        };
        view! {
            <form class="form wide" on:submit=on_submit.clone() novalidate>
                <fieldset>
                    <legend>"Faktura"</legend>
                    {creating.then(|| series_select(context.series.clone()))}
                    {customer_select(&context)}
                    <div class="row">
                        {date_field("issue_date", "Datum vystavení", form.issue_date, Field::IssueDate)}
                        {payer
                            .then(|| {
                                date_field(
                                    "taxable_date",
                                    "Datum zdanitelného plnění",
                                    form.taxable_date,
                                    Field::TaxableDate,
                                )
                            })}
                    </div>
                    <div class="field">
                        <span class="label">"Splatnost"</span>
                        <div class="radios">
                            {due_radio(Due::Days(14), "14 dní")}
                            {due_radio(Due::Days(30), "30 dní")}
                            {due_radio(Due::Other, "Jiné datum")}
                        </div>
                    </div>
                    <Show when=move || form.due.get() == Due::Other>
                        {date_field("due_date", "Datum splatnosti", form.due_other, Field::DueDate)}
                    </Show>
                    <Show when=move || form.due.get() != Due::Other>
                        <p class="hint">{due_preview}</p>
                        {move || {
                            error_for(Field::DueDate)
                                .get()
                                .map(|message| view! { <p class="field-error">{message}</p> })
                        }}
                    </Show>
                    <p class="hint">{payer_note}</p>
                </fieldset>

                <fieldset>
                    <legend>"Položky"</legend>
                    {items_table}
                    {totals_view}
                </fieldset>

                <div class="actions">
                    <button type="submit" disabled=move || save_state.get() == SaveState::Saving>
                        {move || match save_state.get() {
                            SaveState::Saving => "Ukládám…",
                            _ if creating => "Vystavit fakturu",
                            _ => "Uložit",
                        }}
                    </button>
                    {pdf_link}
                    <A href="/" attr:class="link-button">
                        "Zpět na přehled"
                    </A>
                    {move || {
                        let message = match save_state.get() {
                            SaveState::Failed(message) => message,
                            SaveState::Invalid if parsed.with(Result::is_err) => {
                                "Formulář obsahuje chyby, opravte prosím označená pole.".to_string()
                            }
                            SaveState::Invalid | SaveState::Idle | SaveState::Saving => {
                                return None;
                            }
                        };
                        Some(view! { <span class="status error">{message}</span> })
                    }}
                </div>
            </form>
        }
    };

    let title = move || match context.get().and_then(|c| c.invoice) {
        Some(invoice) => format!("Faktura {}", invoice.number),
        None if creating => "Nová faktura".to_string(),
        None => "Faktura".to_string(),
    };
    let subtitle = move || {
        context.get().and_then(|c| c.invoice).map(|invoice| {
            view! {
                <p class="muted intro">
                    {format!(
                        "Variabilní symbol {}. Číslo ani řadu faktury už nejde změnit.",
                        invoice.number.variable_symbol()
                    )}
                </p>
            }
        })
    };

    view! {
        <h1>{title}</h1>
        {subtitle}
        {move || match load_state.get() {
            LoadState::Loading => view! { <p class="muted">"Načítám…"</p> }.into_any(),
            LoadState::NotFound => {
                view! {
                    <p class="notice error">"Faktura neexistuje, možná byla smazána."</p>
                    <p>
                        <A href="/">"Zpět na přehled faktur"</A>
                    </p>
                }
                    .into_any()
            }
            LoadState::Failed(message) => {
                view! { <p class="notice error">"Formulář se nepodařilo načíst. " {message}</p> }
                    .into_any()
            }
            LoadState::Blocked(missing) => {
                missing.into_iter().map(missing_notice).collect_view().into_any()
            }
            LoadState::Ready(context) => form_view(*context).into_any(),
        }}
    }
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
}
