//! L'accueil : ce que l'on écoute d'habitude, puis des idées, à parcourir comme une étagère.

use std::sync::Arc;
use std::time::Duration;

use eframe::egui::{Color32, CursorIcon, Frame, Id, Rect, Role, Sense, Ui, WidgetInfo, pos2, vec2};
use unisson_core::model::{Card, Episode, Home as Data, Kind, Track};
use unisson_core::{ArtistMore, Command, LIKED, Remote, Section, SpotifyJamStep};

use super::{Route, shows};
use crate::cards::{Heard, card_route, cards, halo, heard, picture, play_or_pause};
use crate::cx::Cx;
use crate::format::{greeting, until};
use crate::icons;
use crate::pictures::Size;
use crate::theme::{ON_MUSIC, RAISED, SOFT, TEXT, body, mix, music, quick, strong, title};
use crate::tracks::list;
use crate::transport::Tint;
use crate::widgets::{self, Tone, bar, button, chip, empty, heading, heading_more, loaded, page_title, paint_line, pill};

const RECENT: usize = 6;
const TOP: usize = 5;
const EPISODES: usize = 4;
const SHORTCUTS: usize = 7;
const SHORTCUT: f32 = 60.0;
/// Une rangée se charge un peu avant d'arriver à l'écran.
const AHEAD: f32 = 700.0;

/// Une pause plus courte passe avant d'avoir été lue.
const PAUSE_SHOWN: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Filter {
    #[default]
    All,
    Music,
    Podcasts,
}

pub struct Home {
    data: Remote<Data>,
    filter: Filter,
    glow: Tint,
    /// Teinte de la case survolée à l'image d'avant.
    hovered: Option<Color32>,
    shelves: Shelves,
    /// Ce qui rend les suggestions périmées.
    sources: u64,
}

/// Rangées demandées une à une, au fil du défilement.
#[derive(Default)]
struct Shelves {
    made: Option<Remote<Vec<Section>>>,
    near: Option<(String, Remote<ArtistMore>)>,
    episodes: Option<Remote<Vec<Episode>>>,
    releases: Option<Remote<Vec<Card>>>,
    trends: Option<Remote<Vec<Track>>>,
}

fn load(cx: &Cx) -> Remote<Data> {
    cx.core.fetch(|api| async move { api.home().await })
}

/// Contenu d'une rangée facultative : demandé quand elle approche, tu si Spotify refuse.
fn shelf<T>(ui: &Ui, slot: &mut Option<Remote<T>>, ask: impl FnOnce() -> Remote<T>) -> Option<Arc<T>> {
    if slot.is_none() && ui.cursor().top() < ui.clip_rect().bottom() + AHEAD {
        *slot = Some(ask());
    }
    slot.as_ref()?.get()?.ok()
}

