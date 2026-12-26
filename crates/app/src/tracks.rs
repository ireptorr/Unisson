//! Listes de titres, cartes et en-têtes de page.

use std::sync::Arc;
use std::time::Duration;

use eframe::egui::{self, Color32, CursorIcon, Id, Popup, Rect, Response, Role, Sense, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use unisson_core::model::{Card, Kind, Named, Track};
use unisson_core::{Command, LinkStatus, shareable};
use unisson_protocol::JamAction;

use crate::cx::Cx;
use crate::dialogs::{Dialog, Purpose};
use crate::format::duration;
use crate::icons;
use crate::pages::Route;
use crate::pictures::Size;
use crate::theme::{GROUND, MUSIC, ON_MUSIC, QUICK, RAISED, SOFT, TEXT, body, mix, strong, title};
use crate::widgets::{self, IconButton, menu, menu_item, menu_separator, paint_icon, paint_line};

pub const ROW: f32 = 56.0;
const CARD: f32 = 140.0;
const CARD_TEXT: f32 = 54.0;
const GAP: f32 = 18.0;

pub fn artist_routes(artists: &[Named]) -> Vec<(&str, Option<Route>)> {
    artists.iter().map(|artist| (artist.name.as_str(), artist.id.clone().map(Route::Artist))).collect()
}

pub fn track_menu(ui: &mut Ui, cx: &mut Cx, track: &Track) {
    let in_jam = cx.state.social.jam.is_some();
    if menu_item(ui, icons::LIST_PLUS, if in_jam { "Ajouter au jam" } else { "Ajouter à la file" }, false) {
        cx.send(Command::Enqueue(track.clone()));
    }
    if menu_item(ui, icons::PLUS, "Ajouter à une playlist", false) {
        let dialog = Dialog::pick_playlist(cx, track.clone());
        cx.open(dialog);
    }
    if menu_item(ui, icons::HEART, "Ajouter aux titres likés", false) {
        cx.send(Command::Save { uri: track.uri.clone(), name: track.name.clone(), saved: true });
    }
    if cx.state.social.status == LinkStatus::Online && shareable(track).is_some() && menu_item(ui, icons::SEND, "Envoyer à un ami", false)
    {
        cx.open(Dialog::PickFriend(Purpose::Share(track.clone())));
    }
    let artist = track.artists.iter().find_map(|artist| Some((&artist.name, artist.id.clone()?)));
    let album = track.album.as_ref().and_then(|album| album.id.clone());
    if artist.is_some() || album.is_some() {
        menu_separator(ui);
    }
    if let Some((name, id)) = artist
        && menu_item(ui, icons::USER_ROUND, &format!("Voir {name}"), false)
    {
        cx.go(Route::Artist(id));
    }
    if let Some(id) = album
        && menu_item(ui, icons::DISC_3, "Voir l'album", false)
    {
        cx.go(Route::Album(id));
    }
}

pub struct Row<'a> {
    pub track: &'a Track,
    /// Numéro à la place de la pochette, dans un album.
    pub number: Option<usize>,
    /// À la place de l'album.
    pub note: Option<&'a str>,
    /// Entrée d'un jam que l'on peut retirer.
    pub entry: Option<u64>,
}

