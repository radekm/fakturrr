//! Stránka „Číselné řady“: seznam řad, založení, úprava a smazání.

use backend::{AppError, Conflict, number_series};
use eframe::egui::{self, Align, Layout, RichText, Ui};
use shared::{
    Field, InvoiceNumber, NumberSeries, NumberSeriesInput, ValidationErrors,
    series::{MAX_YEAR, MIN_YEAR},
};

use crate::{
    form_state::{FormState, field_message, validation_errors},
    messages::error_message,
    services::{Pending, Services},
    theme,
    widgets::{self, Deletion, NARROW_WIDTH, TextField},
};

/// Rok, který se předvyplní u nové řady: letošní, a když už existuje, nejbližší volný další.
fn suggested_year(existing: &[NumberSeries], current: i32) -> i32 {
    (current..=MAX_YEAR)
        .find(|year| !existing.iter().any(|s| s.year == *year))
        .unwrap_or(current)
        .clamp(MIN_YEAR, MAX_YEAR)
}

enum ListState {
    Loading(Pending<Vec<NumberSeries>>),
    Loaded(Vec<NumberSeries>),
    Failed(String),
}

enum SaveState {
    Idle,
    Saving(Pending<NumberSeries>),
    Failed(String),
}

/// Otevřený formulář nové řady nebo úpravy existující.
struct Editor {
    /// `None` = nová řada.
    current: Option<NumberSeries>,
    year: String,
    start_from: String,
    /// Sleduje dvojici (rok, „začít od“), viz [`Editor::values`].
    state: FormState<(String, String)>,
    save: SaveState,
}

impl Editor {
    fn input(&self) -> Result<NumberSeriesInput, ValidationErrors> {
        NumberSeriesInput::from_form(&self.year, &self.start_from)
    }

    /// Číslo, které dostane příští faktura podle hodnot ve formuláři.
    fn preview(&self) -> Option<InvoiceNumber> {
        let input = self.input().ok()?;
        Some(match &self.current {
            Some(series) if series.year == input.year => series.next_number_with(input.start_from),
            _ => InvoiceNumber::new(input.year, input.start_from),
        })
    }

    fn values(&self) -> (String, String) {
        (self.year.clone(), self.start_from.clone())
    }

    fn is_saving(&self) -> bool {
        matches!(self.save, SaveState::Saving(_))
    }

    fn year_locked(&self) -> bool {
        self.current
            .as_ref()
            .is_some_and(NumberSeries::has_invoices)
    }
}

pub struct NumberSeriesPage {
    list: ListState,
    editor: Option<Editor>,
    /// Formulář, který se má otevřít místo rozepsaného s neuloženými změnami.
    /// Čeká na potvrzení, že se změny zahodí (vnitřní `None` = nová řada).
    switch_to: Option<Option<NumberSeries>>,
    deletion: Deletion<NumberSeries>,
    action_error: Option<String>,
}

impl NumberSeriesPage {
    pub fn new(services: &Services, ctx: &egui::Context) -> Self {
        Self {
            list: ListState::Loading(load(services, ctx)),
            editor: None,
            switch_to: None,
            deletion: Deletion::default(),
            action_error: None,
        }
    }

    /// Otevřený formulář řady má změněné hodnoty.
    pub fn has_unsaved_changes(&self) -> bool {
        self.editor
            .as_ref()
            .is_some_and(|editor| editor.state.is_changed(&editor.values()))
    }

    /// Ukládá se řada? Do konce ukládání aplikace nedovolí odejít.
    pub fn is_saving(&self) -> bool {
        self.editor.as_ref().is_some_and(Editor::is_saving)
    }