impl Home {
    pub fn new(cx: &Cx) -> Self {
        Self {
            data: load(cx),
            filter: Filter::All,
            glow: Tint::default(),
            hovered: None,
            shelves: Shelves::default(),
            sources: cx.state.sources,
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        if self.sources != cx.state.sources {
            self.sources = cx.state.sources;
            (self.shelves.made, self.shelves.near, self.shelves.trends) = (None, None, None);
        }
        let panel = cx.look.panel;
        let wanted = self.hovered.take().map_or_else(|| mix(panel, music(), 0.13), |tone| mix(panel, tone, 0.55));
        let glow = self.glow.toward(ui, wanted);
        halo(ui, Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), 130.0)), glow, panel);

        let name = cx.shelf.me().map(|me| me.name.split_whitespace().next().unwrap_or_default().to_owned());
        page_title(
            ui,
            &name.filter(|name| !name.is_empty()).map_or_else(|| greeting().to_owned(), |name| format!("{} {name}", greeting())),
        );
        bar(ui, |ui| {
            for (filter, label) in [(Filter::All, "Tout"), (Filter::Music, "Musique"), (Filter::Podcasts, "Podcasts")] {
                if chip(ui, label, self.filter == filter).clicked() {
                    self.filter = filter;
                }
            }
        });
        ui.add_space(8.0);
        if cx.state.session.outdated {
            renew(ui, cx);
        }
        if let Some(left) = cx.core.pause().filter(|left| *left >= PAUSE_SHOWN) {
            paused(ui, left);
        }
        if self.filter == Filter::Podcasts {
            return self.podcasts(ui, cx);
        }
        self.hovered = shortcuts(ui, cx);
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
            for (icon, text, route) in [
                (icons::AUDIO_LINES, "DJ", Route::Dj),
                (icons::BLEND, "Blend", Route::Blends),
                (icons::FLAME, "Tes plus écoutés", Route::Tops),
                (icons::BELL, "Nouveautés de tes artistes", Route::Releases),
                (icons::TICKET, "Concerts", Route::Concerts),
                (icons::TRENDING_UP, "Tendances", Route::Charts),
                (icons::HISTORY, "Historique", Route::Recents),
                (icons::CHART_COLUMN, "Tes statistiques", Route::Stats),
                (icons::PODCAST, "Épisodes gardés", Route::Episodes),
            ] {
                if pill(ui, icon, text).clicked() {
                    cx.go(route);
                }
            }
        });
        self.music(ui, cx);
    }

    fn music(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let Self { data, shelves, filter, .. } = self;
        let retry = loaded(ui, data, |ui, home| {
            if home.recent.is_empty() && home.top_tracks.is_empty() {
                empty(ui, "Ton accueil est encore vide", "Écoute quelques titres : tes habitudes apparaîtront ici.");
            }
            if !home.recent_albums.is_empty() {
                heading(ui, "Reprendre l'écoute");
                cards(ui, cx, "albums", &home.recent_albums, true);
            }
            mixes(ui, cx, &mut shelves.made);
            if !home.top_artists.is_empty() {
                if heading_more(ui, "Tes artistes du mois", "Tout voir") {
                    cx.go(Route::Tops);
                }
                cards(ui, cx, "artistes", &home.top_artists, true);
            }
            if !home.recent.is_empty() {
                if heading_more(ui, "Écouté récemment", "Tout voir") {
                    cx.go(Route::Recents);
                }
                // Ici la date d'écoute n'apprend rien : la colonne resterait à « Aujourd'hui ».
                let recent: Vec<_> = home.recent.iter().take(RECENT).map(|track| Track { added: None, ..track.clone() }).collect();
                list(ui, cx, "recents", &recent, None, false);
            }
            if let Some(artist) = home.top_artists.first() {
                near(ui, cx, &mut shelves.near, artist);
            }
            if let Some(releases) = shelf(ui, &mut shelves.releases, || cx.core.fetch(|api| async move { api.releases().await }))
                && !releases.is_empty()
            {
                if heading_more(ui, "Vient de sortir", "Tout voir") {
                    cx.go(Route::Releases);
                }
                cards(ui, cx, "sorties", &releases[..releases.len().min(20)], true);
            }
            if !home.top_tracks.is_empty() {
                if heading_more(ui, "Tes titres du mois", "Tout voir") {
                    cx.go(Route::Tops);
                }
                list(ui, cx, "titres", &home.top_tracks[..home.top_tracks.len().min(TOP)], None, false);
            }
            if let Some(trends) = shelf(ui, &mut shelves.trends, || cx.core.discover(|discover| async move { discover.trends(TOP).await }))
                && !trends.is_empty()
            {
                if heading_more(ui, "Tendances de la semaine", "Tout voir") {
                    cx.go(Route::Charts);
                }
                list(ui, cx, "tendances", &trends[..trends.len().min(TOP)], None, true);
            }
            if *filter == Filter::All
                && !cx.shelf.shows.items.is_empty()
                && let Some(episodes) = shelf(ui, &mut shelves.episodes, || cx.core.fetch(|api| async move { api.podcasts().await }))
                && !episodes.is_empty()
            {
                heading(ui, "Tes podcasts");
                shows::episodes(ui, cx, "podcasts", &episodes[..episodes.len().min(EPISODES)], None);
            }
        });
        if retry {
            self.data = load(cx);
        }
    }

    fn podcasts(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let episodes = self.shelves.episodes.get_or_insert_with(|| cx.core.fetch(|api| async move { api.podcasts().await }));
        let retry = loaded(ui, episodes, |ui, episodes| {
            if !cx.shelf.shows.items.is_empty() {
                heading(ui, "Podcasts que tu suis");
                cards(ui, cx, "podcasts", &cx.shelf.shows.items, true);
            }
            if !cx.shelf.books.items.is_empty() {
                heading(ui, "Tes livres audio");
                cards(ui, cx, "livres", &cx.shelf.books.items, true);
            }
            if episodes.is_empty() {
                return empty(ui, "Pas encore de podcasts", "Suis un podcast depuis la recherche : ses nouveaux épisodes arriveront ici.");
            }
            if heading_more(ui, "À écouter", "Épisodes gardés") {
                cx.go(Route::Episodes);
            }
            shows::episodes(ui, cx, "épisodes", episodes, None);
        });
        if retry {
            self.shelves.episodes = None;
        }
    }
}

