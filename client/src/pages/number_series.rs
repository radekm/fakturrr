//! Stránka „Číselné řady“: seznam řad, založení, úprava a smazání.

use leptos::{ev::SubmitEvent, prelude::*, task::spawn_local};
use shared::{
    Field, InvoiceNumber, NumberSeries, NumberSeriesInput, ValidationErrors,
    series::{MAX_YEAR, MIN_YEAR},
};

use crate::{
    api::{self, ApiError},
    form::{TextField, error_text},
};

#[derive(Clone)]
enum ListState {
    Loading,
    Loaded(Vec<NumberSeries>),
    Failed(String),
}

/// Co se právě edituje: nová řada (`None`), nebo existující.
#[derive(Clone, Copy, PartialEq)]
struct Editing(Option<NumberSeries>);

#[derive(Clone, PartialEq)]
enum SaveState {
    Idle,
    Saving,
    Failed(String),
}

/// Rok, který se předvyplní u nové řady: letošní, a když už existuje, nejbližší volný další.
fn suggested_year(existing: &[NumberSeries]) -> i32 {
    let current = time::OffsetDateTime::now_utc().year();
    (current..=MAX_YEAR)
        .find(|year| !existing.iter().any(|s| s.year == *year))
        .unwrap_or(current)
        .max(MIN_YEAR)
}