/// Dessine un titre. Vrai si l'utilisateur veut le lire.
pub fn row(ui: &mut Ui, cx: &mut Cx, rect: Rect, id: Id, row: &Row) -> bool {
    let Row { track, number, note, entry } = *row;
    let current = cx.state.player.is_current(&track.uri);
    let playing = current && !cx.state.player.paused;
    let area = ui.interact(rect, id, Sense::CLICK);
    let hovered = area.hovered() || area.contains_pointer();
    let hover = ui.ctx().animate_bool_with_time(id.with("survol"), hovered, QUICK);
    if hover > 0.0 {
        ui.painter().rect_filled(rect, 10, RAISED.gamma_multiply(0.75 * hover));
    }
    if !track.playable {
        ui.set_opacity(0.45);
    }

    let middle = rect.center().y;
    let square = Rect::from_center_size(pos2(rect.left() + 28.0, middle), vec2(40.0, 40.0));
    let play = ui.interact(square, id.with("lire"), if track.playable { Sense::click() } else { Sense::hover() });
    play.widget_info(|| WidgetInfo::labeled(Role::Button, track.playable, format!("Lire {}", track.name)));
    let covered = playing || hovered || play.has_focus();
    if let Some(number) = number {
        if !covered {
            ui.painter().text(square.center(), egui::Align2::CENTER_CENTER, number, body(14.0), if current { MUSIC } else { SOFT });
        }
    } else {
        if covered {
            widgets::paint_cover(ui, cx, square, track.image.as_deref(), Size::Small, 6.0);
            ui.painter().rect_filled(square, 6, Color32::from_black_alpha(135));
        } else {
            widgets::cover(ui, cx, square, track.image.as_deref(), Size::Small, 6.0);
        }
    }
    if playing && !hovered {
        widgets::bars(ui, square.center(), MUSIC);
    } else if covered && track.playable {
        paint_icon(ui, square.center(), if playing { icons::AUDIO_LINES } else { icons::PLAY_FILLED }, 16.0, TEXT);
    }
    widgets::focus_ring(ui, &play, square, 6);

    // La colonne de droite disparaît quand la place manque, le nom du titre jamais.
    let right = rect.right() - 98.0;
    let has_side = rect.width() > 520.0 && (note.is_some() || (number.is_none() && track.album.is_some()));
    let side = if has_side { rect.left() + (rect.width() * 0.6).round() } else { right };
    let left = square.right() + 14.0;
    let width = side - left - 16.0;
    paint_line(ui, pos2(left, middle - 9.5), &track.name, strong(14.5), if current { MUSIC } else { TEXT }, width);
    widgets::links(ui, cx, pos2(left, middle + 10.5), width, 13.0, id.with("artistes"), &artist_routes(&track.artists));
    if has_side {
        if let Some(note) = note {
            paint_line(ui, pos2(side, middle), note, body(13.5), SOFT, right - side - 12.0);
        } else if let Some(album) = &track.album {
            let route = album.id.clone().map(Route::Album);
            widgets::links(ui, cx, pos2(side, middle), right - side - 12.0, 13.5, id.with("album"), &[(&album.name, route)]);
        }
    }
    let length = duration(Duration::from_millis(track.duration_ms));
    ui.painter().text(pos2(rect.right() - 48.0, middle), egui::Align2::RIGHT_CENTER, length, body(13.5), SOFT);
    ui.set_opacity(1.0);

    let more = IconButton::new(icons::ELLIPSIS, &format!("Options pour {}", track.name)).show(
        ui,
        pos2(rect.right() - 22.0, middle),
        id.with("options"),
    );
    let mut content = |ui: &mut Ui| {
        track_menu(ui, cx, track);
        if let Some(entry) = entry {
            menu_separator(ui);
            if menu_item(ui, icons::TRASH_2, "Retirer de la file", true) {
                cx.send(Command::Jam(JamAction::Dequeue { entry }));
            }
        }
    };
    menu(Popup::menu(&more), &mut content);
    menu(Popup::context_menu(&area), &mut content);
    track.playable && (play.on_hover_cursor(CursorIcon::PointingHand).clicked() || area.double_clicked())
}

/// `context` : adresse Spotify de la liste, pour que la lecture continue au-delà des titres chargés.
pub fn list(ui: &mut Ui, cx: &mut Cx, salt: &str, tracks: &[Track], context: Option<&str>, numbered: bool) {
    let id = ui.scope_id().with(salt);
    let mut wanted = None;
    widgets::visible_rows(ui, tracks.len(), ROW, |ui, index, rect| {
        let number = numbered.then_some(index + 1);
        if row(ui, cx, rect, id.with(index), &Row { track: &tracks[index], number, note: None, entry: None }) {
            wanted = Some(index);
        }
    });
    if let Some(start) = wanted {
        cx.send(Command::Play { tracks: Arc::from(tracks), start, context: context.map(str::to_owned) });
    }
}

fn card_route(card: &Card) -> Route {
    let id = card.id.clone();
    match card.kind {
        Kind::Playlist => Route::Playlist(id),
        Kind::Album => Route::Album(id),
        Kind::Artist => Route::Artist(id),
    }
}

fn picture(ui: &Ui, cx: &mut Cx, rect: Rect, card: &Card, size: Size, radius: f32) {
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
        cx.send(Command::PlayAll { tracks: Arc::from([]), context: Some(card.uri.clone()) });
    } else if open.clicked() {
        cx.go(card_route(card));
    }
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
