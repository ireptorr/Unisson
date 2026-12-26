use eframe::egui::{CursorIcon, Rect, Role, Sense, Ui, WidgetInfo, pos2, vec2};
use unisson_core::model::{Card, Home as Data};
use unisson_core::{Command, Remote};

use super::Route;
use crate::cards::{card_route, cards, picture, play_card};
use crate::cx::Cx;
use crate::format::greeting;
use crate::icons;
use crate::pictures::Size;
use crate::theme::{LINE, MUSIC, ON_MUSIC, QUICK, RAISED, SOFT, TEXT, body, mix, strong};
use crate::tracks::list;
use crate::widgets::{self, IconButton, Tone, bar, button, empty, heading, heading_more, loaded, page_title, paint_line};

const RECENT: usize = 6;
const TOP: usize = 10;
const SHORTCUTS: usize = 7;
const SHORTCUT: f32 = 62.0;

pub struct Home {
    data: Remote<Data>,
}

fn load(cx: &Cx) -> Remote<Data> {
    cx.core.fetch(|api| async move { api.home().await })
}

impl Home {
    pub fn new(cx: &Cx) -> Self {
        Self { data: load(cx) }
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let name = cx.state.social.me.as_ref().map(|me| format!(" {}", me.name)).unwrap_or_default();
        page_title(ui, &format!("{}{name}", greeting()));
        if cx.state.session.outdated {
            renew(ui, cx);
        }
        shortcuts(ui, cx);
        ui.add_space(14.0);
        bar(ui, |ui| {
            for (text, route) in
                [("Nouveautés de tes artistes", Route::Releases), ("Tes plus écoutés", Route::Tops), ("Épisodes gardés", Route::Episodes)]
            {
                if button(ui, text, Tone::Quiet).clicked() {
                    cx.go(route);
                }
            }
        });
        let retry = loaded(ui, &self.data, |ui, home| {
            if home.recent.is_empty() && home.top_tracks.is_empty() {
                empty(ui, "Ton accueil est encore vide", "Écoute quelques titres : tes habitudes apparaîtront ici.");
            }
            if !home.recent_albums.is_empty() {
                heading(ui, "Reprendre l'écoute");
                cards(ui, cx, "albums", &home.recent_albums, true);
            }
            if !home.top_artists.is_empty() {
                if heading_more(ui, "Tes artistes du mois", "Tout voir") {
                    cx.go(Route::Tops);
                }
                cards(ui, cx, "artistes", &home.top_artists, true);
            }
            if !home.recent.is_empty() {
                heading(ui, "Écouté récemment");
                // Ici la date d'écoute n'apprend rien : la colonne resterait à « Aujourd'hui ».
                let recent: Vec<_> =
                    home.recent.iter().take(RECENT).map(|track| unisson_core::model::Track { added: None, ..track.clone() }).collect();
                list(ui, cx, "recents", &recent, None, false);
            }
            if !home.top_tracks.is_empty() {
                if heading_more(ui, "Tes titres du mois", "Tout voir") {
                    cx.go(Route::Tops);
                }
                list(ui, cx, "titres", &home.top_tracks[..home.top_tracks.len().min(TOP)], None, false);
            }
        });
        if retry {
            self.data = load(cx);
        }
    }
}

/// Une nouvelle version peut demander une autorisation de plus à Spotify.
fn renew(ui: &mut Ui, cx: &mut Cx) {
    eframe::egui::Frame::NONE.fill(RAISED).corner_radius(14).inner_margin(16).show(ui, |ui| {
        ui.set_width(ui.available_width());
        widgets::hint(ui, "Reconnecte-toi une fois : cette version demande à Spotify le droit de reprendre tes podcasts et de changer l'image de tes playlists.");
        if button(ui, "Autoriser", Tone::Main).clicked() {
            cx.send(Command::Login);
        }
    });
    ui.add_space(10.0);
}

