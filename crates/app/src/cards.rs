//! Cartes, leurs menus, et en-têtes de page.

use std::sync::Arc;

use eframe::egui::{self, Color32, CursorIcon, Id, Popup, Rect, Role, Sense, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use unisson_core::model::{Card, Kind, Named};
use unisson_core::{Command, FILES, Folder, LIKED, RadioSeed};

use crate::cx::Cx;
use crate::dialogs::Dialog;
use crate::icons;
use crate::pages::Route;
use crate::pictures::Size;
use crate::sidebar::kind_name;
use crate::theme::{LINE, SOFT, TEXT, body, mix, music, quick, strong, title};
use crate::tracks::share_menu;
use crate::widgets::{self, menu, menu_item, menu_separator, submenu};

/// Largeur visée d'une carte, avec l'air autour.
const CARD: f32 = 178.0;
const CARD_TEXT: f32 = 58.0;
const PAD: f32 = 12.0;

pub fn play_card(cx: &Cx, card: &Card) {
    cx.send(Command::PlayAll { tracks: Arc::from([]), context: Some(card.uri.clone()) });
}

/// Si cette liste est celle qui joue, et si le son sort.
#[derive(Clone, Copy)]
pub struct Heard {
    pub here: bool,
    pub running: bool,
}

pub fn heard(cx: &Cx, uri: &str) -> Heard {
    let player = &cx.state.player;
    let here = player.context.as_deref() == Some(uri) && player.track.is_some();
    Heard { here, running: here && !player.paused }
}

/// Le bouton de lecture d'une liste : il met en pause et reprend celle qui joue, et lance les autres.
pub fn play_or_pause(cx: &Cx, uri: &str) {
    cx.send(if heard(cx, uri).here { Command::Toggle } else { Command::PlayAll { tracks: Arc::from([]), context: Some(uri.to_owned()) } });
}

/// Radio à partir d'une carte.
fn radio(card: &Card) -> Option<(RadioSeed, &'static str)> {
    let (artist, label) = match card.kind {
        Kind::Artist => (Some(Named { id: Some(card.id.clone()), name: card.name.clone() }), "Lancer la radio de l'artiste"),
        Kind::Album => (Some(Named { id: None, name: card.detail.clone() }), "Lancer la radio de l'album"),
        Kind::Playlist => (None, "Lancer la radio de la playlist"),
        Kind::Show | Kind::Book => return None,
    };
    Some((RadioSeed { uri: card.uri.clone(), name: card.name.clone(), artist, first: None }, label))
}

pub fn card_menu(ui: &mut Ui, cx: &mut Cx, card: &Card) {
    if menu_item(ui, icons::PLAY_FILLED, "Lire", false) {
        play_card(cx, card);
    }
    let music = !matches!(card.kind, Kind::Show | Kind::Book);
    if music {
        if menu_item(ui, icons::SHUFFLE, "Lire dans le désordre", false) {
            cx.send(Command::PlayShuffled { tracks: Arc::from([]), context: Some(card.uri.clone()) });
        }
        if cx.state.social.jam.is_none() && cx.state.spotify_jam.room.is_none() {
            for (icon, text, first) in [(icons::LIST_START, "Lire ensuite", true), (icons::LIST_PLUS, "Ajouter à la file", false)] {
                if menu_item(ui, icon, text, false) {
                    cx.send(Command::EnqueueCard { card: card.clone(), first });
                }
            }
        }
    }
    if let Some((seed, label)) = radio(card)
        && menu_item(ui, icons::RADIO, label, false)
    {
        cx.send(Command::Radio(seed));
    }
    menu_separator(ui);
    let saved = cx.shelf.find(&card.uri).is_some();
    if saved {
        arrange(ui, cx, card);
    }
    let (add, remove) = match card.kind {
        Kind::Artist | Kind::Show => ("Suivre", "Ne plus suivre"),
        _ => ("Ajouter à la bibliothèque", "Retirer de la bibliothèque"),
    };
    if menu_item(ui, if saved { icons::TRASH_2 } else { icons::CIRCLE_PLUS }, if saved { remove } else { add }, false) {
        let command = Command::Save { uri: card.uri.clone(), name: card.name.clone(), saved: !saved };
        if saved && card.kind == Kind::Playlist {
            cx.open(Dialog::forget_playlist(card, command));
        } else {
            cx.send(command);
        }
    }
    if card.kind == Kind::Artist {
        crate::tracks::hide_entry(ui, cx, &card.uri, &card.name, "cet artiste");
    }
    share_menu(ui, cx, &card.uri, &card.name);
}

/// Épingle et dossiers, propres à la bibliothèque.
fn arrange(ui: &mut Ui, cx: &mut Cx, card: &Card) {
    let state = Arc::clone(&cx.state);
    let preferences = &state.session.preferences;
    let pinned = preferences.pins.contains(&card.uri);
    if menu_item(ui, if pinned { icons::PIN_OFF } else { icons::PIN }, if pinned { "Désépingler" } else { "Épingler" }, false) {
        cx.prefer(|preferences| {
            preferences.pins.retain(|uri| *uri != card.uri);
            if !pinned {
                preferences.pins.push(card.uri.clone());
            }
        });
    }
    submenu(ui, icons::FOLDER, "Ranger dans un dossier", |ui| {
        if menu_item(ui, icons::FOLDER_PLUS, "Nouveau dossier", false) {
            cx.open(Dialog::NewFolder { name: String::new(), item: Some(card.uri.clone()) });
        }
        let inside = preferences.folders.iter().position(|folder| folder.items.contains(&card.uri));
        let mut wanted = None;
        for (index, folder) in preferences.folders.iter().enumerate() {
            let here = inside == Some(index);
            if menu_item(ui, if here { icons::CHECK } else { icons::FOLDER }, &folder.name, false) && !here {
                wanted = Some(Some(index));
            }
        }
        if inside.is_some() && menu_item(ui, icons::X, "Sortir du dossier", false) {
            wanted = Some(None);
        }
        if let Some(target) = wanted {
            cx.prefer(|preferences| put_in_folder(&mut preferences.folders, &card.uri, target));
        }
    });
}

/// Un élément n'est que dans un dossier à la fois.
pub fn put_in_folder(folders: &mut [Folder], uri: &str, target: Option<usize>) {
    for folder in folders.iter_mut() {
        folder.items.retain(|item| item != uri);
    }
    if let Some(folder) = target.and_then(|index| folders.get_mut(index)) {
        folder.items.push(uri.to_owned());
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

fn card(ui: &mut Ui, cx: &mut Cx, rect: Rect, id: Id, card: &Card, route: fn(&Card) -> Route) {
    let side = rect.width() - 2.0 * PAD;
    let art = Rect::from_min_size(rect.min + vec2(PAD, PAD), vec2(side, side));
    let open = ui.interact(rect, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    open.widget_info(|| WidgetInfo::labeled(Role::Button, true, &card.name));
    let hover = ui.ctx().animate_bool_with_time(id.with("survol"), open.contains_pointer(), quick());
    if hover > 0.0 {
        ui.painter().rect_filled(rect, 12, Color32::from_white_alpha(widgets::round(16.0 * hover)));
    }
    let round = card.kind == Kind::Artist;
    let radius = if round { side / 2.0 } else { 8.0 };
    let shadow = egui::Shadow { offset: [0, 8], blur: 22, spread: 0, color: Color32::from_black_alpha(110) };
    ui.painter().add(shadow.as_shape(art.shrink(2.0), egui::CornerRadius::same(widgets::round(radius))));
    picture(ui, cx, art, card, Size::Medium, radius);
    widgets::focus_ring(ui, &open, rect, 12);
    widgets::paint_line(ui, pos2(art.left(), art.bottom() + 21.0), &card.name, strong(15.0), TEXT, side);
    let detail = if card.detail.is_empty() { kind_name(card.kind) } else { &card.detail };
    widgets::paint_line(ui, pos2(art.left(), art.bottom() + 42.0), detail, body(13.5), SOFT, side);

    let center = art.right_bottom() - vec2(28.0, 28.0 - 8.0 * (1.0 - hover));
    let playing = heard(cx, &card.uri).running;
    let label = if playing { format!("Mettre {} en pause", card.name) } else { format!("Lire {}", card.name) };
    let play = ui.scope(|ui| {
        let shown = hover.max(if playing || ui.memory(|memory| memory.has_focus(id.with("lire"))) { 1.0 } else { 0.0 });
        ui.set_opacity(shown);
        widgets::play_circle(ui, center, 22.0, id.with("lire"), &label, playing)
    });
    if play.inner.clicked() {
        play_or_pause(cx, &card.uri);
    } else if open.clicked() {
        cx.go(route(card));
    }
    menu(Popup::context_menu(&open), |ui| card_menu(ui, cx, card));
}

/// Grille de cartes. `one_row` : une seule rangée, qui défile de côté quand elle déborde.
pub fn cards(ui: &mut Ui, cx: &mut Cx, salt: &str, list: &[Card], one_row: bool) {
    cards_to(ui, cx, salt, list, one_row, card_route);
}

/// La même grille, dont les cartes ouvrent une autre page que d'habitude.
pub fn cards_to(ui: &mut Ui, cx: &mut Cx, salt: &str, list: &[Card], one_row: bool, route: fn(&Card) -> Route) {
    let id = ui.scope_id().with(salt);
    let (columns, width) = columns(ui.available_width());
    let height = width + CARD_TEXT;
    let mut draw = |ui: &mut Ui, index: usize, left: f32, top: f32| {
        card(ui, cx, Rect::from_min_size(pos2(left, top), vec2(width, height)), id.with(index), &list[index], route);
    };
    if one_row {
        return carousel(ui, id, list.len(), columns, vec2(width, height), draw);
    }
    widgets::visible_rows(ui, list.len().div_ceil(columns), height, |ui, line, rect| {
        for index in (line * columns..list.len()).take(columns) {
            #[allow(clippy::cast_precision_loss)]
            draw(ui, index, rect.left() - PAD + width * (index - line * columns) as f32, rect.top());
        }
    });
}

/// Rangée de cartes d'un autre genre, de la même taille et avec le même glissement. `draw` reçoit la place de chacune.
pub fn rail(ui: &mut Ui, salt: &str, count: usize, text: f32, mut draw: impl FnMut(&mut Ui, usize, Rect)) {
    let (columns, width) = columns(ui.available_width());
    let cell = vec2(width, width + text);
    let id = ui.scope_id().with(salt);
    carousel(ui, id, count, columns, cell, |ui, index, left, top| draw(ui, index, Rect::from_min_size(pos2(left, top), cell).shrink(PAD)));
}

/// Nombre de cartes de front, et leur largeur. Les pochettes s'alignent sur les titres, l'air autour déborde.
fn columns(available: f32) -> (usize, f32) {
    let room = available + 2.0 * PAD;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let columns = ((room / CARD) as usize).max(2);
    #[allow(clippy::cast_precision_loss)]
    let width = (room / columns as f32).floor();
    (columns, width)
}

#[derive(Clone, Copy, Default)]
struct Glide {
    at: f32,
    to: f32,
}

/// Rangée qui glisse d'un écran à la fois avec ses flèches, ou au doigt.
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn carousel(ui: &mut Ui, id: Id, count: usize, columns: usize, cell: egui::Vec2, mut draw: impl FnMut(&mut Ui, usize, f32, f32)) {
    let (_, space) = ui.allocate_space(vec2(ui.available_width(), cell.y));
    let view = space.expand2(vec2(PAD, 0.0));
    if !ui.is_rect_visible(view) {
        return;
    }
    let most = (cell.x * count as f32 - view.width()).max(0.0);
    let memory = id.with("glisse");
    let mut glide = ui.data(|data| data.get_temp::<Glide>(memory)).unwrap_or_default();
    let over = ui.rect_contains_pointer(view);
    if over && most > 0.0 {
        let delta = ui.input(|input| input.smooth_scroll_delta().x);
        if delta != 0.0 {
            glide.to = (glide.at - delta).clamp(0.0, most);
            glide.at = glide.to;
        }
    }
    glide.to = glide.to.min(most);
    if (glide.at - glide.to).abs() > 0.5 {
        let step = if crate::theme::calm() { 1.0 } else { (ui.input(|input| input.stable_dt) * 11.0).min(1.0) };
        glide.at += (glide.to - glide.at) * step;
        ui.ctx().request_repaint();
    } else {
        glide.at = glide.to;
    }
    let mut inner = ui.new_child(UiBuilder::new().max_rect(view).id_salt(memory));
    inner.set_clip_rect(view.intersect(ui.clip_rect()));
    let first = (glide.at / cell.x) as usize;
    for index in first..count.min(first + columns + 2) {
        draw(&mut inner, index, view.left() + cell.x * index as f32 - glide.at, view.top());
    }
    let page = cell.x * columns.saturating_sub(1).max(1) as f32;
    let middle = view.top() + PAD + (cell.x - 2.0 * PAD) / 2.0;
    for (on, x, icon, label, by) in [
        (glide.to > 0.5, view.left() + 26.0, icons::CHEVRON_LEFT, "Voir les précédents", -page),
        (glide.to < most - 0.5, view.right() - 26.0, icons::CHEVRON_RIGHT, "Voir les suivants", page),
    ] {
        let shown = ui.ctx().animate_bool_with_time(id.with((label, "montré")), on && over, quick());
        if shown <= 0.0 || !on {
            continue;
        }
        let center = pos2(x, middle);
        inner.painter().circle_filled(center, 20.0, Color32::from_black_alpha(widgets::round(170.0 * shown)));
        if widgets::IconButton::new(icon, label).size(22.0).lit(true, TEXT).show(&inner, center, id.with(label)).clicked() {
            glide.to = (glide.to + by).clamp(0.0, most);
            ui.ctx().request_repaint();
        }
    }
    ui.data_mut(|data| data.insert_temp(memory, glide));
}

/// Halo de couleur en haut d'une page, qui s'éteint sous son en-tête.
pub fn halo(ui: &Ui, head: Rect, top: Color32, end: Color32) {
    let clip = ui.clip_rect();
    let middle = mix(top, end, 0.55);
    let rect = Rect::from_min_max(pos2(clip.left(), head.top() - 60.0), pos2(clip.right(), head.bottom() + 10.0));
    ui.painter().add(egui::Shape::gradient_rect(rect, egui::Direction::TopDown, [top, middle]));
    let below = Rect::from_min_max(rect.left_bottom(), pos2(clip.right(), rect.bottom() + 170.0));
    ui.painter().add(egui::Shape::gradient_rect(below, egui::Direction::TopDown, [middle, end]));
}

/// Le plus grand titre qui tienne : sur une ligne si possible, sur deux sinon.
pub fn big_name(ui: &Ui, text: &str, width: f32) -> Arc<eframe::egui::Galley> {
    for size in [64.0, 52.0, 42.0] {
        let galley = ui.painter().layout_no_wrap(text.to_owned(), title(size), TEXT);
        if galley.size().x <= width {
            return galley;
        }
    }
    widgets::rows(ui, text, title(36.0), TEXT, width, 2)
}

/// Pochette et titre en haut d'une page, sur un halo de la couleur de la pochette, puis la rangée des actions.
pub fn page_head(
    ui: &mut Ui,
    cx: &mut Cx,
    card: &Card,
    kind: &str,
    meta: impl FnOnce(&mut Ui, &mut Cx),
    actions: impl FnOnce(&mut Ui, &mut Cx),
) {
    const ART: f32 = 212.0;
    ui.add_space(24.0);
    let art_side = if ui.available_width() < 560.0 { 148.0 } else { ART };
    let (_, rect) = ui.allocate_space(vec2(ui.available_width(), art_side));
    let liked = card.uri == LIKED;
    let files = card.uri == FILES;
    let tone = if liked || files {
        Some((music(), 1.0))
    } else {
        let shown = card.image.as_deref().and_then(|url| cx.pictures.get(ui.ctx(), cx.core, url, Size::Medium));
        // Sans image, une lueur neutre garde du relief à la page.
        shown.map(|shown| (shown.tone, shown.alpha)).or(card.image.is_none().then_some((LINE, 1.0)))
    };
    if let Some((tone, alpha)) = tone {
        halo(ui, rect, mix(cx.look.panel, tone, 0.62 * alpha), cx.look.panel);
    }
    let art = Rect::from_min_size(rect.min, vec2(art_side, art_side));
    let shadow = egui::Shadow { offset: [0, 14], blur: 44, spread: 0, color: Color32::from_black_alpha(130) };
    let radius = if card.kind == Kind::Artist { art_side / 2.0 } else { 8.0 };
    ui.painter().add(shadow.as_shape(art, egui::CornerRadius::same(widgets::round(radius))));
    if liked {
        crate::pages::liked_art(ui, art, 8.0, art_side * 0.38);
    } else if files {
        crate::pages::files_art(ui, art, 8.0, art_side * 0.38);
    } else {
        picture(ui, cx, art, card, Size::Medium, radius);
    }
    let right = Rect::from_min_max(pos2(art.right() + 26.0, rect.top()), rect.max);
    let name = big_name(ui, &card.name, right.width());
    let height = 22.0 + name.size().y + 34.0;
    let mut texts = ui.new_child(UiBuilder::new().max_rect(right.with_min_y((art.bottom() - height).max(rect.top()))));
    texts.spacing_mut().item_spacing.y = 6.0;
    texts.label(egui::RichText::new(kind).font(strong(13.5)));
    texts.add(egui::Label::new(name));
    texts.horizontal(|ui| {
        ui.set_min_height(20.0);
        meta(ui, cx);
    });
    ui.add_space(18.0);
    action_row(ui, cx, actions);
}

/// Rangée des actions d'une page : le grand bouton de lecture d'abord.
pub fn action_row(ui: &mut Ui, cx: &mut Cx, actions: impl FnOnce(&mut Ui, &mut Cx)) {
    let size = vec2(ui.available_width(), 60.0);
    ui.allocate_ui_with_layout(size, egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        actions(ui, cx);
    });
}