/// Les mixes que Spotify compose, ou de quoi les faire apparaître.
fn mixes(ui: &mut Ui, cx: &mut Cx, made: &mut Option<Remote<Vec<Section>>>) {
    if !matches!(cx.state.spotify_jam.step, SpotifyJamStep::Ready | SpotifyJamStep::Busy) {
        ui.add_space(20.0);
        return connect(ui, cx);
    }
    let Some(sections) = shelf(ui, made, || cx.core.discover(|discover| async move { discover.home().await })) else { return };
    for (index, section) in sections.iter().enumerate() {
        if index == 0 {
            if heading_more(ui, &section.title, "Tout voir") {
                cx.go(Route::Mixes);
            }
        } else {
            heading(ui, &section.title);
        }
        cards(ui, cx, &section.title, &section.cards, true);
    }
}

/// Invite à ouvrir la connexion des Jams, qui donne aussi accès aux mixes.
pub fn connect(ui: &mut Ui, cx: &mut Cx) {
    connect_for(ui, cx, icons::WAND_SPARKLES, "Retrouve tes mixes et tes radios Spotify", "Ils passent par la connexion des Jams.");
}

/// La même invitation, pour autre chose que Spotify ne donne qu'à sa propre application.
pub fn connect_for(ui: &mut Ui, cx: &mut Cx, icon: char, what: &str, why: &str) {
    let (id, rect) = ui.allocate_space(vec2(ui.available_width(), 84.0));
    ui.painter().rect_filled(rect, 14, mix(cx.look.panel, music(), 0.10));
    widgets::paint_icon(ui, pos2(rect.left() + 42.0, rect.center().y), icon, 26.0, music());
    let left = rect.left() + 78.0;
    let room = rect.width() - 78.0 - 150.0;
    paint_line(ui, pos2(left, rect.center().y - 11.0), what, title(16.0), TEXT, room);
    paint_line(ui, pos2(left, rect.center().y + 13.0), why, body(13.5), SOFT, room);
    let place = Rect::from_center_size(pos2(rect.right() - 76.0, rect.center().y), vec2(120.0, 36.0));
    let mut side = ui.new_child(
        eframe::egui::UiBuilder::new().id_salt(id).max_rect(place).layout(eframe::egui::Layout::right_to_left(eframe::egui::Align::Center)),
    );
    if button(&mut side, "Connecter", Tone::Main).clicked() {
        cx.go(Route::Jam);
    }
}

/// « Parce que tu écoutes… » : des artistes proches du plus écouté.
fn near(ui: &mut Ui, cx: &mut Cx, slot: &mut Option<(String, Remote<ArtistMore>)>, artist: &Card) {
    if slot.is_none() && ui.cursor().top() < ui.clip_rect().bottom() + AHEAD {
        let id = artist.id.clone();
        *slot = Some((artist.name.clone(), cx.core.discover(|discover| async move { discover.artist(&id).await })));
    }
    if let Some((name, more)) = slot
        && let Some(Ok(more)) = more.get()
        && !more.related.is_empty()
    {
        heading(ui, &format!("Parce que tu écoutes {name}"));
        cards(ui, cx, "proches", &more.related, true);
    }
}

/// Dit jusqu'à quand Spotify limite Unisson, et ce qui marche en attendant.
fn paused(ui: &mut Ui, left: Duration) {
    Frame::NONE.fill(RAISED).corner_radius(14).inner_margin(16).show(ui, |ui| {
        ui.set_width(ui.available_width());
        widgets::hint(
            ui,
            &format!(
                "Spotify limite les demandes d'Unisson jusqu'à {}. D'ici là, certaines pages et certains titres peuvent être refusés. Ce que tu as déjà ouvert reste affiché, et tes fichiers, tes Jams et tes messages marchent.",
                until(left)
            ),
        );
    });
    ui.add_space(10.0);
}