    pub fn ui(&mut self, ui: &mut Ui, services: &Services) {
        self.poll(ui.ctx(), services);

        ui.horizontal(|ui| {
            ui.heading("Číselné řady");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let enabled = matches!(self.list, ListState::Loaded(_)) && !self.is_saving();
                if widgets::primary_button(ui, "Založit řadu", enabled).clicked() {
                    self.request_editor(None, services);
                }
            });
        });
        ui.add_space(4.0);
        widgets::muted(
            ui,
            "Faktury se číslují v řadách po letech, číslo má tvar rr-xxx (např. 26-001). \
             Řadu pro nový rok založte ručně. V lednu tak můžete ještě vystavit fakturu do řady minulého roku.",
        );
        ui.add_space(12.0);
        if let Some(message) = &self.action_error {
            widgets::error_notice(ui, message.as_str());
        }

        if self.editor.is_some() {
            self.editor_ui(ui, services);
            ui.add_space(12.0);
        }

        let mut edit = None;
        match &self.list {
            ListState::Loading(_) => widgets::muted(ui, "Načítám řady…"),
            ListState::Failed(message) => {
                widgets::error_notice(ui, format!("Řady se nepodařilo načíst. {message}"));
            }
            ListState::Loaded(list) if list.is_empty() => widgets::notice(ui, |ui| {
                ui.label("Zatím není založená žádná řada. Bez ní nejde vystavit fakturu.");
            }),
            ListState::Loaded(list) => {
                let (to_edit, to_delete) =
                    series_table(ui, list, self.deletion.running_id(), !self.is_saving());
                edit = to_edit;
                if let Some(series) = to_delete {
                    self.deletion.ask(series);
                }
            }
        }
        if let Some(series) = edit {
            self.request_editor(Some(series), services);
        }

        let ctx = ui.ctx();
        if let Some(target) = self.switch_to {
            let answer = widgets::confirm_dialog(
                ctx,
                "series_switch",
                "Rozepsaná řada má neuložené změny. Opravdu je zahodit?",
                "Zahodit změny",
            );
            match answer {
                Some(true) => {
                    self.switch_to = None;
                    self.open_editor(target, services);
                }
                Some(false) => self.switch_to = None,
                None => {}
            }
        }

        let confirmed = self.deletion.dialog_ui(
            ctx,
            |series| format!("Opravdu smazat číselnou řadu pro rok {}?", series.year),
            |series| {
                let (id, db) = (series.id, services.db.clone());
                (
                    id,
                    services.spawn(ctx, async move { number_series::delete(&db, id).await }),
                )
            },
        );
        if confirmed {
            self.action_error = None;
        }
    }

    fn poll(&mut self, ctx: &egui::Context, services: &Services) {
        if let ListState::Loading(pending) = &mut self.list
            && let Some(result) = pending.poll()
        {
            self.list = match result {
                Ok(list) => ListState::Loaded(list),
                Err(err) => ListState::Failed(error_message(&err)),
            };
        }

        if let Some(editor) = &mut self.editor
            && let SaveState::Saving(pending) = &mut editor.save
            && let Some(result) = pending.poll()
        {
            match result {
                Ok(_) => {
                    self.editor = None;
                    self.list = ListState::Loading(load(services, ctx));
                }
                Err(err) => {
                    editor
                        .state
                        .failed(&editor.values(), validation_errors(&err));
                    let message = match &err {
                        AppError::NotFound(_) => {
                            "Řada mezitím zmizela, možná byla smazána.".to_owned()
                        }
                        _ => error_message(&err),
                    };
                    editor.save = SaveState::Failed(format!("Uložení selhalo. {message}"));
                }
            }
        }

        if let Some((id, result)) = self.deletion.poll() {
            match result {
                Ok(()) => {
                    if self
                        .editor
                        .as_ref()
                        .and_then(|editor| editor.current.as_ref())
                        .is_some_and(|series| series.id == id)
                    {
                        self.editor = None;
                    }
                    self.list = ListState::Loading(load(services, ctx));
                }
                Err(AppError::Conflict(Conflict::SeriesInUse)) => {
                    self.action_error =
                        Some("Řadu nejde smazat, protože už obsahuje faktury.".to_owned());
                }
                Err(err) => {
                    self.action_error =
                        Some(format!("Smazání se nepovedlo. {}", error_message(&err)));
                }
            }
        }
    }

    /// Otevře formulář řady. Rozepsaný formulář s neuloženými změnami se
    /// nejdřív zeptá, jestli je zahodit.
    fn request_editor(&mut self, current: Option<NumberSeries>, services: &Services) {
        if self.is_saving() {
            return;
        }
        if self.has_unsaved_changes() {
            self.switch_to = Some(current);
        } else {
            self.open_editor(current, services);
        }
    }

    fn open_editor(&mut self, current: Option<NumberSeries>, services: &Services) {
        let existing = match &self.list {
            ListState::Loaded(list) => list.as_slice(),
            _ => &[],
        };
        let (year, start_from) = match &current {
            Some(series) => (series.year.to_string(), series.start_from.to_string()),
            None => (
                suggested_year(existing, services.today().year()).to_string(),
                "1".to_owned(),
            ),
        };
        self.action_error = None;
        self.editor = Some(Editor {
            current,
            state: FormState::new((year.clone(), start_from.clone())),
            year,
            start_from,
            save: SaveState::Idle,
        });
    }

    fn editor_ui(&mut self, ui: &mut Ui, services: &Services) {
        let Some(editor) = &mut self.editor else {
            return;
        };
        // Po úpravě zmizí hlášky z nepovedeného uložení.
        if editor.state.forget_stale(&editor.values())
            && matches!(editor.save, SaveState::Failed(_))
        {
            editor.save = SaveState::Idle;
        }
        let errors = editor.state.errors(|| editor.input().err());
        let error = |field: Field| field_message(errors.as_ref(), field);
        let title = match &editor.current {
            Some(series) => format!("Řada {}", series.year),
            None => "Nová řada".to_owned(),
        };
        let locked = editor.year_locked();

        let mut close = false;
        let mut submit = false;
        widgets::section(ui, &title, |ui| {
            ui.horizontal_top(|ui| {
                TextField::new("Rok")
                    .width(NARROW_WIDTH)
                    .enabled(!locked)
                    .show(ui, &mut editor.year, error(Field::Year));
                TextField::new("Začít od").width(NARROW_WIDTH).show(
                    ui,
                    &mut editor.start_from,
                    error(Field::StartFrom),
                );
            });
            if locked {
                widgets::hint(ui, "Rok nejde změnit, řada už obsahuje faktury.");
            }
            widgets::hint(
                ui,
                "„Začít od“ se hodí při přechodu z jiného programu. Pokud už v řadě jsou faktury, \
                 další číslo bude vždy aspoň o jedno vyšší než nejvyšší použité.",
            );
            if let Some(number) = editor.preview() {
                ui.label(
                    RichText::new(format!("Další faktura dostane číslo {number}."))
                        .family(theme::semibold()),
                );
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let saving = editor.is_saving();
                let text = if saving { "Ukládám…" } else { "Uložit" };
                if widgets::primary_button(ui, text, !saving).clicked() {
                    submit = true;
                }
                if widgets::link(ui, "Zrušit", theme::ACCENT, !saving).clicked() {
                    close = true;
                }
                if let SaveState::Failed(message) = &editor.save {
                    widgets::status_error(ui, message.as_str());
                }
            });
        });

        if submit {
            editor.state.submit();
            match editor.input() {
                Err(_) => {
                    editor.state.failed(&editor.values(), None);
                    editor.save = SaveState::Failed(
                        "Formulář obsahuje chyby, opravte prosím označená pole.".to_owned(),
                    );
                }
                Ok(input) => {
                    let db = services.db.clone();
                    let id = editor.current.as_ref().map(|series| series.id);
                    editor.save = SaveState::Saving(services.spawn(ui.ctx(), async move {
                        match id {
                            Some(id) => number_series::update(&db, id, input).await,
                            None => number_series::create(&db, input).await,
                        }
                    }));
                }
            }
        }
        if close {
            self.editor = None;
        }
    }
}

