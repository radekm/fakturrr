//! Výběr data: tlačítko s vybraným datem, po kliknutí se otevře kalendář.

use eframe::egui::{self, RichText};
use time::{Date, Duration, Month};

use crate::theme;

/// První a poslední rok, který jde vybrat.
pub const MIN_YEAR: i32 = 2010;
pub const MAX_YEAR: i32 = 2200;

/// Index měsíce (`rok * 12 + měsíc - 1`) prvního a posledního měsíce, který jde zobrazit.
const MIN_MONTH_INDEX: i32 = MIN_YEAR * 12;
const MAX_MONTH_INDEX: i32 = MAX_YEAR * 12 + 11;

const MONTH_NAMES: [&str; 12] = [
    "leden",
    "únor",
    "březen",
    "duben",
    "květen",
    "červen",
    "červenec",
    "srpen",
    "září",
    "říjen",
    "listopad",
    "prosinec",
];
pub const WEEKDAY_NAMES: [&str; 7] = ["Po", "Út", "St", "Čt", "Pá", "So", "Ne"];

/// Velikost jednoho dne v kalendáři.
const CELL: egui::Vec2 = egui::vec2(36.0, 26.0);

/// Jde datum vybrat?
pub fn is_selectable(date: Date) -> bool {
    (MIN_YEAR..=MAX_YEAR).contains(&date.year())
}

fn month_index(date: Date) -> i32 {
    date.year() * 12 + i32::from(u8::from(date.month())) - 1
}

/// Pondělí v týdnu data `date` (`None` jen na úplném začátku rozsahu crate `time`).
pub fn monday_of(date: Date) -> Option<Date> {
    date.checked_sub(Duration::days(i64::from(
        date.weekday().number_days_from_monday(),
    )))
}

pub struct State {
    pub value: Option<Date>,
    /// Měsíc zobrazený v kalendáři (vždy v rozsahu `MIN_YEAR`–`MAX_YEAR`).
    view: i32,
}

impl Default for State {
    fn default() -> Self {
        State {
            value: None,
            view: MIN_MONTH_INDEX,
        }
    }
}

impl State {
    pub fn new(value: Option<Date>) -> State {
        State {
            value,
            ..State::default()
        }
    }

    /// Rok a měsíc zobrazený v kalendáři.
    pub fn view(&self) -> (i32, Month) {
        let month = u8::try_from(self.view.rem_euclid(12) + 1).unwrap_or(1);
        // `month` je 1–12, převod se vždy povede.
        (
            self.view.div_euclid(12),
            Month::try_from(month).unwrap_or(Month::January),
        )
    }

    fn show_month_index(&mut self, index: i32) {
        self.view = index.clamp(MIN_MONTH_INDEX, MAX_MONTH_INDEX);
    }

    /// Zobrazí měsíc data `date` (nebo nejbližší měsíc, který jde zobrazit).
    pub fn show_month_of(&mut self, date: Date) {
        self.show_month_index(month_index(date));
    }

    /// Posune zobrazený měsíc o `delta` měsíců, ale ne za první ani poslední měsíc.
    pub fn move_month(&mut self, delta: i32) {
        self.show_month_index(self.view.saturating_add(delta));
    }

    /// První den zobrazeného měsíce.
    fn first_day(&self) -> Option<Date> {
        let (year, month) = self.view();
        Date::from_calendar_date(year, month, 1).ok()
    }
}

/// Text na tlačítku: datum česky (`23. 10. 2026`).
fn button_text(value: Option<Date>) -> String {
    value.map_or_else(|| "Vyberte datum".to_owned(), shared::format::date)
}

/// Ukáže výběr data. Vrací `true`, když uživatel vybral datum. `open` kalendář
/// rovnou otevře (pro snímky obrazovky).
pub fn date_picker(
    ui: &mut egui::Ui,
    state: &mut State,
    today: Date,
    open: bool,
) -> egui::Response {
    let button =
        ui.add(egui::Button::new(button_text(state.value)).min_size(egui::vec2(130.0, 0.0)));
    if button.clicked() || open {
        state.show_month_of(state.value.unwrap_or(today));
    }

    let command = if open {
        Some(egui::SetOpenCommand::Bool(true))
    } else {
        button.clicked().then_some(egui::SetOpenCommand::Toggle)
    };
    let mut changed = false;
    egui::Popup::from_response(&button)
        .open_memory(command)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            changed = calendar(ui, state, today);
            if changed {
                ui.close();
            }
        });
    let mut button = button;
    if changed {
        button.mark_changed();
    }
    button
}