/// Une nouvelle version peut demander une autorisation de plus à Spotify.
fn renew(ui: &mut Ui, cx: &mut Cx) {
    Frame::NONE.fill(RAISED).corner_radius(14).inner_margin(16).show(ui, |ui| {
        ui.set_width(ui.available_width());
        widgets::hint(ui, "Reconnecte-toi une fois : cette version demande à Spotify le droit de reprendre tes podcasts et de changer l'image de tes playlists.");
        if button(ui, "Autoriser", Tone::Main).clicked() {
            cx.send(Command::Login);
        }
    });
    ui.add_space(10.0);
}

/// Les huit cases du haut : titres likés, puis ce qui a été lancé en dernier. Rend la teinte de celle que l'on survole.
fn shortcuts(ui: &mut Ui, cx: &mut Cx) -> Option<Color32> {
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
    let mut tone = None;
    widgets::visible_rows(ui, count / columns, SHORTCUT + GAP, |ui, line, rect| {
        for column in 0..columns {
            let index = line * columns + column;
            #[allow(clippy::cast_precision_loss)]
            let left = rect.left() + (width + GAP) * column as f32;
            let place = Rect::from_min_size(pos2(left, rect.top()), vec2(width, SHORTCUT));
            if index == 0 {
                tone = tone.or(shortcut(ui, cx, place, id.with(index), None));
            } else if let Some(card) = shown.get(index - 1) {
                tone = tone.or(shortcut(ui, cx, place, id.with(index), Some(card)));
            }
        }
    });
    tone
}

fn shortcut(ui: &mut Ui, cx: &mut Cx, rect: Rect, id: Id, card: Option<&Card>) -> Option<Color32> {
    let name = card.map_or("Titres likés", |card| card.name.as_str());
    let open = ui.interact(rect, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    open.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("Ouvrir {name}")));
    let hovered = open.contains_pointer();
    let hover = ui.ctx().animate_bool_with_time(id.with("survol"), hovered, quick());
    ui.painter().rect_filled(rect, 8, Color32::from_white_alpha(widgets::round(18.0 + 20.0 * hover)));
    widgets::focus_ring(ui, &open, rect, 8);
    let art = Rect::from_min_size(rect.min, vec2(SHORTCUT, SHORTCUT));
    let mut tone = music();
    if let Some(card) = card {
        picture(ui, cx, if card.kind == Kind::Artist { art.shrink(6.0) } else { art }, card, Size::Small, 8.0);
        let shown = card.image.as_deref().and_then(|url| cx.pictures.get(ui.ctx(), cx.core, url, Size::Small));
        tone = shown.map_or(RAISED, |shown| shown.tone);
    } else {
        liked_art(ui, art, 8.0, 22.0);
    }
    let uri = card.map_or(LIKED, |card| card.uri.as_str());
    let Heard { here: playing, running } = heard(cx, uri);
    let room = rect.right() - art.right() - if hovered { 64.0 } else { 26.0 };
    let words = widgets::rows(ui, name, strong(14.0), if playing { music() } else { TEXT }, room, 2);
    ui.painter().galley(pos2(art.right() + 13.0, rect.center().y - words.size().y / 2.0), words, TEXT);
    if hovered {
        let label = format!("{} {name}", if running { "Mettre en pause" } else { "Lancer" });
        let center = pos2(rect.right() - 30.0, rect.center().y);
        if widgets::play_circle(ui, center, 19.0, id.with("lire"), &label, running).clicked() {
            play_or_pause(cx, uri);
            return Some(tone);
        }
    } else if running {
        widgets::bars(ui, pos2(rect.right() - 20.0, rect.center().y), music());
    }
    if open.clicked() {
        cx.go(card.map_or(Route::Liked, card_route));
    }
    hovered.then_some(tone)
}

/// Pochette des titres likés, dans la couleur d'accent.
pub fn liked_art(ui: &Ui, art: Rect, radius: f32, icon: f32) {
    let radius = eframe::egui::CornerRadius::same(widgets::round(radius));
    ui.painter().rect_filled(art, radius, mix(music(), Color32::from_rgb(150, 70, 110), 0.25));
    ui.painter().rect_filled(art.shrink(art.width() * 0.09), radius, music().gamma_multiply(0.75));
    widgets::paint_icon(ui, art.center(), icons::HEART_FILLED, icon, ON_MUSIC);
}

/// Phrase d'introduction, sous un titre de page.
pub fn intro(ui: &mut Ui, text: &str) {
    let (_, rect) = ui.allocate_space(vec2(ui.available_width(), 24.0));
    paint_line(ui, rect.left_center(), text, body(14.5), SOFT, rect.width());
}
