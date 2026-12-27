//! Genres et ambiances. Spotify ne donne plus ses pages, mais sa recherche sait encore les filtrer.

use eframe::egui::{Color32, CursorIcon, Rect, Role, Sense, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use unisson_core::Remote;
use unisson_core::model::{Card, Kind, Page, Track};

use crate::cards::{cards, halo};
use crate::cx::Cx;
use crate::pages::Route;
use crate::theme::{GROUND, TEXT, mix, quick, title};
use crate::tracks::list;
use crate::widgets::{self, empty, heading};

struct Entry {
    name: &'static str,
    /// Filtre de recherche pour les titres.
    tracks: &'static str,
    /// Mots qui trouvent les bonnes playlists.
    playlists: &'static str,
    /// Ce genre a des artistes à lui.
    artists: bool,
    color: Color32,
}

const fn entry(name: &'static str, tracks: &'static str, playlists: &'static str, artists: bool, color: (u8, u8, u8)) -> Entry {
    Entry { name, tracks, playlists, artists, color: Color32::from_rgb(color.0, color.1, color.2) }
}

const ALL: [Entry; 32] = [
    entry("Pop", "genre:\"pop\"", "pop hits", true, (196, 74, 124)),
    entry("Rap français", "genre:\"french hip hop\"", "rap français", true, (58, 92, 178)),
    entry("Hip-hop", "genre:\"hip hop\"", "hip hop", true, (184, 98, 38)),
    entry("Pop française", "genre:\"french pop\"", "variété pop française", true, (158, 78, 170)),
    entry("Rock", "genre:\"rock\"", "rock", true, (176, 54, 54)),
    entry("Électro", "genre:\"electronic\"", "electro", true, (30, 128, 158)),
    entry("House", "genre:\"house\"", "house music", true, (114, 74, 186)),
    entry("Techno", "genre:\"techno\"", "techno", true, (70, 78, 104)),
    entry("R&B", "genre:\"r&b\"", "r&b", true, (146, 60, 96)),
    entry("Soul", "genre:\"soul\"", "soul", true, (168, 106, 44)),
    entry("Jazz", "genre:\"jazz\"", "jazz", true, (44, 104, 118)),
    entry("Classique", "genre:\"classical\"", "musique classique", true, (122, 96, 66)),
    entry("Metal", "genre:\"metal\"", "metal", true, (84, 84, 92)),
    entry("Indé", "genre:\"indie\"", "indie", true, (76, 126, 84)),
    entry("Reggae", "genre:\"reggae\"", "reggae", true, (54, 132, 72)),
    entry("Afrobeats", "genre:\"afrobeats\"", "afrobeats", true, (190, 120, 30)),
    entry("Latino", "genre:\"latin\"", "latino", true, (196, 72, 58)),
    entry("K-pop", "genre:\"k-pop\"", "k-pop", true, (186, 82, 158)),
    entry("Funk", "genre:\"funk\"", "funk", true, (156, 84, 40)),
    entry("Ambient", "genre:\"ambient\"", "ambient", true, (62, 98, 142)),
    entry("Country", "genre:\"country\"", "country", true, (150, 104, 58)),
    entry("Blues", "genre:\"blues\"", "blues", true, (48, 80, 140)),
    entry("Bandes originales", "genre:\"soundtrack\"", "bandes originales films", false, (100, 70, 120)),
    entry("Concentration", "genre:\"lo-fi\"", "concentration focus", false, (56, 112, 104)),
    entry("Détente", "genre:\"chill\"", "détente chill", false, (72, 116, 156)),
    entry("Sport", "genre:\"workout\"", "sport motivation", false, (190, 64, 44)),
    entry("Fête", "genre:\"dance\"", "fête party", false, (172, 58, 140)),
    entry("Sommeil", "genre:\"sleep\"", "sommeil dormir", false, (52, 58, 116)),
    entry("En voiture", "genre:\"classic rock\"", "road trip voiture", false, (138, 90, 54)),
    entry("Années 80", "year:1980-1989", "années 80", false, (160, 66, 150)),
    entry("Années 90", "year:1990-1999", "années 90", false, (54, 122, 134)),
    entry("Années 2000", "year:2000-2009", "années 2000", false, (92, 106, 176)),
];

/// Les genres que ce texte désigne, au-dessus des résultats.
pub fn named(ui: &mut Ui, cx: &mut Cx, text: &str) {
    let wanted = crate::format::plain(text.trim());
    if wanted.chars().count() < 3 {
        return;
    }
    let found: Vec<usize> = (0..ALL.len()).filter(|index| crate::format::plain(ALL[*index].name).starts_with(&wanted)).collect();
    if found.is_empty() {
        return;
    }
    ui.add_space(12.0);
    ui.horizontal(|ui| {
        for index in found {
            if widgets::pill(ui, crate::icons::COMPASS, &format!("Genre : {}", ALL[index].name)).clicked() {
                cx.go(Route::Genre(index));
            }
        }
    });
}

/// Cases colorées de toutes les entrées.
pub fn tiles(ui: &mut Ui, cx: &mut Cx) {
    const GAP: f32 = 14.0;
    const HEIGHT: f32 = 104.0;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let columns = ((ui.available_width() / 210.0) as usize).max(2);
    #[allow(clippy::cast_precision_loss)]
    let width = (ui.available_width() + GAP) / columns as f32 - GAP;
    let id = ui.scope_id().with("genres");
    widgets::visible_rows(ui, ALL.len().div_ceil(columns), HEIGHT + GAP, |ui, line, rect| {
        for (column, entry) in ALL.iter().skip(line * columns).take(columns).enumerate() {
            let index = line * columns + column;
            #[allow(clippy::cast_precision_loss)]
            let left = rect.left() + (width + GAP) * column as f32;
            let tile = Rect::from_min_size(pos2(left, rect.top()), vec2(width, HEIGHT));
            let response = ui.interact(tile, id.with(index), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            response.widget_info(|| WidgetInfo::labeled(Role::Button, true, entry.name));
            let hover = ui.ctx().animate_bool_with_time(id.with((index, "survol")), response.hovered(), quick());
            ui.painter().rect_filled(tile, 10, mix(entry.color, Color32::WHITE, 0.10 * hover));
            record(ui, tile, entry.color, hover);
            widgets::focus_ring(ui, &response, tile, 10);
            let words = widgets::rows(ui, entry.name, title(18.0), TEXT, width - 80.0, 2);
            ui.painter().galley(tile.min + vec2(16.0, 13.0), words, TEXT);
            if response.clicked() {
                cx.go(Route::Genre(index));
            }
        }
    });
}

/// Un disque à moitié sorti de sa pochette, un peu plus au survol.
fn record(ui: &mut Ui, tile: Rect, color: Color32, hover: f32) {
    let mut inner = ui.new_child(UiBuilder::new().max_rect(tile));
    inner.set_clip_rect(tile.intersect(ui.clip_rect()));
    let painter = inner.painter();
    let center = tile.right_center() + vec2(-14.0 - 12.0 * hover, 0.0);
    painter.circle_filled(center + vec2(2.0, 4.0), 42.0, Color32::from_black_alpha(50));
    painter.circle_filled(center, 41.0, mix(color, GROUND, 0.72));
    for radius in [35.0, 29.0, 23.0] {
        painter.circle_stroke(center, radius, eframe::egui::Stroke::new(1.0, mix(color, GROUND, 0.5)));
    }
    painter.circle_filled(center, 15.0, mix(color, Color32::WHITE, 0.35));
    painter.circle_filled(center, 3.5, mix(color, GROUND, 0.72));
}

pub struct Genre {
    index: usize,
    playlists: Remote<Page<Card>>,
    tracks: Remote<Page<Track>>,
    artists: Option<Remote<Page<Card>>>,
}

impl Genre {
    pub fn new(cx: &Cx, index: usize) -> Self {
        let index = index.min(ALL.len() - 1);
        let Entry { tracks, playlists, artists, .. } = &ALL[index];
        Self {
            index,
            playlists: cx.core.fetch(|api| async move { api.search_cards(playlists, Kind::Playlist, 0).await }),
            tracks: cx.core.fetch(|api| async move { api.search_tracks(tracks, 0).await }),
            artists: artists.then(|| cx.core.fetch(|api| async move { api.search_cards(tracks, Kind::Artist, 0).await })),
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let entry = &ALL[self.index];
        let (_, head) = ui.allocate_space(vec2(ui.available_width(), 130.0));
        halo(ui, head, entry.color, cx.look.panel);
        let name = crate::cards::big_name(ui, entry.name, head.width());
        ui.painter().galley(pos2(head.left(), head.bottom() - name.size().y - 6.0), name, TEXT);

        let lists = [Some(&self.playlists), self.artists.as_ref()];
        for (list, text) in lists.into_iter().zip(["Playlists", "Artistes"]) {
            if let Some(Ok(page)) = list.and_then(Remote::get)
                && !page.items.is_empty()
            {
                heading(ui, text);
                cards(ui, cx, text, &page.items, true);
            }
        }
        let retry = widgets::loaded(ui, &self.tracks, |ui, page| {
            if page.items.is_empty() {
                if matches!(self.playlists.get(), Some(Ok(playlists)) if playlists.items.is_empty()) {
                    empty(ui, "Rien de ce genre", "Spotify n'a rien rendu cette fois. Réessaie plus tard.");
                }
                return;
            }
            heading(ui, "Titres");
            list(ui, cx, "titres", &page.items, None, false);
        });
        if retry {
            *self = Self::new(cx, self.index);
        }
    }
}
