//! Společné části stránek: textové pole s popiskem a chybou, sekce
//! formuláře, upozornění a tlačítka.

use eframe::egui::{
    self, Align, Color32, FontSelection, Response, RichText, Stroke, TextEdit, Ui, text::LayoutJob,
};

use backend::AppResult;

use crate::{services::Pending, theme};

/// Šířka běžného textového pole.
pub const FIELD_WIDTH: f32 = 320.0;
/// Šířka úzkého pole (PSČ, rok).
pub const NARROW_WIDTH: f32 = 120.0;

/// Textové pole s popiskem nad ním a chybou pod ním.
pub struct TextField<'a> {
    label: &'a str,
    width: f32,
    optional: bool,
    hint: &'a str,
    enabled: bool,
}

impl<'a> TextField<'a> {
    pub fn new(label: &'a str) -> Self {
        Self {
            label,
            width: FIELD_WIDTH,
            optional: false,
            hint: "",
            enabled: true,
        }
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    /// Za popiskem je „(nepovinné)“.
    pub fn optional(mut self) -> Self {
        self.optional = true;
        self
    }

    /// Šedý text v prázdném poli.
    pub fn hint(mut self, hint: &'a str) -> Self {
        self.hint = hint;
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn show(self, ui: &mut Ui, value: &mut String, error: Option<&str>) -> Response {
        ui.vertical(|ui| {
            ui.set_width(self.width);
            let label = field_label(ui, self.label, self.optional);
            let edit = TextEdit::singleline(value)
                .desired_width(self.width)
                .hint_text(self.hint);
            let response = ui
                .scope(|ui| {
                    if error.is_some() {
                        error_stroke(ui);
                    }
                    ui.add_enabled(self.enabled, edit)
                })
                .inner
                .labelled_by(label.id);
            field_error(ui, error);
            response
        })
        .inner
    }
}

/// Popisek pole. Vrací odpověď popisku, aby se na něj pole mohlo odkázat
/// (`labelled_by`, čtečky obrazovky a testy).
pub fn field_label(ui: &mut Ui, label: &str, optional: bool) -> Response {
    // Jeden popisek z více částí, aby se nevkládal řádek s výškou tlačítka.
    let mut job = LayoutJob::default();
    let style = ui.style().clone();
    RichText::new(label).family(theme::semibold()).append_to(
        &mut job,
        &style,
        FontSelection::Default,
        Align::LEFT,
    );
    if optional {
        RichText::new(" (nepovinné)").color(theme::MUTED).append_to(
            &mut job,
            &style,
            FontSelection::Default,
            Align::LEFT,
        );
    }
    ui.label(job)
}

/// Červený rámeček pole s chybou (platí pro prvky přidané do `ui`).
pub fn error_stroke(ui: &mut Ui) {
    let widgets = &mut ui.visuals_mut().widgets;
    widgets.inactive.bg_stroke = Stroke::new(1.5, theme::DANGER);
    widgets.hovered.bg_stroke = Stroke::new(1.5, theme::DANGER);
}

/// Chyba pod polem.
pub fn field_error(ui: &mut Ui, error: Option<&str>) {
    if let Some(error) = error {
        ui.label(RichText::new(error).color(theme::DANGER).small());
    }
}

/// Pomocný šedý text pod polem.
pub fn hint(ui: &mut Ui, text: impl Into<String>) {
    ui.label(RichText::new(text).color(theme::MUTED).small());
}

/// Sekce formuláře s nadpisem (obdoba `fieldset` a `legend`).
pub fn section<R>(ui: &mut Ui, title: &str, add_contents: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new()
        .fill(theme::SURFACE)
        .stroke(Stroke::new(1.0, theme::BORDER))
        .corner_radius(6)
        .inner_margin(16)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new(title)
                    .family(theme::bold())
                    .size(16.0)
                    .color(theme::ACCENT),
            );
            ui.add_space(4.0);
            add_contents(ui)
        })
        .inner
}

