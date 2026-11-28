//! Přehled faktur s filtrem podle číselné řady.

use backend::{AppError, Conflict, invoices, number_series};
use eframe::egui::{self, RichText, Ui};
use shared::{InvoiceSummary, NumberSeries, format};

use crate::{
    app::Route,
    messages::error_message,
    pdf::PdfExport,
    services::{Pending, Services},
    theme,
    widgets::{self, Deletion},
};

enum ListState {
    Loading(Pending<Vec<InvoiceSummary>>),
    Loaded(Vec<InvoiceSummary>),
    Failed(String),
}

enum SeriesState {
    Loading(Pending<Vec<NumberSeries>>),
    Loaded(Vec<NumberSeries>),
    /// Chybu ukáže i načtení faktur, filtr se jen neukáže.
    Failed,
}

/// Šířka sloupce s částkou.
const TOTAL_WIDTH: f32 = 120.0;

/// Co se má s fakturou v tabulce udělat.
enum RowAction {
    Open(i64),
    Pdf(i64),
    Delete(InvoiceSummary),
}

pub struct InvoicesPage {
    series: SeriesState,
    list: ListState,
    /// Vybraná číselná řada, `None` = všechny.
    filter: Option<i64>,
    deletion: Deletion<InvoiceSummary>,
    action_error: Option<String>,
    pdf: PdfExport,
}

impl InvoicesPage {
    pub fn new(services: &Services, ctx: &egui::Context) -> Self {
        let db = services.db.clone();
        let series = services.spawn(ctx, async move { Ok(number_series::list(&db).await?) });
        Self {
            series: SeriesState::Loading(series),
            list: ListState::Loading(load(services, ctx, None)),
            filter: None,
            deletion: Deletion::default(),
            action_error: None,
            pdf: PdfExport::default(),
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, services: &Services) -> Option<Route> {
        self.poll(ui.ctx(), services);
        let mut navigate = None;

        if widgets::page_header(ui, "Faktury", "Nová faktura").clicked() {
            navigate = Some(Route::NewInvoice);
        }
        ui.add_space(12.0);

        if matches!(&self.series, SeriesState::Loaded(list) if list.is_empty()) {
            widgets::notice(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        "Zatím není založená žádná číselná řada. Bez ní nejde vystavit fakturu.",
                    );
                    if widgets::link_button(ui, "Založit řadu").clicked() {
                        navigate = Some(Route::NumberSeries);
                    }
                });
            });
        }
        self.filter_ui(ui, services);
        if let Some(message) = &self.action_error {
            widgets::error_notice(ui, message.as_str());
        }
        self.pdf.status_ui(ui);

        let mut action = None;
        match &self.list {
            ListState::Loading(_) => widgets::muted(ui, "Načítám faktury…"),
            ListState::Failed(message) => {
                widgets::error_notice(ui, format!("Faktury se nepodařilo načíst. {message}"));
            }
            ListState::Loaded(list) if list.is_empty() => {
                widgets::muted(
                    ui,
                    if self.filter.is_some() {
                        "V této řadě zatím nejsou žádné faktury."
                    } else {
                        "Zatím tu nejsou žádné faktury."
                    },
                );
            }
            ListState::Loaded(list) => {
                action = invoice_table(ui, list, self.deletion.running_id(), self.pdf.is_busy());
            }
        }
        match action {
            Some(RowAction::Open(id)) => navigate = Some(Route::EditInvoice(id)),
            Some(RowAction::Pdf(id)) => {
                self.action_error = None;
                self.pdf.start(ui.ctx(), services, id);
            }
            Some(RowAction::Delete(invoice)) => self.deletion.ask(invoice),
            None => {}
        }

        let ctx = ui.ctx();
        let confirmed = self.deletion.dialog_ui(
            ctx,
            |invoice| {
                format!(
                    "Opravdu smazat fakturu {}? Její číslo se uvolní pro další fakturu.",
                    invoice.number
                )
            },
            |invoice| {
                let (id, db) = (invoice.id, services.db.clone());
                (
                    id,
                    services.spawn(ctx, async move { invoices::delete(&db, id).await }),
                )
            },
        );
        if confirmed {
            self.action_error = None;
        }
        navigate
    }

    fn filter_ui(&mut self, ui: &mut Ui, services: &Services) {
        let SeriesState::Loaded(all) = &self.series else {
            return;
        };
        if all.is_empty() {
            return;
        }
        let selected_text = |filter: Option<i64>| match filter {
            None => "Všechny řady".to_owned(),
            Some(id) => all
                .iter()
                .find(|series| series.id == id)
                .map(|series| format!("Řada {}", series.year))
                .unwrap_or_default(),
        };
        let before = self.filter;
        ui.horizontal(|ui| {
            let label = ui.label(RichText::new("Číselná řada").family(theme::semibold()));
            egui::ComboBox::from_id_salt("series_filter")
                .selected_text(selected_text(self.filter))
                .width(160.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.filter, None, "Všechny řady");
                    for series in all {
                        ui.selectable_value(
                            &mut self.filter,
                            Some(series.id),
                            format!("Řada {}", series.year),
                        );
                    }
                })
                .response
                .labelled_by(label.id);
        });
        ui.add_space(8.0);
        if self.filter != before {
            self.action_error = None;
            // Starší úloha se zahodí, její výsledek už nikoho nezajímá.
            self.list = ListState::Loading(load(services, ui.ctx(), self.filter));
        }
    }

    fn poll(&mut self, ctx: &egui::Context, services: &Services) {
        if let SeriesState::Loading(pending) = &mut self.series
            && let Some(result) = pending.poll()
        {
            self.series = match result {
                Ok(list) => SeriesState::Loaded(list),
                Err(_) => SeriesState::Failed,
            };
        }

        if let ListState::Loading(pending) = &mut self.list
            && let Some(result) = pending.poll()
        {
            self.list = match result {
                Ok(list) => ListState::Loaded(list),
                Err(err) => ListState::Failed(error_message(&err)),
            };
        }

        if let Some((_, result)) = self.deletion.poll() {
            match result {
                Ok(()) => {}
                Err(AppError::Conflict(Conflict::NotLastInvoice)) => {
                    self.action_error = Some(
                        "Fakturu nejde smazat. Smazat jde jen poslední fakturu v číselné řadě."
                            .to_owned(),
                    );
                }
                Err(AppError::NotFound(_)) => {
                    self.action_error =
                        Some("Faktura už neexistuje, možná byla mezitím smazána.".to_owned());
                }
                Err(err) => {
                    self.action_error =
                        Some(format!("Smazání se nepovedlo. {}", error_message(&err)));
                }
            }
            // Po smazání (i neúspěšném) se přehled načte znovu, změní se
            // i to, kterou fakturu jde smazat.
            self.list = ListState::Loading(load(services, ctx, self.filter));
        }

        self.pdf.update(ctx, services);
    }
}

