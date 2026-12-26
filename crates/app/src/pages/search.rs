use std::time::Duration;

use eframe::egui::{CursorIcon, Rect, Role, Sense, Ui, WidgetInfo, pos2, vec2};
use unisson_core::Remote;
use unisson_core::model::{Card, Episode, Kind, Page, Search as Found, Track};

use super::{Chunks, Route, shows};
use crate::cards::{card_route, cards, picture, play_card};
use crate::cx::{Ask, Cx};
use crate::icons;
use crate::pictures::Size;
use crate::sidebar::kind_name;
use crate::theme::{LINE, MUSIC, QUICK, RAISED, SOFT, TEXT, body, mix, strong, title};
use crate::tracks::{List, Origin, list};
use crate::widgets::{self, IconButton, chip, empty, heading, heading_more, loaded, menu_item, paint_line};

/// Assez long pour ne pas dépenser une requête par lettre tapée.
const TYPING: f64 = 0.35;
/// Après ce délai sans rien changer, le texte rejoint les recherches récentes.
const KEPT_AFTER: f64 = 3.0;
const REMEMBERED: usize = 10;

const TABS: [(Tab, &str); 8] = [
    (Tab::All, "Tout"),
    (Tab::Tracks, "Titres"),
    (Tab::Cards(Kind::Artist), "Artistes"),
    (Tab::Cards(Kind::Album), "Albums"),
    (Tab::Cards(Kind::Playlist), "Playlists"),
    (Tab::Cards(Kind::Show), "Podcasts"),
    (Tab::Episodes, "Épisodes"),
    (Tab::Cards(Kind::Book), "Livres audio"),
];

/// Spotify ne donne plus ses pages de genres, mais sa recherche sait encore les filtrer.
const GENRES: [(&str, &str); 20] = [
    ("Pop", "pop"),
    ("Hip-hop", "hip hop"),
    ("Rap français", "french hip hop"),
    ("Pop française", "french pop"),
    ("Rock", "rock"),
    ("Électro", "electronic"),
    ("House", "house"),
    ("Techno", "techno"),
    ("R&B", "r&b"),
    ("Soul", "soul"),
    ("Jazz", "jazz"),
    ("Classique", "classical"),
    ("Metal", "metal"),
    ("Indé", "indie"),
    ("Reggae", "reggae"),
    ("Afrobeats", "afrobeats"),
    ("Latino", "latin"),
    ("K-pop", "k-pop"),
    ("Funk", "funk"),
    ("Ambient", "ambient"),
];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Tab {
    #[default]
    All,
    Tracks,
    Episodes,
    Cards(Kind),
}

/// Résultats d'un onglet, pour un texte donné.
enum Results {
    All(Remote<Found>),
    Tracks(Chunks<Track>),
    Episodes(Chunks<Episode>),
    Cards(Kind, Chunks<Card>),
    /// Lien Spotify collé vers un titre ou un épisode.
    One(Remote<Track>),
}

impl Results {
    fn waiting(&self) -> bool {
        match self {
            Self::All(found) => found.get().is_none(),
            Self::Tracks(list) => !list.ready() && list.failure.is_none(),
            Self::Episodes(list) => !list.ready() && list.failure.is_none(),
            Self::Cards(_, list) => !list.ready() && list.failure.is_none(),
            Self::One(track) => track.get().is_none(),
        }
    }
}

#[derive(Default)]
pub struct Search {
    /// Texte du champ, dans la barre du haut.
    pub text: String,
    /// Dernier texte vu, et depuis quand il ne change plus.
    settling: (String, f64),
    tab: Tab,
    /// Ce que l'on montre, et ce pour quoi on l'a demandé.
    shown: Option<(String, Tab, Results)>,
    /// Les suivants chargent à part : la page ne clignote pas entre deux lettres.
    coming: Option<(String, Tab, Results)>,
}

/// Cible d'un lien Spotify, sous l'une de ses deux formes.
#[derive(Debug, PartialEq, Eq)]
pub enum Target {
    Page(Route),
    Track(String),
    Episode(String),
}

pub fn target(text: &str) -> Option<Target> {
    let text = text.trim();
    let path = match text.split_once("open.spotify.com/") {
        Some((_, path)) => path.split(['?', '#']).next()?.replace('/', ":"),
        None => text.strip_prefix("spotify:")?.to_owned(),
    };
    let mut parts = path.split(':').filter(|part| !part.starts_with("intl-") && !part.is_empty());
    let (kind, id) = (parts.next()?, parts.next()?.to_owned());
    if !id.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
        return None;
    }
    Some(match kind {
        "track" => Target::Track(id),
        "episode" => Target::Episode(id),
        "playlist" => Target::Page(Route::Playlist(id)),
        "album" => Target::Page(Route::Album(id)),
        "artist" => Target::Page(Route::Artist(id)),
        "show" => Target::Page(Route::Show(id)),
        "audiobook" => Target::Page(Route::Book(id)),
        _ => return None,
    })
}