/// Žluté upozornění.
pub fn notice(ui: &mut Ui, add_contents: impl FnOnce(&mut Ui)) {
    boxed(ui, theme::NOTICE_BG, theme::NOTICE_BORDER, add_contents);
}

/// Červené upozornění na chybu.
pub fn error_notice(ui: &mut Ui, text: impl Into<String>) {
    let text = text.into();
    boxed(ui, theme::DANGER_BG, theme::DANGER, |ui| {
        ui.label(RichText::new(text).color(theme::DANGER));
    });
}

fn boxed(ui: &mut Ui, fill: Color32, stroke: Color32, add_contents: impl FnOnce(&mut Ui)) {
    egui::Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0, stroke))
        .corner_radius(4)
        .inner_margin(egui::Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add_contents(ui);
        });
    ui.add_space(8.0);
}

/// Hlavní tlačítko formuláře (vyplněné barvou zvýraznění).
pub fn primary_button(ui: &mut Ui, text: &str, enabled: bool) -> Response {
    let button = egui::Button::new(RichText::new(text).color(Color32::WHITE))
        .fill(if enabled { theme::ACCENT } else { theme::MUTED })
        .min_size(egui::vec2(100.0, 30.0));
    ui.add_enabled(enabled, button)
}

/// Zelená zpráva o úspěchu.
pub fn status_ok(ui: &mut Ui, text: impl Into<String>) {
    ui.label(RichText::new(text).color(theme::ACCENT));
}

/// Červená zpráva o chybě.
pub fn status_error(ui: &mut Ui, text: impl Into<String>) {
    ui.label(RichText::new(text).color(theme::DANGER));
}

/// Šedý text (načítání, prázdný seznam).
pub fn muted(ui: &mut Ui, text: impl Into<String>) {
    ui.label(RichText::new(text).color(theme::MUTED));
}

/// Odkaz: tlačítko bez rámečku (pro čtečky obrazovky i testy zůstává
/// tlačítkem). Při najetí myší se podtrhne a kurzor se změní na ruku, aby
/// bylo poznat, že na něj jde kliknout. Neaktivní odkaz je šedý a nereaguje.
pub fn link(ui: &mut Ui, text: impl Into<RichText>, color: Color32, enabled: bool) -> Response {
    let color = if enabled { color } else { theme::MUTED };
    let text = text.into().color(color);
    // Rozměry textu pro podtržení (text je uprostřed tlačítka).
    let text_size = egui::WidgetText::from(text.clone())
        .into_galley(
            ui,
            Some(egui::TextWrapMode::Extend),
            f32::INFINITY,
            egui::TextStyle::Button,
        )
        .size();
    let response = ui.add_enabled(enabled, egui::Button::new(text).frame(false));
    if response.hovered() {
        let center = response.rect.center();
        let x = egui::Rangef::new(center.x - text_size.x / 2.0, center.x + text_size.x / 2.0);
        let y = center.y + text_size.y / 2.0 - 2.0;
        ui.painter().hline(x, y, Stroke::new(1.0, color));
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Odkaz v barvě zvýraznění (akce v řádku tabulky, „Zpět na seznam“).
pub fn link_button(ui: &mut Ui, text: &str) -> Response {
    link(ui, text, theme::ACCENT, true)
}

/// Odkaz pro nebezpečnou akci (smazání). Neaktivní odkaz ukáže při najetí
/// myší vysvětlení `disabled_reason`.
pub fn danger_link(ui: &mut Ui, text: &str, disabled_reason: Option<&str>) -> Response {
    let response = link(ui, text, theme::DANGER, disabled_reason.is_none());
    match disabled_reason {
        Some(reason) => response.on_disabled_hover_text(reason),
        None => response,
    }
}

/// Akce v řádku tabulky (Upravit, PDF, Smazat) s dostatečnou mezerou mezi sebou.
/// Patří do posledního sloupce [`table`] a vyplní zbytek šířky: `Grid` kreslí
/// pruh řádku jen přes šířku sloupců, bez toho by končil u posledního odkazu
/// a ne na okraji rámečku.
pub fn row_actions<R>(ui: &mut Ui, add_contents: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal(|ui| {
        // Poslední sloupec `Grid` dostane jako volné místo zbytek šířky.
        ui.set_min_width(ui.available_width());
        ui.spacing_mut().item_spacing.x = 20.0;
        add_contents(ui)
    })
    .inner
}

/// Nadpis stránky s tlačítkem vpravo. Vrací odpověď tlačítka.
pub fn page_header(ui: &mut Ui, title: &str, button: &str) -> Response {
    ui.horizontal(|ui| {
        ui.heading(title);
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            primary_button(ui, button, true)
        })
        .inner
    })
    .inner
}