fn load(
    services: &Services,
    ctx: &egui::Context,
    filter: Option<i64>,
) -> Pending<Vec<InvoiceSummary>> {
    let db = services.db.clone();
    services.spawn(ctx, async move { invoices::list(&db, filter).await })
}

/// Tabulka faktur. Vrací akci, kterou uživatel vybral.
fn invoice_table(
    ui: &mut Ui,
    list: &[InvoiceSummary],
    deleting: Option<i64>,
    pdf_busy: bool,
) -> Option<RowAction> {
    let mut action = None;
    widgets::table(ui, "invoices", 6, 20.0, |ui| {
        for header in ["Číslo", "Odběratel", "Vystaveno", "Splatnost"] {
            widgets::table_header(ui, header);
        }
        widgets::right_cell(
            ui,
            TOTAL_WIDTH,
            RichText::new("Celkem").family(theme::semibold()),
        );
        ui.label("");
        ui.end_row();

        for invoice in list {
            if widgets::link_button(ui, &invoice.number.to_string()).clicked() {
                action = Some(RowAction::Open(invoice.id));
            }
            ui.label(&invoice.customer_name);
            ui.label(format::date(invoice.issue_date));
            ui.label(format::date(invoice.due_date));
            widgets::right_cell(
                ui,
                TOTAL_WIDTH,
                format::money_with_currency(invoice.total_with_vat, invoice.currency),
            );
            widgets::row_actions(ui, |ui| {
                if widgets::link_button(ui, "Upravit").clicked() {
                    action = Some(RowAction::Open(invoice.id));
                }
                let pdf = widgets::link(ui, "PDF", theme::ACCENT, !pdf_busy)
                    .on_hover_text(format!("Uložit fakturu {} jako PDF", invoice.number));
                if pdf.clicked() {
                    action = Some(RowAction::Pdf(invoice.id));
                }
                let reason = if !invoice.deletable {
                    Some("Smazat jde jen poslední fakturu v číselné řadě.")
                } else if deleting == Some(invoice.id) {
                    Some("Mažu…")
                } else {
                    None
                };
                if widgets::danger_link(ui, "Smazat", reason).clicked() {
                    action = Some(RowAction::Delete(invoice.clone()));
                }
            });
            ui.end_row();
        }
    });
    action
}
