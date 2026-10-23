//! Odběratelé: seznam a formulář pro přidání a úpravu, s načtením údajů z ARES.

use leptos::{ev::SubmitEvent, prelude::*, task::spawn_local};
use leptos_router::{
    components::A,
    hooks::{use_navigate, use_params_map},
};
use shared::{Customer, CustomerData, Field, ValidationErrors, validate_ico};

use crate::{
    api::{self, ApiError},
    form::{TextField, error_text},
};

/// Adresa na jednom řádku, např. „Jankovcova 1522/53, 170 00 Praha 7“.
fn address_line(data: &CustomerData) -> String {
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

/// Stav seznamu odběratelů.
#[derive(Clone)]
enum ListState {
    Loading,
    Loaded(Vec<Customer>),
    Failed(String),
}

/// Adresář odběratelů.
#[component]
pub fn Customers() -> impl IntoView {
    let state = RwSignal::new(ListState::Loading);
    // Chyba posledního mazání.
    let delete_error = RwSignal::new(None::<String>);

    spawn_local(async move {
        match api::list_customers().await {
            Ok(customers) => state.set(ListState::Loaded(customers)),
            Err(err) => state.set(ListState::Failed(err.to_string())),
        }
    });

    let delete = move |customer: Customer| {
        let question = format!(
            "Opravdu smazat odběratele „{}“? Vystavené faktury zůstanou beze změny.",
            customer.data.name
        );
        if !window().confirm_with_message(&question).unwrap_or(false) {
            return;
        }
        delete_error.set(None);
        spawn_local(async move {
            match api::delete_customer(customer.id).await {
                Ok(()) => state.update(|state| {
                    if let ListState::Loaded(customers) = state {
                        customers.retain(|c| c.id != customer.id);
                    }
                }),
                Err(err) => delete_error.set(Some(format!("Smazání se nepovedlo. {err}"))),
            }
        });
    };

    view! {
        <div class="page-header">
            <h1>"Odběratelé"</h1>
            <A href="/odberatele/novy" attr:class="button">
                "Přidat odběratele"
            </A>
        </div>
        {move || delete_error.get().map(|message| view! { <p class="notice error">{message}</p> })}
        {move || match state.get() {
            ListState::Loading => view! { <p class="muted">"Načítám odběratele…"</p> }.into_any(),
            ListState::Failed(message) => {
                view! { <p class="notice error">"Odběratele se nepodařilo načíst. " {message}</p> }
                    .into_any()
            }
            ListState::Loaded(customers) if customers.is_empty() => {
                view! {
                    <p class="muted">
                        "Zatím tu nejsou žádní odběratelé. Přidejte prvního, údaje můžete načíst z ARES podle IČO."
                    </p>
                }
                    .into_any()
            }
            ListState::Loaded(customers) => {
                view! {
                    <table class="list">
                        <thead>
                            <tr>
                                <th>"Název"</th>
                                <th>"IČO"</th>
                                <th>"DIČ"</th>
                                <th>"Adresa"</th>
                                <th class="actions-col">
                                    <span class="visually-hidden">"Akce"</span>
                                </th>
                            </tr>
                        </thead>
                        <tbody>
                            {customers
                                .into_iter()
                                .map(|customer| {
                                    let href = format!("/odberatele/{}", customer.id);
                                    let address = address_line(&customer.data);
                                    let for_delete = customer.clone();
                                    view! {
                                        <tr>
                                            <td>
                                                <A href=href.clone()>{customer.data.name.clone()}</A>
                                            </td>
                                            <td>{customer.data.ico.clone()}</td>
                                            <td>{customer.data.dic.clone().unwrap_or_default()}</td>
                                            <td>{address}</td>
                                            <td class="actions-col">
                                                <A href=href attr:class="link-button">
                                                    "Upravit"
                                                </A>
                                                <button
                                                    type="button"
                                                    class="link-button danger"
                                                    on:click=move |_| delete(for_delete.clone())
                                                >
                                                    "Smazat"
                                                </button>
                                            </td>
                                        </tr>
                                    }
                                })
                                .collect_view()}
                        </tbody>
                    </table>
                }
                    .into_any()
            }
        }}
    }
}

/// Hodnoty formuláře odběratele.
#[derive(Clone, Copy)]
struct CustomerForm {
    name: RwSignal<String>,
    street: RwSignal<String>,
    city: RwSignal<String>,
    postal_code: RwSignal<String>,
    ico: RwSignal<String>,
    dic: RwSignal<String>,
}

impl CustomerForm {
    fn new() -> Self {
        Self {
            name: RwSignal::new(String::new()),
            street: RwSignal::new(String::new()),
            city: RwSignal::new(String::new()),
            postal_code: RwSignal::new(String::new()),
            ico: RwSignal::new(String::new()),
            dic: RwSignal::new(String::new()),
        }
    }

    /// Vyplní formulář uloženými údaji nebo údaji z ARES.
    fn fill(&self, data: CustomerData) {
        self.name.set(data.name);
        self.street.set(data.street);
        self.city.set(data.city);
        self.postal_code.set(data.postal_code);
        self.ico.set(data.ico);
        self.dic.set(data.dic.unwrap_or_default());
    }

    fn to_data(self) -> CustomerData {
        CustomerData {
            name: self.name.get(),
            street: self.street.get(),
            city: self.city.get(),
            postal_code: self.postal_code.get(),
            ico: self.ico.get(),
            dic: Some(self.dic.get()),
        }
        .normalized()
    }
}

#[derive(Clone, PartialEq)]
enum LoadState {
    Loading,
    Ready,
    NotFound,
    Failed(String),
}

#[derive(Clone, PartialEq)]
enum AresState {
    Idle,
    Loading,
    Loaded,
    /// Chyba, která nepatří k poli (nenalezeno, ARES nedostupný).
    Failed(String),
}

#[derive(Clone, PartialEq)]
enum SaveState {
    Idle,
    Saving,
    Failed(String),
}

/// Přidání (`/odberatele/novy`) nebo úprava (`/odberatele/:id`) odběratele.
#[component]
pub fn CustomerEdit() -> impl IntoView {
    let params = use_params_map();
    // `None` = nový odběratel. Neplatné id se chová jako neexistující odběratel.
    let id: Option<Result<i64, ()>> = params
        .get_untracked()
        .get("id")
        .map(|id| id.parse::<i64>().map_err(|_| ()));
    let is_new = id.is_none();

    let form = CustomerForm::new();
    let load_state = RwSignal::new(if is_new {
        LoadState::Ready
    } else {
        LoadState::Loading
    });
    let save_state = RwSignal::new(SaveState::Idle);
    let ares_state = RwSignal::new(AresState::Idle);
    let submitted = RwSignal::new(false);
    // Chyby polí ze serveru (při uložení nebo dotazu do ARES).
    let server_errors = RwSignal::new(None::<ValidationErrors>);
    let navigate = use_navigate();

    match id {
        None => {}
        Some(Err(())) => load_state.set(LoadState::NotFound),
        Some(Ok(id)) => spawn_local(async move {
            match api::get_customer(id).await {
                Ok(customer) => {
                    form.fill(customer.data);
                    load_state.set(LoadState::Ready);
                }
                Err(ApiError::Status(404)) => load_state.set(LoadState::NotFound),
                Err(err) => load_state.set(LoadState::Failed(err.to_string())),
            }
        }),
    }

    let errors: Memo<Option<ValidationErrors>> = Memo::new(move |_| {
        submitted
            .get()
            .then(|| form.to_data().validate().err())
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

    let load_from_ares = move |_| {
        server_errors.set(None);
        let ico = form.to_data().ico;
        if let Err(err) = validate_ico(&ico) {
            server_errors.set(Some(ValidationErrors(vec![shared::FieldError {
                field: Field::Ico,
                kind: if ico.is_empty() {
                    shared::FieldErrorKind::Required
                } else {
                    shared::FieldErrorKind::Ico(err)
                },
            }])));
            ares_state.set(AresState::Idle);
            return;
        }

        ares_state.set(AresState::Loading);
        spawn_local(async move {
            match api::ares(&ico).await {
                Ok(data) => {
                    form.fill(data);
                    ares_state.set(AresState::Loaded);
                }
                Err(ApiError::Validation(errors)) => {
                    server_errors.set(Some(errors));
                    ares_state.set(AresState::Idle);
                }
                Err(ApiError::Status(404)) => ares_state.set(AresState::Failed(
                    "Subjekt s tímto IČO v ARES není. Zkontrolujte IČO, nebo údaje vyplňte ručně."
                        .to_string(),
                )),
                Err(ApiError::Status(502)) => ares_state.set(AresState::Failed(
                    "ARES teď neodpovídá. Zkuste to prosím později, nebo údaje vyplňte ručně."
                        .to_string(),
                )),
                Err(err) => ares_state.set(AresState::Failed(format!(
                    "Údaje z ARES se nepodařilo načíst. {err}"
                ))),
            }
        });
    };

    let on_submit = move |ev: SubmitEvent| {
        ev.prevent_default();
        submitted.set(true);
        server_errors.set(None);

        let data = form.to_data();
        if data.validate().is_err() {
            save_state.set(SaveState::Failed(
                "Formulář obsahuje chyby, opravte prosím označená pole.".to_string(),
            ));
            return;
        }

        save_state.set(SaveState::Saving);
        let navigate = navigate.clone();
        spawn_local(async move {
            let result = match id {
                Some(Ok(id)) => api::update_customer(id, &data).await,
                _ => api::create_customer(&data).await,
            };
            match result {
                Ok(_) => navigate("/odberatele", Default::default()),
                Err(err) => {
                    if let ApiError::Validation(errors) = &err {
                        server_errors.set(Some(errors.clone()));
                    }
                    save_state.set(SaveState::Failed(format!("Uložení selhalo. {err}")));
                }
            }
        });
    };

    let form_view = move || {
        view! {
            <form class="form" on:submit=on_submit.clone() novalidate>
                <fieldset>
                    <legend>"Odběratel"</legend>
                    <div class="row">
                        <TextField
                            id="ico"
                            label="IČO"
                            value=form.ico
                            error=error_for(Field::Ico)
                            input_mode="numeric"
                        />
                        <div class="field-action">
                            <button
                                type="button"
                                class="secondary"
                                on:click=load_from_ares
                                disabled=move || ares_state.get() == AresState::Loading
                            >
                                {move || {
                                    if ares_state.get() == AresState::Loading {
                                        "Načítám…"
                                    } else {
                                        "Načíst z ARES"
                                    }
                                }}
                            </button>
                        </div>
                    </div>
                    {move || match ares_state.get() {
                        AresState::Loaded => {
                            Some(
                                view! {
                                    <p class="hint ok">
                                        "Údaje jsou načtené z ARES. Před uložením je můžete upravit."
                                    </p>
                                }
                                    .into_any(),
                            )
                        }
                        AresState::Failed(message) => {
                            Some(view! { <p class="hint error">{message}</p> }.into_any())
                        }
                        AresState::Idle | AresState::Loading => None,
                    }}
                    <TextField
                        id="name"
                        label="Název nebo jméno"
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
                    <TextField
                        id="dic"
                        label="DIČ"
                        value=form.dic
                        error=error_for(Field::Dic)
                        optional=true
                    />
                </fieldset>

                <div class="actions">
                    <button type="submit" disabled=move || save_state.get() == SaveState::Saving>
                        {move || {
                            if save_state.get() == SaveState::Saving { "Ukládám…" } else { "Uložit" }
                        }}
                    </button>
                    <A href="/odberatele" attr:class="link-button">
                        "Zpět na seznam"
                    </A>
                    {move || match save_state.get() {
                        SaveState::Failed(message) => {
                            Some(view! { <span class="status error">{message}</span> })
                        }
                        SaveState::Idle | SaveState::Saving => None,
                    }}
                </div>
            </form>
        }
    };

    view! {
        <h1>{if is_new { "Nový odběratel" } else { "Úprava odběratele" }}</h1>
        {move || match load_state.get() {
            LoadState::Loading => view! { <p class="muted">"Načítám odběratele…"</p> }.into_any(),
            LoadState::NotFound => {
                view! {
                    <p class="notice error">"Odběratel neexistuje, možná byl mezitím smazán."</p>
                    <p>
                        <A href="/odberatele">"Zpět na seznam odběratelů"</A>
                    </p>
                }
                    .into_any()
            }
            LoadState::Failed(message) => {
                view! { <p class="notice error">"Odběratele se nepodařilo načíst. " {message}</p> }
                    .into_any()
            }
            LoadState::Ready => form_view().into_any(),
        }}
    }
}
