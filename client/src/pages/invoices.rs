//! Přehled faktur s filtrem podle číselné řady.

use leptos::{prelude::*, task::spawn_local};
use leptos_router::components::A;
use shared::{InvoiceSummary, NumberSeries, format};

use crate::api::{self, ApiError};

#[derive(Clone)]
enum ListState {
    Loading,
    Loaded(Vec<InvoiceSummary>),
    Failed(String),
}

#[derive(Clone)]
enum SeriesState {
    Loading,
    Loaded(Vec<NumberSeries>),
    Failed,
}

/// Přehled faktur.
#[component]
pub fn InvoiceList() -> impl IntoView {
    let series = RwSignal::new(SeriesState::Loading);
    let list = RwSignal::new(ListState::Loading);
    // Vybraná číselná řada, `None` = všechny.
    let filter = RwSignal::new(None::<i64>);
    // Chyba posledního mazání.
    let action_error = RwSignal::new(None::<String>);
    // Pořadí posledního požadavku, aby starší odpověď nepřepsala novější filtr.
    let request = StoredValue::new(0_u64);

    spawn_local(async move {
        match api::list_series().await {
            Ok(loaded) => series.set(SeriesState::Loaded(loaded)),
            // Chybu ukáže i načtení faktur, filtr se jen neukáže.
            Err(_) => series.set(SeriesState::Failed),
        }
    });

    let reload = move || {
        let filter = filter.get_untracked();
        request.update_value(|n| *n += 1);
        let this_request = request.get_value();
        spawn_local(async move {
            let result = api::list_invoices(filter).await;
            if request.get_value() != this_request {
                return;
            }
            match result {
                Ok(invoices) => list.set(ListState::Loaded(invoices)),
                Err(err) => list.set(ListState::Failed(err.to_string())),
            }
        });
    };
    reload();

    let on_filter = move |ev| {
        filter.set(event_target_value(&ev).parse::<i64>().ok());
        action_error.set(None);
        reload();
    };

    let delete = move |invoice: InvoiceSummary| {
        let question = format!(
            "Opravdu smazat fakturu {}? Její číslo se uvolní pro další fakturu.",
            invoice.number
        );
        if !window().confirm_with_message(&question).unwrap_or(false) {
            return;
        }
        action_error.set(None);
        spawn_local(async move {
            match api::delete_invoice(invoice.id).await {
                Ok(()) => reload(),
                Err(ApiError::Status(409)) => {
                    action_error.set(Some(
                        "Fakturu nejde smazat. Smazat jde jen poslední fakturu v číselné řadě."
                            .to_string(),
                    ));
                    reload();
                }
                Err(ApiError::Status(404)) => {
                    action_error.set(Some(
                        "Faktura už neexistuje, možná byla smazána jinde.".to_string(),
                    ));
                    reload();
                }
                Err(err) => action_error.set(Some(format!("Smazání se nepovedlo. {err}"))),
            }
        });
    };

    let filter_view = move || {
        let SeriesState::Loaded(all) = series.get() else {
            return None;
        };
        if all.is_empty() {
            return None;
        }
        Some(view! {
            <div class="filter">
                <label for="series-filter">"Číselná řada"</label>
                <select id="series-filter" on:change=on_filter>
                    <option value="" prop:selected=move || filter.get().is_none()>
                        "Všechny řady"
                    </option>
                    {all
                        .into_iter()
                        .map(|s| {
                            view! {
                                <option
                                    value=s.id.to_string()
                                    prop:selected=move || filter.get() == Some(s.id)
                                >
                                    {format!("Řada {}", s.year)}
                                </option>
                            }
                        })
                        .collect_view()}
                </select>
            </div>
        })
    };

    let no_series = move || matches!(series.get(), SeriesState::Loaded(s) if s.is_empty());

    let table = move |invoices: Vec<InvoiceSummary>| {
        view! {
            <div class="table-scroll">
            <table class="list">
                <thead>
                    <tr>
                        <th>"Číslo"</th>
                        <th>"Odběratel"</th>
                        <th>"Vystaveno"</th>
                        <th>"Splatnost"</th>
                        <th class="num">"Celkem"</th>
                        <th class="actions-col">
                            <span class="visually-hidden">"Akce"</span>
                        </th>
                    </tr>
                </thead>
                <tbody>
                    {invoices
                        .into_iter()
                        .map(|invoice| {
                            let href = format!("/faktury/{}", invoice.id);
                            let deletable = invoice.deletable;
                            let for_delete = invoice.clone();
                            view! {
                                <tr>
                                    <td>
                                        <A href=href.clone()>{invoice.number.to_string()}</A>
                                    </td>
                                    <td>{invoice.customer_name.clone()}</td>
                                    <td>{format::date(invoice.issue_date)}</td>
                                    <td>{format::date(invoice.due_date)}</td>
                                    <td class="num">
                                        {format::money_with_currency(
                                            invoice.total_with_vat,
                                            invoice.currency,
                                        )}
                                    </td>
                                    <td class="actions-col">
                                        <A href=href attr:class="link-button">
                                            "Upravit"
                                        </A>
                                        <a
                                            class="link-button"
                                            href=api::invoice_pdf_url(invoice.id)
                                            download=""
                                            rel="external"
                                            title=format!("Stáhnout fakturu {} jako PDF", invoice.number)
                                        >
                                            "PDF"
                                        </a>
                                        <button
                                            type="button"
                                            class="link-button danger"
                                            disabled=!deletable
                                            title=(!deletable)
                                                .then_some(
                                                    "Smazat jde jen poslední fakturu v číselné řadě.",
                                                )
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
            </div>
        }
    };

    view! {
        <div class="page-header">
            <h1>"Faktury"</h1>
            <A href="/faktury/nova" attr:class="button">
                "Nová faktura"
            </A>
        </div>
        <Show when=no_series>
            <p class="notice">
                "Zatím není založená žádná číselná řada. Bez ní nejde vystavit fakturu. "
                <A href="/ciselne-rady">"Založit řadu"</A>
            </p>
        </Show>
        {filter_view}
        {move || action_error.get().map(|message| view! { <p class="notice error">{message}</p> })}
        {move || match list.get() {
            ListState::Loading => view! { <p class="muted">"Načítám faktury…"</p> }.into_any(),
            ListState::Failed(message) => {
                view! { <p class="notice error">"Faktury se nepodařilo načíst. " {message}</p> }
                    .into_any()
            }
            ListState::Loaded(invoices) if invoices.is_empty() => {
                let text = if filter.get_untracked().is_some() {
                    "V této řadě zatím nejsou žádné faktury."
                } else {
                    "Zatím tu nejsou žádné faktury."
                };
                view! { <p class="muted">{text}</p> }.into_any()
            }
            ListState::Loaded(invoices) => table(invoices).into_any(),
        }}
    }
}