/// Potvrzovací dialog. Vrací `Some(true)` po potvrzení, `Some(false)` po
/// zrušení (i klávesou Esc nebo kliknutím mimo dialog) a `None`, dokud se
/// uživatel nerozhodl.
///
/// `id` musí být pro každý dialog jiné: najednou můžou být otevřené dva
/// (např. dotaz na přepsání PDF a dotaz při zavření okna s neuloženými
/// změnami). Se stejným id by egui oba dialogy považovalo za jeden
/// (sdílená paměť okna, varování o kolizi id).
pub fn confirm_dialog(
    ctx: &egui::Context,
    id: &str,
    question: &str,
    confirm: &str,
) -> Option<bool> {
    let mut answer = None;
    let modal = egui::Modal::new(egui::Id::unique(("confirm_dialog", id))).show(ctx, |ui| {
        ui.set_max_width(440.0);
        ui.label(question);
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            let button =
                egui::Button::new(RichText::new(confirm).color(Color32::WHITE)).fill(theme::DANGER);
            if ui.add(button).clicked() {
                answer = Some(true);
            }
            if ui.button("Zrušit").clicked() {
                answer = Some(false);
            }
        });
    });
    if answer.is_none() && modal.should_close() {
        answer = Some(false);
    }
    answer
}

/// Pole s datem: popisek, tlačítko s kalendářem a chyba pod ním. Tlačítko
/// má ve stromu přístupnosti jméno podle popisku a hodnotu vybrané datum.
pub fn date_field(
    ui: &mut Ui,
    label: &str,
    state: &mut crate::calendar::State,
    today: time::Date,
    error: Option<&str>,
) -> Response {
    ui.vertical(|ui| {
        let label = field_label(ui, label, false);
        let response = ui
            .scope(|ui| {
                if error.is_some() {
                    error_stroke(ui);
                }
                crate::calendar::date_picker(ui, state, today, false)
            })
            .inner;
        let value = state.value.map(shared::format::date).unwrap_or_default();
        ui.ctx()
            .accesskit_node_builder(response.id, |node| node.set_value(value));
        let response = response.labelled_by(label.id);
        field_error(ui, error);
        response
    })
    .inner
}

/// Upozornění v textu (např. nejspíš omylem zvolený rok).
pub fn warning(ui: &mut Ui, text: impl Into<String>) {
    ui.label(RichText::new(text).color(theme::WARNING));
}

/// Rozbalovací seznam s popiskem nad ním. Seznam má ve stromu přístupnosti
/// jméno podle popisku a hodnotu vybraný text.
pub fn combo_field(
    ui: &mut Ui,
    label: &str,
    id_salt: &str,
    selected_text: String,
    width: f32,
    error: Option<&str>,
    add_options: impl FnOnce(&mut Ui),
) -> Response {
    let label = field_label(ui, label, false);
    let response = ui
        .scope(|ui| {
            if error.is_some() {
                error_stroke(ui);
            }
            egui::ComboBox::from_id_salt(id_salt)
                .selected_text(selected_text.clone())
                .width(width)
                .show_ui(ui, add_options)
                .response
        })
        .inner;
    ui.ctx()
        .accesskit_node_builder(response.id, |node| node.set_value(selected_text));
    let response = response.labelled_by(label.id);
    field_error(ui, error);
    response
}