/// Kalendář jednoho měsíce. Vrací `true`, když uživatel vybral datum.
fn calendar(ui: &mut egui::Ui, state: &mut State, today: Date) -> bool {
    // Záhlaví: předchozí měsíc, název měsíce, další měsíc.
    ui.horizontal(|ui| {
        if ui
            .add_enabled(state.view > MIN_MONTH_INDEX, egui::Button::new("<"))
            .on_hover_text("Předchozí měsíc")
            .clicked()
        {
            state.move_month(-1);
        }
        let (year, month) = state.view();
        let name = MONTH_NAMES[usize::from(u8::from(month)) - 1];
        ui.add_sized(
            [CELL.x * 7.0 - 2.0 * 36.0, CELL.y],
            egui::Label::new(RichText::new(format!("{name} {year}")).family(theme::bold())),
        );
        if ui
            .add_enabled(state.view < MAX_MONTH_INDEX, egui::Button::new(">"))
            .on_hover_text("Další měsíc")
            .clicked()
        {
            state.move_month(1);
        }
    });

    let Some(start) = state.first_day().and_then(monday_of) else {
        return false;
    };
    let (_, view_month) = state.view();
    let mut picked = false;
    egui::Grid::new("calendar")
        .spacing([2.0, 2.0])
        .min_col_width(CELL.x)
        .show(ui, |ui| {
            for name in WEEKDAY_NAMES {
                ui.add_sized(CELL, egui::Label::new(RichText::new(name).weak()));
            }
            ui.end_row();
            // Šest týdnů od pondělí v týdnu prvního dne měsíce.
            for index in 0..42 {
                let Some(date) = start.checked_add(Duration::days(index)) else {
                    break;
                };
                let mut label = RichText::new(date.day().to_string());
                if date == today {
                    label = label.family(theme::bold());
                }
                if !is_selectable(date) {
                    // Mimo roky, které jde vybrat: místo tlačítka šedý text.
                    ui.add_sized(CELL, egui::Label::new(label.weak()));
                } else {
                    if date.month() != view_month {
                        label = label.weak();
                    }
                    let selected = state.value == Some(date);
                    let button = egui::Button::new(label).selected(selected);
                    if ui.add_sized(CELL, button).clicked() {
                        state.value = Some(date);
                        picked = true;
                    }
                }
                if index % 7 == 6 {
                    ui.end_row();
                }
            }
        });
    picked
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::date;

    fn view_of(state: &State) -> (i32, u8) {
        let (year, month) = state.view();
        (year, u8::from(month))
    }

    #[test]
    fn move_month() {
        let mut state = State::default();
        state.show_month_of(date!(2026 - 12 - 05));
        state.move_month(1);
        assert_eq!(view_of(&state), (2027, 1));
        state.move_month(-2);
        assert_eq!(view_of(&state), (2026, 11));
    }

    #[test]
    fn the_calendar_stays_within_2010_2200() {
        let mut state = State::default();
        state.show_month_of(date!(2010 - 02 - 01));
        state.move_month(-1);
        state.move_month(-1);
        state.move_month(-1000);
        state.move_month(i32::MIN);
        assert_eq!(view_of(&state), (2010, 1));

        state.show_month_of(date!(2200 - 11 - 01));
        state.move_month(1);
        state.move_month(1);
        state.move_month(i32::MAX);
        assert_eq!(view_of(&state), (2200, 12));

        // Datum mimo rozsah (např. špatně nastavené hodiny) ukáže nejbližší měsíc.
        state.show_month_of(date!(1970 - 06 - 01));
        assert_eq!(view_of(&state), (2010, 1));
        state.show_month_of(Date::MAX);
        assert_eq!(view_of(&state), (2200, 12));
        state.show_month_of(Date::MIN);
        assert_eq!(view_of(&state), (2010, 1));

        assert!(is_selectable(date!(2010 - 01 - 01)));
        assert!(is_selectable(date!(2200 - 12 - 31)));
        assert!(!is_selectable(date!(2009 - 12 - 31)));
        assert!(!is_selectable(date!(2201 - 01 - 01)));
    }

    #[test]
    fn monday() {
        assert_eq!(
            monday_of(date!(2026 - 11 - 25)),
            Some(date!(2026 - 11 - 23))
        );
        assert_eq!(
            monday_of(date!(2026 - 11 - 23)),
            Some(date!(2026 - 11 - 23))
        );
        assert_eq!(
            monday_of(date!(2026 - 11 - 29)),
            Some(date!(2026 - 11 - 23))
        );
        // Kalendář ledna 2026 začíná pondělím 29. prosince 2025.
        let mut state = State::default();
        state.show_month_of(date!(2026 - 01 - 14));
        assert_eq!(
            state.first_day().and_then(monday_of),
            Some(date!(2025 - 12 - 29))
        );
    }

    #[test]
    fn button_text_is_czech() {
        assert_eq!(button_text(None), "Vyberte datum");
        assert_eq!(button_text(Some(date!(2026 - 10 - 23))), "23. 10. 2026");
    }
}