impl Search {
    fn begin(&mut self, cx: &mut Cx, text: &str) {
        let results = match (target(text), self.tab) {
            (Some(Target::Page(route)), _) => {
                // Le lien collé a servi : revenir ici ne doit pas y renvoyer aussitôt.
                self.text.clear();
                return cx.go(route);
            }
            (Some(Target::Track(id)), _) => Results::One(cx.core.fetch(|api| async move { api.track(&id).await })),
            (Some(Target::Episode(id)), _) => Results::One(cx.core.fetch(|api| async move { api.episode(&id).await })),
            (None, Tab::All) => {
                let text = text.to_owned();
                Results::All(cx.core.fetch(|api| async move { api.search(&text).await }))
            }
            (None, Tab::Tracks) => Results::Tracks(Chunks::default()),
            (None, Tab::Episodes) => Results::Episodes(Chunks::default()),
            (None, Tab::Cards(kind)) => Results::Cards(kind, Chunks::default()),
        };
        self.coming = Some((text.to_owned(), self.tab, results));
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let wanted = self.text.trim().to_owned();
        let now = ui.input(|input| input.time);
        if self.settling.0 != wanted {
            self.settling = (wanted.clone(), now);
        }
        if wanted.is_empty() {
            (self.shown, self.coming) = (None, None);
            return explore(ui, cx);
        }
        let mut chosen = self.tab;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
            for (tab, label) in TABS {
                if chip(ui, label, self.tab == tab).clicked() {
                    chosen = tab;
                }
            }
        });
        self.tab = chosen;
        let quiet = now - self.settling.1;
        let asked = self.coming.as_ref().or(self.shown.as_ref()).is_some_and(|(text, tab, _)| *text == wanted && *tab == self.tab);
        if !asked {
            if quiet >= TYPING {
                self.begin(cx, &wanted);
            } else {
                ui.ctx().request_repaint_after(Duration::from_secs_f64(TYPING - quiet));
            }
        }
        self.remember(ui, cx, &wanted, quiet);

        if let Some((text, _, results)) = &mut self.coming {
            advance(cx, text, results);
            if !results.waiting() || self.shown.is_none() {
                self.shown = self.coming.take();
            }
        }
        let Some((text, _, results)) = &mut self.shown else { return widgets::skeleton(ui, 8) };
        let (mut retry, mut next) = (false, None);
        match results {
            Results::All(found) => retry = loaded(ui, found, |ui, found| next = everything(ui, cx, text, found)),
            Results::One(track) => {
                retry = loaded(ui, track, |ui, track| {
                    heading(ui, "Lien Spotify");
                    list(ui, cx, "lien", std::slice::from_ref(track), None, false);
                });
            }
            Results::Tracks(chunks) => {
                let load = tracks_of(cx, text);
                if chunks.show(ui, &load) {
                    ui.add_space(12.0);
                    let revision = chunks.revision;
                    let list = List {
                        salt: "titres",
                        tracks: &chunks.items,
                        context: None,
                        numbered: false,
                        origin: Origin::Elsewhere,
                        sortable: false,
                        revision,
                    };
                    list.show(ui, cx);
                    end(ui, text, chunks, &load);
                }
            }
            Results::Episodes(chunks) => {
                let load = episodes_of(cx, text);
                if chunks.show(ui, &load) {
                    ui.add_space(12.0);
                    shows::episodes(ui, cx, "épisodes", &chunks.items, None);
                    end(ui, text, chunks, &load);
                }
            }
            Results::Cards(kind, chunks) => {
                let load = cards_of(cx, text, *kind);
                if chunks.show(ui, &load) {
                    ui.add_space(16.0);
                    cards(ui, cx, "cartes", &chunks.items, false);
                    end(ui, text, chunks, &load);
                }
            }
        }
        if let Some(tab) = next {
            self.tab = tab;
        }
        if retry {
            (self.shown, self.coming) = (None, None);
        }
    }

    /// Un texte laissé quelques secondes a servi : il rejoint les recherches récentes.
    fn remember(&self, ui: &Ui, cx: &Cx, wanted: &str, quiet: f64) {
        if quiet < KEPT_AFTER {
            return ui.ctx().request_repaint_after(Duration::from_secs_f64(KEPT_AFTER - quiet));
        }
        let known = &cx.state.session.preferences.searches;
        if known.first().is_none_or(|first| first != wanted) && wanted.chars().count() > 1 && target(wanted).is_none() {
            cx.prefer(|preferences| {
                preferences.searches.retain(|text| text != wanted);
                preferences.searches.insert(0, wanted.to_owned());
                preferences.searches.truncate(REMEMBERED);
            });
        }
    }
}