/// Buňka pevné šířky s textem zarovnaným doleva (záhlaví sloupců).
pub fn left_cell(ui: &mut Ui, width: f32, text: impl Into<egui::WidgetText>) {
    let height = ui.spacing().interact_size.y;
    ui.allocate_ui_with_layout(
        egui::vec2(width, height),
        egui::Layout::left_to_right(Align::Center),
        |ui| {
            ui.set_min_width(width);
            ui.label(text);
        },
    );
}

/// Buňka pevné šířky s textem zarovnaným doprava (částky v tabulkách).
/// Zarovnání doprava bez pevné šířky by v tabulce zabralo celou šířku.
pub fn right_cell(ui: &mut Ui, width: f32, text: impl Into<egui::WidgetText>) {
    let height = ui.spacing().interact_size.y;
    ui.allocate_ui_with_layout(
        egui::vec2(width, height),
        egui::Layout::right_to_left(Align::Center),
        |ui| {
            ui.set_min_width(width);
            ui.label(text);
        },
    );
}

/// Tabulka přehledu (faktury, odběratelé, řady) v rámečku přes celou šířku,
/// s pruhovanými řádky. Řádky (včetně záhlaví) přidá `add_rows`.
pub fn table<R>(
    ui: &mut Ui,
    id: &str,
    columns: usize,
    column_spacing: f32,
    add_rows: impl FnOnce(&mut Ui) -> R,
) -> R {
    egui::Frame::new()
        .fill(theme::SURFACE)
        .stroke(Stroke::new(1.0, theme::BORDER))
        .corner_radius(6)
        .inner_margin(12)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            egui::Grid::new(id)
                .striped(true)
                .num_columns(columns)
                .spacing([column_spacing, 8.0])
                .show(ui, add_rows)
                .inner
        })
        .inner
}

/// Záhlaví sloupce tabulky.
pub fn table_header(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).family(theme::semibold()));
}

/// Mazání záznamu ze seznamu: potvrzovací dialog a úloha na pozadí.
/// Co se stane po smazání (hlášky, nové načtení), řeší stránka.
pub struct Deletion<T> {
    /// Záznam, u kterého se čeká na potvrzení.
    confirm: Option<T>,
    /// Probíhající mazání: id záznamu a úloha.
    running: Option<(i64, Pending<()>)>,
}

impl<T> Default for Deletion<T> {
    fn default() -> Self {
        Self {
            confirm: None,
            running: None,
        }
    }
}

impl<T> Deletion<T> {
    /// Uživatel klikl na „Smazat“, zeptá se ho dialog.
    pub fn ask(&mut self, item: T) {
        self.confirm = Some(item);
    }

    /// Id záznamu, který se právě maže (řádek ukáže „Mažu…“).
    pub fn running_id(&self) -> Option<i64> {
        self.running.as_ref().map(|(id, _)| *id)
    }

    /// Potvrzovací dialog s otázkou `question`. Po potvrzení spustí `start`,
    /// který vrátí id záznamu a úlohu mazání. Vrací `true` po potvrzení.
    pub fn dialog_ui(
        &mut self,
        ctx: &egui::Context,
        question: impl FnOnce(&T) -> String,
        start: impl FnOnce(&T) -> (i64, Pending<()>),
    ) -> bool {
        let Some(item) = &self.confirm else {
            return false;
        };
        match confirm_dialog(ctx, "delete", &question(item), "Smazat") {
            Some(true) => {
                self.running = Some(start(item));
                self.confirm = None;
                true
            }
            Some(false) => {
                self.confirm = None;
                false
            }
            None => false,
        }
    }

    /// Výsledek dokončeného mazání: id záznamu a výsledek.
    pub fn poll(&mut self) -> Option<(i64, AppResult<()>)> {
        let (id, pending) = self.running.as_mut()?;
        let result = pending.poll()?;
        let id = *id;
        self.running = None;
        Some((id, result))
    }
}
