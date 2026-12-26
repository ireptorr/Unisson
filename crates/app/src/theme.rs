//! Couleurs, polices et style commun.
//!
//! L'abricot appartient à la musique, le lagon aux gens. Rien d'autre n'est coloré.

use std::sync::Arc;

use eframe::egui::{self, Color32, FontData, FontDefinitions, FontFamily, FontId, Stroke, Theme};

pub const GROUND: Color32 = Color32::from_rgb(26, 21, 31);
pub const PANEL: Color32 = Color32::from_rgb(35, 27, 41);
pub const RAISED: Color32 = Color32::from_rgb(49, 40, 55);
pub const LINE: Color32 = Color32::from_rgb(61, 52, 67);
pub const TEXT: Color32 = Color32::from_rgb(244, 237, 228);
pub const SOFT: Color32 = Color32::from_rgb(182, 172, 188);
pub const MUSIC: Color32 = Color32::from_rgb(247, 178, 103);
pub const ON_MUSIC: Color32 = Color32::from_rgb(42, 27, 10);
pub const PEOPLE: Color32 = Color32::from_rgb(127, 209, 216);
pub const DANGER: Color32 = Color32::from_rgb(255, 142, 134);

/// Durée d'un changement au survol : perçu comme immédiat, sans être sec.
pub const QUICK: f32 = 0.11;

const STRONG: &str = "strong";
const TITLE: &str = "title";
const ICONS: &str = "icons";

pub const fn body(size: f32) -> FontId {
    FontId::proportional(size)
}

pub fn strong(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(STRONG.into()))
}

pub fn title(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(TITLE.into()))
}

pub fn icon(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(ICONS.into()))
}

fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let fallbacks = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let mut family = |family: FontFamily, files: &[(&str, &'static [u8])]| {
        for (name, bytes) in files {
            fonts.font_data.insert((*name).to_owned(), Arc::new(FontData::from_static(bytes)));
        }
        let names = files.iter().map(|(name, _)| (*name).to_owned()).chain(fallbacks.iter().cloned()).collect();
        fonts.families.insert(family, names);
    };
    family(
        FontFamily::Proportional,
        &[
            ("body", include_bytes!("../assets/fonts/InstrumentSans-Regular-latin.ttf")),
            ("body-ext", include_bytes!("../assets/fonts/InstrumentSans-Regular-latin-ext.ttf")),
        ],
    );
    family(
        FontFamily::Name(STRONG.into()),
        &[
            ("strong", include_bytes!("../assets/fonts/InstrumentSans-SemiBold-latin.ttf")),
            ("strong-ext", include_bytes!("../assets/fonts/InstrumentSans-SemiBold-latin-ext.ttf")),
        ],
    );
    family(
        FontFamily::Name(TITLE.into()),
        &[
            ("title", include_bytes!("../assets/fonts/Bricolage-Bold-latin.ttf")),
            ("title-ext", include_bytes!("../assets/fonts/Bricolage-Bold-latin-ext.ttf")),
        ],
    );
    family(FontFamily::Name(ICONS.into()), &[("icons", include_bytes!("../assets/fonts/Lucide.ttf"))]);
    fonts
}

pub fn install(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
    ctx.set_theme(Theme::Dark);
    ctx.global_style_mut(|style| {
        use egui::TextStyle::{Body, Button, Heading, Monospace, Small};
        style.text_styles =
            [(Body, body(14.5)), (Button, strong(14.0)), (Heading, title(28.0)), (Small, body(12.5)), (Monospace, strong(14.0))].into();
        style.spacing.item_spacing = egui::vec2(10.0, 8.0);
        style.spacing.menu_margin = egui::Margin::same(6);
        style.spacing.scroll = egui::style::ScrollStyle::floating();
        style.interaction.selectable_labels = false;
        style.interaction.tooltip_delay = 0.45;
        style.url_in_tooltip = false;

        let visuals = &mut style.visuals;
        visuals.panel_fill = GROUND;
        visuals.window_fill = RAISED;
        visuals.window_stroke = Stroke::new(1.0, LINE);
        visuals.window_corner_radius = 16.into();
        visuals.menu_corner_radius = 12.into();
        visuals.window_shadow = egui::Shadow { offset: [0, 12], blur: 40, spread: 0, color: Color32::from_black_alpha(130) };
        visuals.popup_shadow = egui::Shadow { offset: [0, 8], blur: 24, spread: 0, color: Color32::from_black_alpha(110) };
        visuals.extreme_bg_color = PANEL;
        visuals.selection.bg_fill = PEOPLE.gamma_multiply(0.35);
        visuals.selection.stroke = Stroke::new(1.0, TEXT);
        visuals.text_cursor.stroke = Stroke::new(2.0, PEOPLE);
        visuals.override_text_color = Some(TEXT);
        visuals.weak_text_color = Some(SOFT);
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
    });
}

/// Mélange en espace gamma : assez juste entre deux teintes proches.
pub fn mix(from: Color32, to: Color32, amount: f32) -> Color32 {
    from.lerp_to_gamma(to, amount.clamp(0.0, 1.0))
}