fn advance(cx: &Cx, text: &str, results: &mut Results) {
    match results {
        Results::Tracks(chunks) => chunks.poll(tracks_of(cx, text)),
        Results::Episodes(chunks) => chunks.poll(episodes_of(cx, text)),
        Results::Cards(kind, chunks) => chunks.poll(cards_of(cx, text, *kind)),
        Results::All(_) | Results::One(_) => {}
    }
}

fn tracks_of<'a>(cx: &Cx<'a>, text: &'a str) -> impl Fn(u32) -> Remote<Page<Track>> + use<'a> {
    let core = cx.core;
    move |at| {
        let text = text.to_owned();
        core.fetch(move |api| async move { api.search_tracks(&text, at).await })
    }
}

fn episodes_of<'a>(cx: &Cx<'a>, text: &'a str) -> impl Fn(u32) -> Remote<Page<Episode>> + use<'a> {
    let core = cx.core;
    move |at| {
        let text = text.to_owned();
        core.fetch(move |api| async move { api.search_episodes(&text, at).await })
    }
}

fn cards_of<'a>(cx: &Cx<'a>, text: &'a str, kind: Kind) -> impl Fn(u32) -> Remote<Page<Card>> + use<'a> {
    let core = cx.core;
    move |at| {
        let text = text.to_owned();
        core.fetch(move |api| async move { api.search_cards(&text, kind, at).await })
    }
}

fn end<T: Clone>(ui: &mut Ui, text: &str, chunks: &mut Chunks<T>, load: impl Fn(u32) -> Remote<Page<T>>) {
    if chunks.items.is_empty() {
        return nothing(ui, text);
    }
    chunks.more(ui, load);
}

fn nothing(ui: &mut Ui, text: &str) {
    empty(ui, &format!("Rien pour « {text} »"), "Vérifie l'orthographe ou essaie avec moins de mots.");
}

/// Onglet « Tout ». Rend l'onglet que l'utilisateur veut ouvrir.
fn everything(ui: &mut Ui, cx: &mut Cx, text: &str, found: &Found) -> Option<Tab> {
    let mut next = None;
    let groups = [
        (Tab::Cards(Kind::Artist), "Artistes", &found.artists),
        (Tab::Cards(Kind::Album), "Albums", &found.albums),
        (Tab::Cards(Kind::Playlist), "Playlists", &found.playlists),
        (Tab::Cards(Kind::Show), "Podcasts", &found.shows),
        (Tab::Cards(Kind::Book), "Livres audio", &found.books),
    ];
    if found.tracks.is_empty() && found.episodes.is_empty() && groups.iter().all(|(_, _, cards)| cards.is_empty()) {
        nothing(ui, text);
        return None;
    }
    if let Some(card) = best(text, found) {
        heading(ui, "Meilleur résultat");
        best_card(ui, cx, card);
    }
    if !found.tracks.is_empty() {
        if heading_more(ui, "Titres", "Tout voir") {
            next = Some(Tab::Tracks);
        }
        list(ui, cx, "titres", &found.tracks[..found.tracks.len().min(5)], None, false);
    }
    for (tab, title, items) in groups {
        if !items.is_empty() {
            if heading_more(ui, title, "Tout voir") {
                next = Some(tab);
            }
            cards(ui, cx, title, items, true);
        }
    }
    if !found.episodes.is_empty() {
        if heading_more(ui, "Épisodes", "Tout voir") {
            next = Some(Tab::Episodes);
        }
        shows::episodes(ui, cx, "épisodes", &found.episodes[..found.episodes.len().min(3)], None);
    }
    next
}

/// L'élément qui porte exactement ce nom, l'artiste d'abord ; à défaut, le premier artiste dont le nom commence ainsi.
fn best<'a>(text: &str, found: &'a Found) -> Option<&'a Card> {
    let wanted = text.to_lowercase();
    let all = || found.artists.iter().chain(&found.albums).chain(&found.playlists).chain(&found.shows).chain(&found.books);
    all()
        .find(|card| card.name.to_lowercase() == wanted)
        .or_else(|| found.artists.first().filter(|artist| artist.name.to_lowercase().starts_with(&wanted)))
}

