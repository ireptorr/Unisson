//! Cartes, leurs menus, et en-têtes de page.

use std::sync::Arc;

use eframe::egui::{self, Color32, CursorIcon, Id, Popup, Rect, Response, Role, Sense, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use unisson_core::Command;
use unisson_core::model::{Card, Kind};

use crate::cx::Cx;
use crate::dialogs::Dialog;
use crate::icons;
use crate::pages::Route;
use crate::pictures::Size;
use crate::theme::{GROUND, MUSIC, ON_MUSIC, QUICK, SOFT, TEXT, body, mix, strong, title};
use crate::tracks::link;
use crate::widgets::{self, menu, menu_item, menu_separator, paint_icon};

const CARD: f32 = 140.0;
const CARD_TEXT: f32 = 54.0;
const GAP: f32 = 18.0;

pub fn play_card(cx: &Cx, card: &Card) {
    cx.send(Command::PlayAll { tracks: Arc::from([]), context: Some(card.uri.clone()) });
}

pub fn card_menu(ui: &mut Ui, cx: &mut Cx, card: &Card) {
    if menu_item(ui, icons::PLAY_FILLED, "Lire", false) {
        play_card(cx, card);
    }
    if !matches!(card.kind, Kind::Show | Kind::Book) && menu_item(ui, icons::SHUFFLE, "Lire dans le désordre", false) {
        cx.send(Command::PlayShuffled { tracks: Arc::from([]), context: Some(card.uri.clone()) });
    }
    menu_separator(ui);
    let saved = cx.shelf.find(&card.uri).is_some();
    let (add, remove) = match card.kind {
        Kind::Artist | Kind::Show => ("Suivre", "Ne plus suivre"),
        _ => ("Ajouter à la bibliothèque", "Retirer de la bibliothèque"),
    };
    if menu_item(ui, if saved { icons::TRASH_2 } else { icons::CIRCLE_CHECK }, if saved { remove } else { add }, false) {
        let command = Command::Save { uri: card.uri.clone(), name: card.name.clone(), saved: !saved };
        if saved && card.kind == Kind::Playlist {
            cx.open(Dialog::forget_playlist(card, command));
        } else {
            cx.send(command);
        }
    }
    if menu_item(ui, icons::LINK, "Copier le lien", false) {
        cx.copy(ui.ctx(), &link(&card.uri), "Lien copié.");
    }
}

pub fn card_route(card: &Card) -> Route {
    let id = card.id.clone();
    match card.kind {
        Kind::Playlist => Route::Playlist(id),
        Kind::Album => Route::Album(id),
        Kind::Artist => Route::Artist(id),
        Kind::Show => Route::Show(id),
        Kind::Book => Route::Book(id),
    }
}

pub fn picture(ui: &Ui, cx: &mut Cx, rect: Rect, card: &Card, size: Size, radius: f32) {
    if card.kind == Kind::Artist {
        widgets::portrait(ui, cx, rect, card.image.as_deref(), &card.name, size);
    } else {
        widgets::cover(ui, cx, rect, card.image.as_deref(), size, radius);
    }
}

fn round_play(ui: &Ui, rect: Rect, id: Id, label: &str, shown: f32) -> Response {
    let response = ui.interact(rect, id, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
    let shown = if response.has_focus() { 1.0 } else { shown };
    if shown > 0.0 {
        let hover = ui.ctx().animate_bool_with_time(id.with("survol"), response.hovered(), QUICK);
        let center = rect.center() + vec2(0.0, 6.0 * (1.0 - shown));
        ui.painter().circle_filled(center, 20.0 + hover, mix(MUSIC, Color32::WHITE, 0.25 * hover).gamma_multiply(shown));
        paint_icon(ui, center, icons::PLAY_FILLED, 17.0, ON_MUSIC.gamma_multiply(shown));
        widgets::focus_ring(ui, &response, rect, 21);
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

fn card(ui: &mut Ui, cx: &mut Cx, rect: Rect, id: Id, card: &Card) {
    let art = Rect::from_min_size(rect.min, vec2(rect.width(), rect.width()));
    let open = ui.interact(rect, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    open.widget_info(|| WidgetInfo::labeled(Role::Button, true, &card.name));
    let hover = ui.ctx().animate_bool_with_time(id.with("survol"), open.contains_pointer(), QUICK);
    picture(ui, cx, art, card, Size::Medium, 12.0);
    if hover > 0.0 {
        let radius = if card.kind == Kind::Artist { art.width() / 2.0 } else { 12.0 };
        ui.painter().rect_filled(art, radius, Color32::from_white_alpha(18).gamma_multiply(hover));
    }
    widgets::focus_ring(ui, &open, art, 12);
    let centered = card.kind == Kind::Artist;
    let text = |top: f32, words: &str, font, color| {
        let galley = widgets::line(ui, words, font, color, rect.width());
        let x = if centered { rect.center().x - galley.size().x / 2.0 } else { rect.left() };
        ui.painter().galley(pos2(x, top), galley, color);
    };
    text(art.bottom() + 9.0, &card.name, strong(14.0), TEXT);
    text(art.bottom() + 29.0, &card.detail, body(13.0), SOFT);
    let button = Rect::from_center_size(art.right_bottom() - vec2(28.0, 28.0), vec2(42.0, 42.0));
    if round_play(ui, button, id.with("lire"), &format!("Lire {}", card.name), hover).clicked() {
        play_card(cx, card);
    } else if open.clicked() {
        cx.go(card_route(card));
    }
    menu(Popup::context_menu(&open), |ui| card_menu(ui, cx, card));
}

/// Grille de cartes. `one_row` : une seule rangée, autant de cartes que la largeur en tient.
pub fn cards(ui: &mut Ui, cx: &mut Cx, salt: &str, list: &[Card], one_row: bool) {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let columns = (((ui.available_width() + GAP) / (CARD + GAP)) as usize).max(2);
    #[allow(clippy::cast_precision_loss)]
    let width = ((ui.available_width() + GAP) / columns as f32 - GAP).floor();
    let id = ui.scope_id().with(salt);
    let list = if one_row { &list[..list.len().min(columns)] } else { list };
    let spacing = if one_row { 0.0 } else { GAP };
    widgets::visible_rows(ui, list.len().div_ceil(columns), width + CARD_TEXT + spacing, |ui, line, rect| {
        for (column, item) in list.iter().skip(line * columns).take(columns).enumerate() {
            #[allow(clippy::cast_precision_loss)]
            let left = rect.left() + (width + GAP) * column as f32;
            card(
                ui,
                cx,
                Rect::from_min_size(pos2(left, rect.top()), vec2(width, width + CARD_TEXT)),
                id.with(line * columns + column),
                item,
            );
        }
    });
}

/// Pochette, titre et boutons en haut d'une page, sur un halo de la couleur de la pochette.
pub fn page_head(
    ui: &mut Ui,
    cx: &mut Cx,
    card: &Card,
    kind: &str,
    meta: impl FnOnce(&mut Ui, &mut Cx),
    actions: impl FnOnce(&mut Ui, &mut Cx),
) {
    const ART: f32 = 184.0;
    let (_, rect) = ui.allocate_space(vec2(ui.available_width(), ART + 14.0));
    let tone =
        card.image.as_deref().and_then(|url| cx.pictures.get(ui.ctx(), cx.core, url, Size::Medium)).map(|shown| (shown.tone, shown.alpha));
    if let Some((tone, alpha)) = tone {
        let halo = Rect::from_min_max(pos2(ui.clip_rect().left(), rect.top() - 40.0), pos2(ui.clip_rect().right(), rect.bottom() + 60.0));
        let top = mix(GROUND, tone, 0.34 * alpha);
        ui.painter().add(egui::Shape::gradient_rect(halo, egui::Direction::TopDown, [top, GROUND]));
    }
    let art = Rect::from_min_size(rect.min, vec2(ART, ART));
    picture(ui, cx, art, card, Size::Medium, 14.0);
    let right = Rect::from_min_max(pos2(art.right() + 26.0, rect.top()), rect.max);
    let name = widgets::rows(ui, &card.name, title(36.0), TEXT, right.width(), 2);
    let height = 22.0 + name.size().y + 32.0 + 46.0;
    let mut ui = ui.new_child(UiBuilder::new().max_rect(right.with_min_y((art.bottom() - height).max(rect.top()))));
    ui.spacing_mut().item_spacing.y = 6.0;
    ui.label(egui::RichText::new(kind).font(strong(13.0)).color(SOFT));
    ui.add(egui::Label::new(name));
    ui.horizontal(|ui| {
        ui.set_min_height(20.0);
        meta(ui, cx);
    });
    ui.add_space(4.0);
    ui.horizontal(|ui| actions(ui, cx));
}