/// Číselné řady faktur.
#[component]
pub fn NumberSeriesPage() -> impl IntoView {
    let list = RwSignal::new(ListState::Loading);
    // Chyba posledního mazání.
    let action_error = RwSignal::new(None::<String>);
    // Otevřený formulář (nová řada nebo úprava), `None` = zavřený.
    let editing = RwSignal::new(None::<Editing>);
    let year = RwSignal::new(String::new());
    let start_from = RwSignal::new(String::new());
    let submitted = RwSignal::new(false);
    let server_errors = RwSignal::new(None::<ValidationErrors>);
    let save_state = RwSignal::new(SaveState::Idle);

    let reload = move || {
        spawn_local(async move {
            match api::list_series().await {
                Ok(series) => list.set(ListState::Loaded(series)),
                Err(err) => list.set(ListState::Failed(err.to_string())),
            }
        })
    };
    reload();

    let open_editor = move |series: Option<NumberSeries>| {
        let existing = match list.get_untracked() {
            ListState::Loaded(series) => series,
            _ => Vec::new(),
        };
        match series {
            Some(s) => {
                year.set(s.year.to_string());
                start_from.set(s.start_from.to_string());
            }
            None => {
                year.set(suggested_year(&existing).to_string());
                start_from.set("1".to_string());
            }
        }
        submitted.set(false);
        server_errors.set(None);
        save_state.set(SaveState::Idle);
        action_error.set(None);
        editing.set(Some(Editing(series)));
    };

    let input = Memo::new(move |_| NumberSeriesInput::from_form(&year.get(), &start_from.get()));
    let errors = Memo::new(move |_| {
        submitted
            .get()
            .then(|| input.get().err())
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

    // Číslo, které dostane příští faktura podle hodnot ve formuláři.
    let preview = Memo::new(move |_| {
        let input = input.get().ok()?;
        Some(match editing.get()? {
            Editing(Some(series)) if series.year == input.year => {
                series.next_number_with(input.start_from)
            }
            _ => InvoiceNumber::new(input.year, input.start_from),
        })
    });

    let year_locked = Signal::derive(
        move || matches!(editing.get(), Some(Editing(Some(series))) if series.has_invoices()),
    );

    let on_submit = move |ev: SubmitEvent| {
        ev.prevent_default();
        submitted.set(true);
        server_errors.set(None);

        let Ok(data) = input.get_untracked() else {
            save_state.set(SaveState::Failed(
                "Formulář obsahuje chyby, opravte prosím označená pole.".to_string(),
            ));
            return;
        };
        let Some(Editing(current)) = editing.get_untracked() else {
            return;
        };

        save_state.set(SaveState::Saving);
        spawn_local(async move {
            let result = match current {
                Some(series) => api::update_series(series.id, &data).await,
                None => api::create_series(&data).await,
            };
            match result {
                Ok(_) => {
                    editing.set(None);
                    save_state.set(SaveState::Idle);
                    reload();
                }
                Err(err) => {
                    let message = match &err {
                        ApiError::Validation(errors) => {
                            server_errors.set(Some(errors.clone()));
                            err.to_string()
                        }
                        ApiError::Status(409) => {
                            "Rok nejde změnit, protože řada už obsahuje faktury.".to_string()
                        }
                        ApiError::Status(404) => {
                            "Řada mezitím zmizela, možná byla smazána.".to_string()
                        }
                        _ => err.to_string(),
                    };
                    save_state.set(SaveState::Failed(format!("Uložení selhalo. {message}")));
                }
            }
        });
    };

    let delete = move |series: NumberSeries| {
        let question = format!("Opravdu smazat číselnou řadu pro rok {}?", series.year);
        if !window().confirm_with_message(&question).unwrap_or(false) {
            return;
        }
        action_error.set(None);
        spawn_local(async move {
            match api::delete_series(series.id).await {
                Ok(()) => {
                    if matches!(editing.get_untracked(), Some(Editing(Some(s))) if s.id == series.id)
                    {
                        editing.set(None);
                    }
                    reload();
                }
                Err(ApiError::Status(409)) => action_error.set(Some(
                    "Řadu nejde smazat, protože už obsahuje faktury.".to_string(),
                )),
                Err(err) => action_error.set(Some(format!("Smazání se nepovedlo. {err}"))),
            }
        });
    };

    let editor = move || {
        let Editing(current) = editing.get()?;
        let title = match current {
            Some(series) => format!("Řada {}", series.year),
            None => "Nová řada".to_string(),
        };
        Some(view! {
            <form class="form panel" on:submit=on_submit novalidate>
                <fieldset>
                    <legend>{title}</legend>
                    <div class="row">
                        <TextField
                            id="year"
                            label="Rok"
                            value=year
                            error=error_for(Field::Year)
                            input_mode="numeric"
                            disabled=year_locked
                        />
                        <TextField
                            id="start_from"
                            label="Začít od"
                            value=start_from
                            error=error_for(Field::StartFrom)
                            input_mode="numeric"
                        />
                    </div>
                    <Show when=move || year_locked.get()>
                        <p class="hint">"Rok nejde změnit, řada už obsahuje faktury."</p>
                    </Show>
                    <p class="hint">
                        "„Začít od“ se hodí při přechodu z jiného programu. Pokud už v řadě jsou faktury, "
                        "další číslo bude vždy aspoň o jedno vyšší než nejvyšší použité."
                    </p>
                    <p class="preview">
                        {move || match preview.get() {
                            Some(number) => format!("Další faktura dostane číslo {number}."),
                            None => "\u{00a0}".to_string(),
                        }}
                    </p>
                </fieldset>
                <div class="actions">
                    <button type="submit" disabled=move || save_state.get() == SaveState::Saving>
                        {move || {
                            if save_state.get() == SaveState::Saving { "Ukládám…" } else { "Uložit" }
                        }}
                    </button>
                    <button type="button" class="link-button" on:click=move |_| editing.set(None)>
                        "Zrušit"
                    </button>
                    {move || match save_state.get() {
                        SaveState::Failed(message) => {
                            Some(view! { <span class="status error">{message}</span> })
                        }
                        _ => None,
                    }}
                </div>
            </form>
        })
    };

    let table = move |series: Vec<NumberSeries>| {
        view! {
            <table class="list">
                <thead>
                    <tr>
                        <th>"Rok"</th>
                        <th class="num">"Začít od"</th>
                        <th class="num">"Faktur"</th>
                        <th>"Další číslo"</th>
                        <th class="actions-col">
                            <span class="visually-hidden">"Akce"</span>
                        </th>
                    </tr>
                </thead>
                <tbody>
                    {series
                        .into_iter()
                        .map(|s| {
                            let locked = s.has_invoices();
                            view! {
                                <tr>
                                    <td>{s.year}</td>
                                    <td class="num">{s.start_from}</td>
                                    <td class="num">{s.invoice_count}</td>
                                    <td>{format!("další: {}", s.next_number)}</td>
                                    <td class="actions-col">
                                        <button
                                            type="button"
                                            class="link-button"
                                            on:click=move |_| open_editor(Some(s))
                                        >
                                            "Upravit"
                                        </button>
                                        <button
                                            type="button"
                                            class="link-button danger"
                                            disabled=locked
                                            title=locked
                                                .then_some("Řadu s fakturami nejde smazat.")
                                            on:click=move |_| delete(s)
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
    };

    view! {
        <div class="page-header">
            <h1>"Číselné řady"</h1>
            <button
                type="button"
                on:click=move |_| open_editor(None)
                disabled=move || !matches!(list.get(), ListState::Loaded(_))
            >
                "Založit řadu"
            </button>
        </div>
        <p class="muted intro">
            "Faktury se číslují v řadách po letech, číslo má tvar rr-xxx (např. 26-001). "
            "Řadu pro nový rok založte ručně. V lednu tak můžete ještě vystavit fakturu do řady minulého roku."
        </p>
        {move || action_error.get().map(|message| view! { <p class="notice error">{message}</p> })}
        {editor}
        {move || match list.get() {
            ListState::Loading => view! { <p class="muted">"Načítám řady…"</p> }.into_any(),
            ListState::Failed(message) => {
                view! { <p class="notice error">"Řady se nepodařilo načíst. " {message}</p> }
                    .into_any()
            }
            ListState::Loaded(series) if series.is_empty() => {
                view! {
                    <p class="notice">
                        "Zatím není založená žádná řada. Bez ní nejde vystavit fakturu."
                    </p>
                }
                    .into_any()
            }
            ListState::Loaded(series) => table(series).into_any(),
        }}
    }
}