fn best_card(ui: &mut Ui, cx: &mut Cx, card: &Card) {
    let (id, space) = ui.allocate_space(vec2(ui.available_width(), 132.0));
    let rect = space.with_max_x(space.right().min(space.left() + 460.0));
    let open = ui.interact(rect, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    open.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("Ouvrir {}", card.name)));
    let hover = ui.ctx().animate_bool_with_time(id.with("survol"), open.contains_pointer(), QUICK);
    ui.painter().rect_filled(rect, 16, mix(RAISED.gamma_multiply(0.8), LINE, hover));
    widgets::focus_ring(ui, &open, rect, 16);
    let art = Rect::from_center_size(pos2(rect.left() + 66.0, rect.center().y), vec2(100.0, 100.0));
    picture(ui, cx, art, card, Size::Medium, 10.0);
    let left = art.right() + 18.0;
    let width = rect.right() - left - 64.0;
    paint_line(ui, pos2(left, rect.center().y - 12.0), &card.name, title(24.0), TEXT, width);
    paint_line(ui, pos2(left, rect.center().y + 18.0), kind_name(card.kind), body(14.0), SOFT, width);
    let play = pos2(rect.right() - 36.0, rect.center().y);
    if IconButton::new(icons::PLAY_FILLED, &format!("Lancer {}", card.name))
        .size(24.0)
        .lit(true, MUSIC)
        .show(ui, play, id.with("lire"))
        .clicked()
    {
        play_card(cx, card);
    } else if open.clicked() {
        cx.go(card_route(card));
    }
}

/// Avant toute recherche : les dernières, puis les genres.
fn explore(ui: &mut Ui, cx: &mut Cx) {
    let recent = cx.state.session.preferences.searches.clone();
    if !recent.is_empty() {
        if heading_more(ui, "Recherches récentes", "Effacer") {
            cx.prefer(|preferences| preferences.searches.clear());
        }
        ui.scope(|ui| {
            ui.set_max_width(ui.available_width().min(520.0));
            ui.spacing_mut().item_spacing.y = 2.0;
            for text in recent.iter().take(6) {
                if menu_item(ui, icons::HISTORY, text, false) {
                    cx.asks.push(Ask::Search(text.clone()));
                }
            }
        });
    }
    heading(ui, "Explorer par genre");
    ui.add_space(4.0);
    const GAP: f32 = 12.0;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let columns = ((ui.available_width() / 190.0) as usize).max(2);
    #[allow(clippy::cast_precision_loss)]
    let width = (ui.available_width() + GAP) / columns as f32 - GAP;
    let id = ui.scope_id().with("genres");
    widgets::visible_rows(ui, GENRES.len().div_ceil(columns), 64.0 + GAP, |ui, line, rect| {
        for (column, (name, genre)) in GENRES.iter().skip(line * columns).take(columns).enumerate() {
            #[allow(clippy::cast_precision_loss)]
            let left = rect.left() + (width + GAP) * column as f32;
            let tile = Rect::from_min_size(pos2(left, rect.top()), vec2(width, 64.0));
            let response = ui.interact(tile, id.with(name), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            response.widget_info(|| WidgetInfo::labeled(Role::Button, true, *name));
            let hover = ui.ctx().animate_bool_with_time(id.with((name, "survol")), response.hovered(), QUICK);
            ui.painter().rect_filled(tile, 12, mix(RAISED, LINE, hover));
            widgets::focus_ring(ui, &response, tile, 12);
            paint_line(ui, pos2(tile.left() + 16.0, tile.center().y), name, strong(16.0), TEXT, width - 30.0);
            if response.clicked() {
                cx.asks.push(Ask::Search(format!("genre:\"{genre}\"")));
            }
        }
    });
    ui.add_space(10.0);
    widgets::hint(ui, "Tu peux aussi coller ici un lien Spotify pour l'ouvrir.");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ouvre_les_liens_spotify() {
        let page = |route| Some(Target::Page(route));
        assert_eq!(target("https://open.spotify.com/intl-fr/album/4aawy?si=x"), page(Route::Album("4aawy".into())));
        assert_eq!(target("spotify:playlist:37i9d"), page(Route::Playlist("37i9d".into())));
        assert_eq!(target(" https://open.spotify.com/track/7ouMY "), Some(Target::Track("7ouMY".into())));
        for other in ["daft punk", "https://exemple.fr/track/a", "spotify:track:../me", "https://open.spotify.com/user/abel"] {
            assert_eq!(target(other), None, "{other}");
        }
    }
}
