//! Vzhled: písmo Fira Sans (stejné jako v PDF), světlé barvy převzaté
//! z webové verze a velikosti textu.

use std::sync::Arc;

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextStyle,
};

pub const BG: Color32 = Color32::from_rgb(0xf7, 0xf6, 0xf2);
pub const SURFACE: Color32 = Color32::WHITE;
pub const TEXT: Color32 = Color32::from_rgb(0x1d, 0x1d, 0x1b);
pub const MUTED: Color32 = Color32::from_rgb(0x6b, 0x6b, 0x66);
pub const ACCENT: Color32 = Color32::from_rgb(0x1f, 0x5f, 0x4a);
pub const BORDER: Color32 = Color32::from_rgb(0xdd, 0xda, 0xd2);
/// Rámeček polí a zaškrtávacích políček, výraznější než `BORDER`.
pub const BORDER_STRONG: Color32 = Color32::from_rgb(0xbf, 0xbb, 0xb0);
pub const DANGER: Color32 = Color32::from_rgb(0xa3, 0x26, 0x1b);
pub const DANGER_BG: Color32 = Color32::from_rgb(0xfb, 0xec, 0xeb);
pub const NOTICE_BG: Color32 = Color32::from_rgb(0xff, 0xf6, 0xdc);
/// Text upozornění (tmavě žlutá, čitelná na bílé).
pub const WARNING: Color32 = Color32::from_rgb(0x8a, 0x5a, 0x00);
pub const NOTICE_BORDER: Color32 = Color32::from_rgb(0xe8, 0xd2, 0x8f);

const SEMIBOLD: &str = "semibold";
const BOLD: &str = "bold";

/// Rodina písma pro tučný text.
pub fn bold() -> FontFamily {
    FontFamily::Name(BOLD.into())
}

/// Rodina písma pro polotučný text (popisky, záhlaví tabulek).
pub fn semibold() -> FontFamily {
    FontFamily::Name(SEMIBOLD.into())
}

/// Nastaví písma a vzhled. Volá se jednou při startu (i v testech).
pub fn setup(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
    ctx.set_theme(egui::Theme::Light);
    ctx.all_styles_mut(style);
}

fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    for (name, bytes) in [
        ("FiraSans-Regular", backend::fonts::REGULAR),
        ("FiraSans-SemiBold", backend::fonts::SEMIBOLD),
        ("FiraSans-Bold", backend::fonts::BOLD),
    ] {
        fonts
            .font_data
            .insert(name.to_owned(), Arc::new(FontData::from_static(bytes)));
    }

    // Výchozí písma egui zůstávají jako záloha pro znaky, které Fira Sans nemá.
    let fallback = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let family = |primary: &str| {
        std::iter::once(primary.to_owned())
            .chain(fallback.iter().cloned())
            .collect::<Vec<_>>()
    };
    fonts
        .families
        .insert(FontFamily::Proportional, family("FiraSans-Regular"));
    fonts
        .families
        .insert(semibold(), family("FiraSans-SemiBold"));
    fonts.families.insert(bold(), family("FiraSans-Bold"));
    fonts
}

fn style(style: &mut egui::Style) {
    style.text_styles = [
        (TextStyle::Heading, FontId::new(24.0, bold())),
        (TextStyle::Body, FontId::new(15.0, FontFamily::Proportional)),
        (
            TextStyle::Button,
            FontId::new(15.0, FontFamily::Proportional),
        ),
        (
            TextStyle::Small,
            FontId::new(12.5, FontFamily::Proportional),
        ),
        (
            TextStyle::Monospace,
            FontId::new(14.0, FontFamily::Monospace),
        ),
    ]
    .into();
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(10.0, 4.0);
    style.spacing.interact_size.y = 26.0;

    let visuals = &mut style.visuals;
    visuals.panel_fill = BG;
    visuals.window_fill = SURFACE;
    visuals.extreme_bg_color = SURFACE;
    visuals.faint_bg_color = Color32::from_rgb(0xfb, 0xfa, 0xf7);
    visuals.override_text_color = None;
    visuals.hyperlink_color = ACCENT;
    visuals.selection.bg_fill = Color32::from_rgb(0xcf, 0xe3, 0xdb);
    visuals.selection.stroke = Stroke::new(1.0, ACCENT);
    visuals.window_stroke = Stroke::new(1.0, BORDER);

    let radius = CornerRadius::same(4);
    for widget in [
        &mut visuals.widgets.noninteractive,
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
        &mut visuals.widgets.open,
    ] {
        widget.corner_radius = radius;
    }
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER_STRONG);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT);
    visuals.widgets.inactive.weak_bg_fill = SURFACE;
    visuals.widgets.inactive.bg_fill = SURFACE;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, ACCENT);
    visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(0xf0, 0xf5, 0xf2);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, TEXT);
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, ACCENT);
    visuals.widgets.active.weak_bg_fill = Color32::from_rgb(0xe1, 0xec, 0xe7);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, TEXT);
}