/// Les huit cases du haut : titres likés, puis ce qui a été lancé en dernier.
fn shortcuts(ui: &mut Ui, cx: &mut Cx) {
    const GAP: f32 = 10.0;
    let mut shown: Vec<Card> = cx.state.recent.iter().filter_map(|uri| cx.shelf.find(uri)).take(SHORTCUTS).cloned().collect();
    for card in cx.shelf.playlists.items.iter().chain(&cx.shelf.albums.items) {
        if shown.len() >= SHORTCUTS {
            break;
        }
        if !shown.iter().any(|known| known.uri == card.uri) {
            shown.push(card.clone());
        }
    }
    let columns = if ui.available_width() > 820.0 { 4 } else { 2 };
    #[allow(clippy::cast_precision_loss)]
    let width = (ui.available_width() + GAP) / columns as f32 - GAP;
    let id = ui.scope_id().with("raccourcis");
    // Autant de rangées pleines que possible, la première case étant prise par les titres likés.
    let count = (shown.len() + 1).div_ceil(columns) * columns;
    widgets::visible_rows(ui, count / columns, SHORTCUT + GAP, |ui, line, rect| {
        for column in 0..columns {
            let index = line * columns + column;
            #[allow(clippy::cast_precision_loss)]
            let left = rect.left() + (width + GAP) * column as f32;
            let place = Rect::from_min_size(pos2(left, rect.top()), vec2(width, SHORTCUT));
            if index == 0 {
                shortcut(ui, cx, place, id.with(index), None);
            } else if let Some(card) = shown.get(index - 1) {
                shortcut(ui, cx, place, id.with(index), Some(card));
            }
        }
    });
}

fn shortcut(ui: &mut Ui, cx: &mut Cx, rect: Rect, id: eframe::egui::Id, card: Option<&Card>) {
    let name = card.map_or("Titres likés", |card| card.name.as_str());
    let open = ui.interact(rect, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    open.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("Ouvrir {name}")));
    let hovered = open.contains_pointer();
    let hover = ui.ctx().animate_bool_with_time(id.with("survol"), hovered, QUICK);
    ui.painter().rect_filled(rect, 10, mix(RAISED.gamma_multiply(0.75), LINE, hover));
    widgets::focus_ring(ui, &open, rect, 10);
    let art = Rect::from_min_size(rect.min, vec2(SHORTCUT, SHORTCUT));
    if let Some(card) = card {
        picture(ui, cx, if card.kind == unisson_core::model::Kind::Artist { art.shrink(6.0) } else { art }, card, Size::Small, 10.0);
    } else {
        ui.painter().rect_filled(art, 10, MUSIC);
        widgets::paint_icon(ui, art.center(), icons::HEART_FILLED, 24.0, ON_MUSIC);
    }
    let playing = card.is_some_and(|card| cx.state.player.context.as_ref() == Some(&card.uri));
    let room = rect.right() - art.right() - if hovered && card.is_some() { 60.0 } else { 26.0 };
    let words = widgets::rows(ui, name, strong(14.0), if playing { MUSIC } else { TEXT }, room, 2);
    ui.painter().galley(pos2(art.right() + 13.0, rect.center().y - words.size().y / 2.0), words, TEXT);
    if let Some(card) = card.filter(|_| hovered) {
        let center = pos2(rect.right() - 26.0, rect.center().y);
        let label = format!("Lancer {}", card.name);
        if IconButton::new(icons::PLAY_FILLED, &label).lit(true, MUSIC).show(ui, center, id.with("lire")).clicked() {
            return play_card(cx, card);
        }
    }
    if open.clicked() {
        cx.go(card.map_or(Route::Liked, card_route));
    }
}

/// Phrase d'introduction, sous un titre de page.
pub fn intro(ui: &mut Ui, text: &str) {
    let (_, rect) = ui.allocate_space(vec2(ui.available_width(), 24.0));
    paint_line(ui, rect.left_center(), text, body(14.5), SOFT, rect.width());
}