fn load(services: &Services, ctx: &egui::Context) -> Pending<Vec<NumberSeries>> {
    let db = services.db.clone();
    services.spawn(ctx, async move { Ok(number_series::list(&db).await?) })
}

/// Tabulka řad. Vrací řadu k úpravě a řadu ke smazání.
fn series_table(
    ui: &mut Ui,
    list: &[NumberSeries],
    deleting: Option<i64>,
    can_edit: bool,
) -> (Option<NumberSeries>, Option<NumberSeries>) {
    let mut edit = None;
    let mut delete = None;
    widgets::table(ui, "number_series", 5, 24.0, |ui| {
        for header in ["Rok", "Začít od", "Faktur", "Další číslo", ""] {
            widgets::table_header(ui, header);
        }
        ui.end_row();

        for series in list {
            ui.label(series.year.to_string());
            ui.label(series.start_from.to_string());
            ui.label(series.invoice_count.to_string());
            ui.label(series.next_number.to_string());
            widgets::row_actions(ui, |ui| {
                if widgets::link(ui, "Upravit", theme::ACCENT, can_edit).clicked() {
                    edit = Some(*series);
                }
                let reason = if series.has_invoices() {
                    Some("Řadu s fakturami nejde smazat.")
                } else if deleting == Some(series.id) {
                    Some("Mažu…")
                } else {
                    None
                };
                if widgets::danger_link(ui, "Smazat", reason).clicked() {
                    delete = Some(*series);
                }
            });
            ui.end_row();
        }
    });
    (edit, delete)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn series(year: i32) -> NumberSeries {
        NumberSeries {
            id: i64::from(year),
            year,
            start_from: 1,
            invoice_count: 0,
            last_seq: None,
            next_number: InvoiceNumber::new(year, 1),
        }
    }

    #[test]
    fn suggests_first_free_year() {
        assert_eq!(suggested_year(&[], 2026), 2026);
        assert_eq!(suggested_year(&[series(2026)], 2026), 2027);
        assert_eq!(suggested_year(&[series(2026), series(2027)], 2026), 2028);
        assert_eq!(suggested_year(&[series(2025)], 2026), 2026);
        // Hodiny mimo povolený rozsah.
        assert_eq!(suggested_year(&[], 1999), 2000);
        assert_eq!(suggested_year(&[], 2150), 2099);
    }
}
