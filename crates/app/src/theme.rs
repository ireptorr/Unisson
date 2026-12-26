//! Couleurs, polices et style commun.
//!
//! L'accent appartient à la musique, le lagon aux gens. Le reste prend la teinte de la pochette en cours.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use eframe::egui::{self, Color32, FontData, FontDefinitions, FontFamily, FontId, Stroke, Theme};
use unisson_core::Accent;

pub const GROUND: Color32 = Color32::from_rgb(15, 12, 18);
pub const PANEL: Color32 = Color32::from_rgb(25, 20, 29);
pub const RAISED: Color32 = Color32::from_rgb(43, 36, 49);
/// Encart creusé dans une colonne.
pub const WELL: Color32 = Color32::from_rgb(18, 14, 21);
/// Menus et boîtes, au-dessus de tout le reste.
pub const MENU: Color32 = Color32::from_rgb(38, 31, 44);
pub const LINE: Color32 = Color32::from_rgb(60, 51, 67);
pub const TEXT: Color32 = Color32::from_rgb(247, 242, 236);
pub const SOFT: Color32 = Color32::from_rgb(180, 170, 187);
const APRICOT: Color32 = Color32::from_rgb(247, 178, 103);
/// Encre posée sur l'accent, toujours clair.
pub const ON_MUSIC: Color32 = Color32::from_rgb(28, 18, 10);
pub const PEOPLE: Color32 = Color32::from_rgb(127, 209, 216);
pub const DANGER: Color32 = Color32::from_rgb(255, 142, 134);

/// Choix de l'utilisateur, lus par tout ce qui se dessine.
static ACCENT: AtomicU32 = AtomicU32::new(0);
static CALM: AtomicBool = AtomicBool::new(false);

/// Couleur d'accent, celle de la musique.
pub fn music() -> Color32 {
    match ACCENT.load(Ordering::Relaxed) {
        0 => APRICOT,
        packed => {
            let [_, r, g, b] = packed.to_be_bytes();
            Color32::from_rgb(r, g, b)
        }
    }
}

/// Vrai si l'utilisateur ne veut pas d'animations.
pub fn calm() -> bool {
    CALM.load(Ordering::Relaxed)
}

/// Durée d'un changement au survol : perçu comme immédiat, sans être sec.
pub fn quick() -> f32 {
    if calm() { 0.0 } else { 0.11 }
}

pub const ACCENTS: [(Accent, &str); 6] = [
    (Accent::Apricot, "Abricot"),
    (Accent::Rose, "Rose"),
    (Accent::Mint, "Menthe"),
    (Accent::Sky, "Ciel"),
    (Accent::Violet, "Violet"),
    (Accent::Cover, "Pochette"),
];

pub fn accent_color(accent: Accent, tone: Option<Color32>) -> Color32 {
    match accent {
        Accent::Apricot => APRICOT,
        Accent::Rose => Color32::from_rgb(255, 146, 170),
        Accent::Mint => Color32::from_rgb(120, 224, 164),
        Accent::Sky => Color32::from_rgb(128, 196, 255),
        Accent::Violet => Color32::from_rgb(196, 166, 255),
        Accent::Cover => tone.map_or(APRICOT, bright),
    }
}

/// La même teinte, assez claire pour porter une encre sombre et se lire sur le fond.
fn bright(tone: Color32) -> Color32 {
    let parts = [tone.r(), tone.g(), tone.b()].map(f32::from);
    let most = parts.into_iter().fold(1.0, f32::max);
    let vivid = parts.map(|part| part / most * 235.0);
    let light = 0.3 * vivid[0] + 0.59 * vivid[1] + 0.11 * vivid[2];
    let lift = ((165.0 - light) / (255.0 - light)).clamp(0.0, 1.0);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let [r, g, b] = vivid.map(|part| (part + (255.0 - part) * lift).round() as u8);
    Color32::from_rgb(r, g, b)
}

pub fn choose(accent: Color32, calm: bool) {
    ACCENT.store(u32::from_be_bytes([1, accent.r(), accent.g(), accent.b()]), Ordering::Relaxed);
    CALM.store(calm, Ordering::Relaxed);
}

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
        style.spacing.scroll = egui::style::ScrollStyle { bar_width: 9.0, floating_width: 3.0, ..egui::style::ScrollStyle::floating() };
        style.interaction.selectable_labels = false;
        style.interaction.tooltip_delay = 0.45;
        style.url_in_tooltip = false;

        let visuals = &mut style.visuals;
        visuals.panel_fill = GROUND;
        visuals.window_fill = MENU;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn l_accent_tire_d_une_pochette_reste_lisible() {
        for tone in [Color32::from_rgb(10, 12, 60), Color32::from_rgb(200, 30, 40), Color32::from_rgb(90, 90, 90), Color32::BLACK] {
            let accent = bright(tone);
            let light = 0.3 * f32::from(accent.r()) + 0.59 * f32::from(accent.g()) + 0.11 * f32::from(accent.b());
            assert!(light > 160.0, "{tone:?} donne {accent:?}");
        }
    }
}
