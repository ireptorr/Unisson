//! Pages d'une playlist, des titres likés, d'un album et d'un artiste.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use eframe::egui::{CursorIcon, Direction, Frame, Label, Margin, Popup, Rect, RichText, Role, Sense, Shape, Ui, WidgetInfo, pos2, vec2};
use unisson_core::model::{Album as AlbumData, Card, Group, Kind, Named, Page, Playlist as PlaylistData, Track};
use unisson_core::{ArtistMore, ArtistPick, Command, Concert, LIKED, Merch, Remote, SpotifyJamStep};

use super::Chunks;
use crate::cards::{action_row, big_name, card_menu, card_route, cards, page_head, picture, rail};
use crate::cx::Cx;
use crate::dialogs::Dialog;
use crate::format::{big, count, iso_date, long_duration};
use crate::icons;
use crate::pictures::Size;
use crate::side::{about, facts};
use crate::theme::{LINE, SOFT, WELL, body, music, strong, title};
use crate::tracks::{Change, List, Origin, ROW, Row, Table, artist_routes, list, reorder, row};
use crate::widgets::{self, Tone, button, chip, empty, heading, heading_more, loaded, menu, menu_item, menu_separator, round_button, soft};

/// Bouton d'enregistrement : il se tait tant qu'on ne sait pas si l'élément est déjà gardé.
pub struct Saved {
    remote: Remote<Vec<bool>>,
    /// Choix fait ici, montré sans attendre, et le nombre de refus de Spotify à ce moment-là.
    changed: Option<(bool, u64)>,
}

impl Saved {
    pub fn new(cx: &Cx, uri: String) -> Self {
        Self { remote: cx.core.fetch(|api| async move { api.saved(&[uri]).await }), changed: None }
    }

    fn ui(&mut self, ui: &mut Ui, cx: &Cx, card: &Card, on: &str, off: &str) {
        let known = self.remote.get().and_then(Result::ok).and_then(|saved| saved.first().copied());
        let Some(saved) = self.changed.filter(|(_, refusals)| *refusals == cx.state.refusals).map(|(saved, _)| saved).or(known) else {
            return;
        };
        let clicked = if card.kind == Kind::Artist {
            button(ui, if saved { on } else { off }, Tone::Quiet).clicked()
        } else {
            let (yes, no) =
                if card.uri.contains(":track:") { (icons::HEART_FILLED, icons::HEART) } else { (icons::CIRCLE_CHECK, icons::CIRCLE_PLUS) };
            let (icon, label) = if saved { (yes, on) } else { (no, off) };
            let (id, rect) = ui.allocate_space(vec2(42.0, 42.0));
            widgets::IconButton::new(icon, label).size(28.0).lit(saved, music()).show(ui, rect.center(), id).clicked()
        };
        if clicked {
            self.changed = Some((!saved, cx.state.refusals));
            cx.send(Command::Save { uri: card.uri.clone(), name: card.name.clone(), saved: !saved });
        }
    }

    pub fn keep(&mut self, ui: &mut Ui, cx: &Cx, card: &Card) {
        self.ui(ui, cx, card, "Retirer de la bibliothèque", "Enregistrer");
    }

    pub fn like(&mut self, ui: &mut Ui, cx: &Cx, card: &Card) {
        self.ui(ui, cx, card, "Retirer des titres likés", "Ajouter aux titres likés");
    }

    pub fn follow(&mut self, ui: &mut Ui, cx: &Cx, card: &Card) {
        self.ui(ui, cx, card, "Ne plus suivre", "Suivre");
    }
}

/// Lire, puis lire dans le désordre. Le premier met en pause ce qu'il a lancé.
pub fn play_buttons(ui: &mut Ui, cx: &Cx, tracks: &[Track], uri: Option<&str>) {
    let player = &cx.state.player;
    let here = uri.is_some() && player.context.as_deref() == uri && player.track.is_some();
    let label = match (here, player.paused) {
        (true, false) => "Mettre en pause",
        (true, true) => "Reprendre",
        (false, _) => "Lire",
    };
    let (id, rect) = ui.allocate_space(vec2(58.0, 58.0));
    if widgets::play_circle(ui, rect.center(), 27.0, id, label, here && !player.paused).clicked() {
        cx.send(if here { Command::Toggle } else { Command::PlayAll { tracks: Arc::from(tracks), context: uri.map(str::to_owned) } });
    }
    ui.add_space(4.0);
    let (id, rect) = ui.allocate_space(vec2(42.0, 42.0));
    if widgets::IconButton::new(icons::SHUFFLE, "Lire dans le désordre").size(25.0).show(ui, rect.center(), id).clicked() {
        cx.send(Command::PlayShuffled { tracks: Arc::from(tracks), context: uri.map(str::to_owned) });
    }
}

/// Le bout de la rangée des actions.
fn right(ui: &mut Ui, content: impl FnOnce(&mut Ui)) {
    ui.with_layout(eframe::egui::Layout::right_to_left(eframe::egui::Align::Center), content);
}

/// Points de suspension d'un en-tête : les actions propres à la page, puis celles de toute carte.
pub fn more_menu(ui: &mut Ui, cx: &mut Cx, card: &Card, own: impl FnOnce(&mut Ui, &mut Cx)) {
    let more = round_button(ui, icons::ELLIPSIS, &format!("Options de {}", card.name), false, SOFT);
    menu(Popup::menu(&more), |ui| {
        own(ui, cx);
        card_menu(ui, cx, card);
    });
}

fn queue_all(ui: &mut Ui, cx: &Cx, tracks: &[Track]) {
    if !tracks.is_empty() && menu_item(ui, icons::LIST_PLUS, "Ajouter à la file", false) {
        cx.send(Command::EnqueueAll(Arc::from(tracks)));
    }
}

fn copy_to_playlist(ui: &mut Ui, cx: &mut Cx, tracks: &[Track]) {
    if !tracks.is_empty() && menu_item(ui, icons::PLUS, "Ajouter à une autre playlist", false) {
        let dialog = Dialog::pick_playlist(cx, Arc::from(tracks));
        cx.open(dialog);
    }
}

fn total_length(tracks: &[Track]) -> String {
    long_duration(Duration::from_millis(tracks.iter().map(|track| track.duration_ms).sum()))
}

fn apply(chunks: &mut Chunks<Track>, change: Change) -> Option<(Vec<usize>, usize)> {
    match change {
        Change::Removed(uris) => {
            chunks.remove(|track| uris.contains(&track.uri));
            None
        }
        Change::Moved { from, before } => {
            // Lâchés à leur place : rien ne bouge.
            let still =
                from.iter().enumerate().all(|(rank, row)| *row == from[0] + rank) && (from[0]..=from[0] + from.len()).contains(&before);
            if still {
                return None;
            }
            chunks.change(|tracks| reorder(tracks, &from, before));
            Some((from, before))
        }
    }
}

// --- Playlist ------------------------------------------------------------------

pub struct Playlist {
    id: String,
    data: Remote<PlaylistData>,
    /// Gardée à l'écran pendant une relecture.
    shown: Option<Arc<PlaylistData>>,
    tracks: Chunks<Track>,
    table: Table,
    saved: Saved,
    seen: (u64, u64),
    /// Titres lus par la connexion des Jams, quand l'API officielle les refuse.
    inside: Option<Remote<Vec<Track>>>,
    ideas: Option<Remote<Vec<Track>>>,
    /// Idées déjà ajoutées.
    taken: Vec<String>,
}

fn read_playlist(cx: &Cx, id: &str) -> Remote<PlaylistData> {
    let id = id.to_owned();
    cx.core.fetch(|api| async move { api.playlist(&id).await })
}

impl Playlist {
    pub fn new(cx: &Cx, id: &str) -> Self {
        Self {
            id: id.to_owned(),
            data: read_playlist(cx, id),
            shown: None,
            tracks: Chunks::default(),
            table: Table::default(),
            saved: Saved::new(cx, format!("spotify:playlist:{id}")),
            seen: (cx.state.library, cx.state.contents),
            inside: None,
            ideas: None,
            taken: Vec::new(),
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let versions = (cx.state.library, cx.state.contents);
        if self.seen.0 != versions.0 {
            self.data = read_playlist(cx, &self.id);
        }
        if self.seen.1 != versions.1 {
            self.tracks.reload();
        }
        self.seen = versions;
        if let Some(Ok(playlist)) = self.data.get() {
            self.shown = Some(playlist);
        }
        if let Some(playlist) = self.shown.clone() {
            self.page(ui, cx, &playlist);
        } else if loaded(ui, &self.data, |_, _| {}) {
            *self = Self::new(cx, &self.id);
        }
    }

    fn page(&mut self, ui: &mut Ui, cx: &mut Cx, playlist: &PlaylistData) {
        let Self { id, tracks, table, saved, inside, ideas, taken, .. } = self;
        let card = &playlist.card;
        let mut meta = vec![card.detail.clone()];
        if tracks.ready() {
            meta.push(count(tracks.total, "titre"));
            if tracks.complete() && !tracks.items.is_empty() {
                meta.push(total_length(&tracks.items));
            }
        }
        let kind = match (playlist.collaborative, playlist.mine, playlist.public) {
            (true, ..) => "Playlist à plusieurs",
            (_, true, false) => "Playlist privée",
            _ => "Playlist",
        };
        page_head(
            ui,
            cx,
            card,
            kind,
            |ui, _| soft(ui, &facts(&meta)),
            |ui, cx| {
                let empty = tracks.complete() && tracks.items.is_empty();
                ui.add_enabled_ui(!empty, |ui| play_buttons(ui, cx, &tracks.items, Some(&card.uri)));
                if playlist.mine {
                    if round_button(ui, icons::PENCIL, "Modifier la playlist", false, SOFT).clicked() {
                        cx.open(Dialog::edit_playlist(playlist));
                    }
                } else {
                    saved.keep(ui, cx, card);
                }
                more_menu(ui, cx, card, |ui, cx| {
                    queue_all(ui, cx, &tracks.items);
                    copy_to_playlist(ui, cx, &tracks.items);
                    menu_separator(ui);
                });
                right(ui, |ui| table.tools(ui, cx));
            },
        );
        if !playlist.description.trim().is_empty() {
            ui.add_space(4.0);
            about(ui, playlist.description.trim());
        }
        ui.add_space(10.0);
        // Spotify montre tout, sauf les playlists qu'il compose lui-même.
        if !playlist.editable && !tracks.ready() && tracks.failure.is_some() {
            return made_by_spotify(ui, cx, card, inside);
        }
        let core = cx.core;
        let load = |at| {
            let id = id.clone();
            core.fetch(move |api| async move { api.playlist_tracks(&id, at).await })
        };
        if !tracks.show(ui, load) {
            return;
        }
        if tracks.items.is_empty() {
            return empty(
                ui,
                "Cette playlist est vide",
                "Ajoute des titres depuis leur menu, ou dépose-les sur elle dans la colonne de gauche.",
            );
        }
        let origin = if playlist.editable { Origin::Playlist(id) } else { Origin::Elsewhere };
        if let Some(change) = table.show(ui, cx, tracks, Some(&card.uri), origin, load)
            && let Some((from, before)) = apply(tracks, change)
        {
            cx.send(Command::MoveInPlaylist { playlist: id.clone(), from, before });
        }
        if playlist.editable && tracks.complete() {
            suggestions(ui, cx, card, &tracks.items, ideas, taken);
        }
    }
}

/// Les playlists que Spotify compose : l'API officielle en cache les titres, la connexion des Jams les donne.
fn made_by_spotify(ui: &mut Ui, cx: &mut Cx, card: &Card, inside: &mut Option<Remote<Vec<Track>>>) {
    if matches!(cx.state.spotify_jam.step, SpotifyJamStep::Ready | SpotifyJamStep::Busy) {
        let uri = card.uri.clone();
        let tracks = inside.get_or_insert_with(|| cx.core.discover(|discover| async move { discover.contents(&uri).await }));
        match tracks.get() {
            None => return widgets::skeleton(ui, 8),
            Some(Ok(tracks)) if !tracks.is_empty() => return list(ui, cx, "titres", &tracks, Some(&card.uri), false),
            Some(_) => {}
        }
    }
    empty(
        ui,
        "Spotify garde cette liste pour lui",
        "Il ne montre pas aux autres applications les titres des playlists qu'il compose. Tu peux quand même la lire.",
    );
    if cx.state.spotify_jam.step == SpotifyJamStep::Off || cx.state.spotify_jam.step == SpotifyJamStep::LoggedOut {
        ui.add_space(10.0);
        super::home::connect(ui, cx);
    }
}

const IDEAS: usize = 8;

/// Des titres qui iraient bien dans la playlist, à ajouter d'un clic.
fn suggestions(ui: &mut Ui, cx: &mut Cx, card: &Card, tracks: &[Track], ideas: &mut Option<Remote<Vec<Track>>>, taken: &mut Vec<String>) {
    if !cx.state.session.preferences.discover {
        return;
    }
    if ideas.is_none() {
        // Une longue playlist ne demande rien tant qu'on n'arrive pas au bout.
        if ui.cursor().top() > ui.clip_rect().bottom() + 300.0 {
            return;
        }
        let (uri, artist) = (card.uri.clone(), favorite(tracks));
        *ideas = Some(cx.core.discover(|discover| async move { discover.radio(&uri, artist.as_ref()).await }));
    }
    let Some(Ok(found)) = ideas.as_ref().and_then(Remote::get) else { return };
    let new: Vec<&Track> = found
        .iter()
        .filter(|track| !taken.contains(&track.uri) && !tracks.iter().any(|known| known.uri == track.uri))
        .take(IDEAS)
        .collect();
    if new.is_empty() {
        return;
    }
    ui.add_space(14.0);
    if heading_more(ui, "Titres recommandés", "D'autres idées") {
        taken.extend(new.iter().map(|track| track.uri.clone()));
        return;
    }
    let id = ui.scope_id().with("idées");
    widgets::visible_rows(ui, new.len(), ROW, |ui, index, rect| {
        let track = new[index];
        let line = rect.with_max_x(rect.right() - 104.0);
        if row(ui, cx, line, id.with(&track.uri), &Row { track, number: None, note: None, entry: None, place: index, beside: false }) {
            cx.send(Command::Play { tracks: Arc::from([track.clone()]), start: 0, context: None });
        }
        let place = Rect::from_center_size(pos2(rect.right() - 48.0, rect.center().y), vec2(96.0, 36.0));
        let mut side = ui.new_child(eframe::egui::UiBuilder::new().max_rect(place).id_salt(("ajouter", index)));
        if button(&mut side, "Ajouter", Tone::Quiet).clicked() {
            taken.push(track.uri.clone());
            cx.send(Command::AddToPlaylist {
                playlist: card.id.clone(),
                playlist_name: card.name.clone(),
                tracks: Arc::from([track.clone()]),
                twice: false,
            });
        }
    });
}

/// L'artiste le plus présent.
fn favorite(tracks: &[Track]) -> Option<Named> {
    let mut counts: HashMap<&str, (usize, &Named)> = HashMap::new();
    for artist in tracks.iter().filter_map(|track| track.artists.first()) {
        counts.entry(&artist.name).or_insert((0, artist)).0 += 1;
    }
    counts.into_values().max_by_key(|(count, artist)| (*count, std::cmp::Reverse(&artist.name))).map(|(_, artist)| artist.clone())
}

// --- Titres likés ----------------------------------------------------------------

pub struct Liked {
    tracks: Chunks<Track>,
    table: Table,
    seen: u64,
    /// Cœurs changés ailleurs dans l'interface, déjà pris en compte.
    hearts: u64,
}

impl Liked {
    pub fn new(cx: &Cx) -> Self {
        Self { tracks: Chunks::default(), table: Table::default(), seen: cx.state.library, hearts: cx.hearts.changes() }
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        if std::mem::replace(&mut self.seen, cx.state.library) != cx.state.library {
            self.tracks.reload_top(|a, b| a.uri == b.uri);
        }
        if std::mem::replace(&mut self.hearts, cx.hearts.changes()) != cx.hearts.changes()
            && self.tracks.items.iter().any(|track| cx.hearts.gone(&track.uri))
        {
            // Un cœur retiré sort le titre de la liste sans attendre Spotify.
            self.tracks.remove(|track| cx.hearts.gone(&track.uri));
        }
        let core = cx.core;
        let load = |at| -> Remote<Page<Track>> { core.fetch(move |api| async move { api.liked(at).await }) };
        let head = Card {
            kind: Kind::Playlist,
            id: String::new(),
            uri: LIKED.to_owned(),
            name: "Titres likés".to_owned(),
            detail: String::new(),
            image: None,
            date: String::new(),
        };
        let who = cx.shelf.me().map(|me| me.name.clone()).unwrap_or_default();
        let many = if self.tracks.ready() { count(self.tracks.total, "titre") } else { String::new() };
        page_head(
            ui,
            cx,
            &head,
            "Playlist",
            |ui, _| soft(ui, &facts(&[who, many])),
            |ui, cx| {
                let empty = self.tracks.complete() && self.tracks.items.is_empty();
                ui.add_enabled_ui(!empty, |ui| play_buttons(ui, cx, &self.tracks.items, Some(LIKED)));
                right(ui, |ui| self.table.tools(ui, cx));
            },
        );
        ui.add_space(10.0);
        if !self.tracks.show(ui, load) {
            return;
        }
        if self.tracks.items.is_empty() {
            return empty(ui, "Rien ici pour l'instant", "Le cœur, à côté du titre en lecture, les garde ici.");
        }
        if let Some(change) = self.table.show(ui, cx, &mut self.tracks, Some(LIKED), Origin::Liked, load) {
            apply(&mut self.tracks, change);
        }
    }
}

// --- Album -------------------------------------------------------------------------

pub struct Album {
    id: String,
    data: Remote<AlbumData>,
    saved: Saved,
    /// Autres albums de l'artiste principal.
    others: Option<Remote<Page<Card>>>,
    /// Nombre d'écoutes de chaque titre, avec la connexion des Jams.
    plays: Remote<HashMap<String, u64>>,
}

impl Album {
    pub fn new(cx: &Cx, id: &str) -> Self {
        let (wanted, counted) = (id.to_owned(), id.to_owned());
        Self {
            id: id.to_owned(),
            plays: cx.core.discover(|discover| async move { discover.album_plays(&counted).await }),
            data: cx.core.fetch(|api| async move { api.album(&wanted).await }),
            saved: Saved::new(cx, format!("spotify:album:{id}")),
            others: None,
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let Self { data, saved, others, plays, .. } = self;
        let retry = loaded(ui, data, |ui, album| {
            let card = &album.card;
            let year = card.date.get(..4).unwrap_or_default().to_owned();
            let numbers = facts(&[year, count(album.tracks.len(), "titre"), total_length(&album.tracks)]);
            let meta = |ui: &mut Ui, cx: &mut Cx| {
                soft(ui, &numbers);
                let rect = ui.available_rect_before_wrap();
                let left = pos2(rect.left(), ui.min_rect().center().y);
                let id = ui.scope_id().with("artistes");
                widgets::links(ui, cx, left, rect.width(), 14.5, id, &artist_routes(&album.artists, false));
            };
            page_head(ui, cx, card, album.kind, meta, |ui, cx| {
                play_buttons(ui, cx, &album.tracks, Some(&card.uri));
                saved.keep(ui, cx, card);
                more_menu(ui, cx, card, |ui, cx| {
                    queue_all(ui, cx, &album.tracks);
                    copy_to_playlist(ui, cx, &album.tracks);
                    menu_separator(ui);
                });
            });
            ui.add_space(12.0);
            let plays = plays.get().and_then(Result::ok).filter(|plays| !plays.is_empty());
            discs(ui, cx, album, plays.as_deref());

            ui.add_space(18.0);
            if !card.date.is_empty() {
                soft(ui, &format!("Sorti : {}", iso_date(&card.date)));
            }
            for line in album.copyrights.iter().chain(Some(&album.label).filter(|label| !label.is_empty() && album.copyrights.is_empty())) {
                ui.label(RichText::new(line).font(body(12.0)).color(SOFT));
            }

            let Some(artist) = album.artists.iter().find(|artist| artist.id.is_some()) else { return };
            let others = others.get_or_insert_with(|| {
                let id = artist.id.clone().unwrap_or_default();
                cx.core.fetch(|api| async move { api.discography(&id, Group::Albums, 0).await })
            });
            // Un supplément : s'il échoue, la page reste entière sans lui.
            if let Some(Ok(page)) = others.get() {
                let rest: Vec<Card> = page.items.iter().filter(|other| other.id != card.id).cloned().collect();
                if !rest.is_empty() {
                    heading(ui, &format!("Plus de {}", artist.name));
                    cards(ui, cx, "autres", &rest, true);
                }
            }
        });
        if retry {
            *self = Self::new(cx, &self.id);
        }
    }
}

fn plays_of(count: Option<u64>) -> String {
    count.filter(|count| *count > 0).map(big).unwrap_or_default()
}

/// Un album de plusieurs disques les sépare. La liste reste une seule : la lecture les enchaîne.
fn discs(ui: &mut Ui, cx: &mut Cx, album: &AlbumData, plays: Option<&HashMap<String, u64>>) {
    let context = Some(album.card.uri.as_str());
    let show = |ui: &mut Ui, cx: &mut Cx, salt: &str, tracks: &[Track]| {
        let notes: Option<Vec<String>> = plays.map(|plays| tracks.iter().map(|track| plays_of(plays.get(&track.uri).copied())).collect());
        let list = List {
            salt,
            tracks,
            context,
            numbered: true,
            origin: Origin::Elsewhere,
            sortable: false,
            revision: tracks.len() as u64,
            notes: notes.as_deref(),
        };
        list.show(ui, cx);
    };
    let last = album.tracks.last().map_or(1, |track| track.disc);
    if last <= 1 {
        return show(ui, cx, "titres", &album.tracks);
    }
    for disc in 1..=last {
        let tracks: Vec<Track> = album.tracks.iter().filter(|track| track.disc == disc).cloned().collect();
        let (_, rect) = ui.allocate_space(vec2(ui.available_width(), ROW * 0.7));
        widgets::paint_icon(ui, pos2(rect.left() + 28.0, rect.center().y), icons::DISC_3, 16.0, SOFT);
        widgets::paint_line(ui, pos2(rect.left() + 62.0, rect.center().y), &format!("Disque {disc}"), strong(13.5), SOFT, 200.0);
        show(ui, cx, &format!("disque-{disc}"), &tracks);
    }
}

// --- Artiste -----------------------------------------------------------------------

const GROUPS: [(Group, &str); 4] = [
    (Group::Albums, "Albums"),
    (Group::Singles, "Singles et EP"),
    (Group::Compilations, "Compilations"),
    (Group::AppearsOn, "Apparaît sur"),
];
const POPULAR: usize = 5;

pub struct Artist {
    id: String,
    data: Remote<Card>,
    saved: Saved,
    more: Remote<ArtistMore>,
    popular: Option<Remote<Vec<Track>>>,
    all_popular: bool,
    whole_story: bool,
    group: usize,
    discography: [Chunks<Card>; 4],
    concerts: Remote<Vec<Concert>>,
    all_concerts: bool,
}

impl Artist {
    pub fn new(cx: &Cx, id: &str) -> Self {
        let (wanted, more, live) = (id.to_owned(), id.to_owned(), id.to_owned());
        Self {
            id: id.to_owned(),
            data: cx.core.fetch(|api| async move { api.artist(&wanted).await }),
            saved: Saved::new(cx, format!("spotify:artist:{id}")),
            more: cx.core.discover(|discover| async move { discover.artist(&more).await }),
            popular: None,
            all_popular: false,
            whole_story: false,
            group: 0,
            discography: std::array::from_fn(|_| Chunks::default()),
            concerts: cx.core.discover(|discover| async move { discover.artist_concerts(&live).await }),
            all_concerts: false,
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let Self { id, data, saved, more, popular, all_popular, whole_story, group, discography, concerts, all_concerts } = self;
        let more = more.get().and_then(Result::ok);
        let retry = loaded(ui, data, |ui, card| {
            debug_assert_eq!(card.kind, Kind::Artist);
            artist_head(ui, cx, card, more.as_deref(), saved);
            popular_tracks(ui, cx, card, more.as_deref(), popular, all_popular);
            if let Some(pick) = more.as_ref().and_then(|more| more.pick.as_ref()) {
                picked(ui, cx, card, pick);
            }
            heading(ui, "Discographie");
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                for (index, (_, label)) in GROUPS.iter().enumerate() {
                    if chip(ui, label, *group == index).clicked() {
                        *group = index;
                    }
                }
            });
            ui.add_space(10.0);
            let core = cx.core;
            let (kind, label) = GROUPS[*group];
            let load = |at| {
                let id = id.clone();
                core.fetch(move |api| async move { api.discography(&id, kind, at).await })
            };
            let list = &mut discography[*group];
            if list.show(ui, load) {
                if list.items.is_empty() {
                    empty(ui, "Rien dans cette partie", "Regarde dans les autres onglets.");
                } else {
                    cards(ui, cx, label, &list.items, false);
                    list.more(ui, load);
                }
            }
            // Un supplément : un artiste sans date, ou un refus, ne montre rien.
            if let Some(Ok(dates)) = concerts.get() {
                super::concerts::tour(ui, cx, &dates, all_concerts);
            }
            if let Some(more) = &more {
                for (salt, title, list) in [
                    ("de-lui", "Playlists de l'artiste", &more.playlists),
                    ("avec-lui", "Avec cet artiste", &more.featured),
                    ("découvert", "Découvert sur", &more.discovered),
                ] {
                    if !list.is_empty() {
                        heading(ui, title);
                        cards(ui, cx, salt, list, true);
                    }
                }
                if !more.merch.is_empty() {
                    shop(ui, cx, &more.merch);
                }
                if !more.related.is_empty() {
                    heading(ui, "Les fans écoutent aussi");
                    cards(ui, cx, "proches", &more.related, true);
                }
                story(ui, cx, card, more, whole_story);
            }
        });
        if retry {
            *self = Self::new(cx, &self.id);
        }
    }
}

/// En-tête d'artiste : sa bannière sur toute la largeur s'il en a une.
fn artist_head(ui: &mut Ui, cx: &mut Cx, card: &Card, more: Option<&ArtistMore>, saved: &mut Saved) {
    let numbers = more.map_or_else(String::new, |more| {
        facts(&[
            more.listeners.map(|many| format!("{} auditeurs par mois", big(many))).unwrap_or_default(),
            more.followers.map(|many| format!("{} abonnés", big(many))).unwrap_or_default(),
        ])
    });
    let mut actions = |ui: &mut Ui, cx: &mut Cx| {
        play_buttons(ui, cx, &[], Some(&card.uri));
        saved.follow(ui, cx, card);
        more_menu(ui, cx, card, |_, _| {});
    };
    let Some(banner) = more.and_then(|more| more.banner.as_deref()) else {
        return page_head(ui, cx, card, "Artiste", |ui, _| soft(ui, &numbers), actions);
    };
    let (_, rect) = ui.allocate_space(vec2(ui.available_width(), 292.0));
    let clip = ui.clip_rect();
    let photo = Rect::from_min_max(pos2(clip.left(), rect.top() - 12.0), pos2(clip.right(), rect.bottom()));
    widgets::banner(ui, cx, photo, Some(banner), 0.0);
    let panel = cx.look.panel;
    let shade = photo.with_min_y(photo.top() + photo.height() * 0.35);
    ui.painter().add(Shape::gradient_rect(shade, Direction::TopDown, [panel.gamma_multiply(0.0), panel]));
    let name = big_name(ui, &card.name, rect.width());
    let base = rect.bottom() - 34.0;
    ui.painter().galley(pos2(rect.left(), base - name.size().y), name, crate::theme::TEXT);
    widgets::paint_line(ui, pos2(rect.left() + 2.0, rect.bottom() - 16.0), &numbers, strong(14.5), crate::theme::TEXT, rect.width());
    ui.add_space(10.0);
    action_row(ui, cx, &mut actions);
}

fn popular_tracks(
    ui: &mut Ui,
    cx: &mut Cx,
    card: &Card,
    more: Option<&ArtistMore>,
    popular: &mut Option<Remote<Vec<Track>>>,
    all: &mut bool,
) {
    // Le vrai classement de Spotify, avec les écoutes, sinon ce que trouve la recherche.
    let ranked = more.filter(|more| !more.popular.is_empty());
    let (tracks, notes): (Vec<Track>, Vec<String>) = if let Some(more) = ranked {
        more.popular.iter().map(|(track, count)| (track.clone(), plays_of(Some(*count)))).unzip()
    } else {
        let found = popular.get_or_insert_with(|| {
            let (id, name) = (card.id.clone(), card.name.clone());
            cx.core.fetch(|api| async move { api.popular(&id, &name).await })
        });
        let Some(Ok(found)) = found.get() else { return };
        (found.as_ref().clone(), Vec::new())
    };
    if tracks.is_empty() {
        return;
    }
    heading(ui, "Titres populaires");
    let shown = if *all { tracks.len() } else { tracks.len().min(POPULAR) };
    let list = List {
        salt: "populaires",
        tracks: &tracks[..shown],
        context: None,
        numbered: true,
        origin: Origin::Elsewhere,
        sortable: false,
        revision: shown as u64 + if notes.is_empty() { 0 } else { 1000 },
        notes: (!notes.is_empty()).then_some(notes.as_slice()),
    };
    list.show(ui, cx);
    if tracks.len() > POPULAR && button(ui, if *all { "Voir moins" } else { "Voir plus" }, Tone::Quiet).clicked() {
        *all = !*all;
    }
}

/// Ce que l'artiste met en avant, avec son mot s'il en a laissé un.
fn picked(ui: &mut Ui, cx: &mut Cx, artist: &Card, pick: &ArtistPick) {
    heading(ui, "Le choix de l'artiste");
    let (id, space) = ui.allocate_space(vec2(ui.available_width(), 96.0));
    let rect = space.with_max_x(space.right().min(space.left() + 560.0));
    let open = ui.interact(rect, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    open.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("Ouvrir {}", pick.card.name)));
    ui.painter().rect_filled(rect, 12, if open.hovered() { LINE } else { WELL });
    widgets::focus_ring(ui, &open, rect, 12);
    let art = Rect::from_min_size(rect.min + vec2(8.0, 8.0), vec2(80.0, 80.0));
    picture(ui, cx, art, &pick.card, Size::Medium, 8.0);
    let (left, width) = (art.right() + 16.0, rect.right() - art.right() - 32.0);
    let words = if pick.comment.is_empty() { format!("Choisi par {}", artist.name) } else { pick.comment.clone() };
    widgets::paint_line(ui, pos2(left, rect.top() + 26.0), &words, body(13.5), SOFT, width);
    widgets::paint_line(ui, pos2(left, rect.top() + 49.0), &pick.card.name, strong(16.0), crate::theme::TEXT, width);
    widgets::paint_line(ui, pos2(left, rect.top() + 71.0), crate::sidebar::kind_name(pick.card.kind), body(13.0), SOFT, width);
    if open.clicked() {
        cx.go(card_route(&pick.card));
    }
}

/// Les articles de la boutique s'ouvrent dans le navigateur.
fn shop(ui: &mut Ui, cx: &mut Cx, merch: &[Merch]) {
    heading(ui, "Boutique");
    rail(ui, "boutique", merch.len(), 52.0, |ui, index, rect| {
        let item = &merch[index];
        let open = ui.interact(rect, ui.scope_id().with(("article", index)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        open.widget_info(|| WidgetInfo::labeled(Role::Link, true, format!("{}, {}", item.name, item.price)));
        let art = Rect::from_min_size(rect.min, vec2(rect.width(), rect.width()));
        widgets::cover(ui, cx, art, item.image.as_deref(), Size::Medium, 8.0);
        widgets::focus_ring(ui, &open, rect, 8);
        widgets::paint_line(ui, pos2(art.left(), art.bottom() + 16.0), &item.name, strong(14.0), crate::theme::TEXT, art.width());
        widgets::paint_line(ui, pos2(art.left(), art.bottom() + 36.0), &item.price, body(13.0), SOFT, art.width());
        if open.clicked() {
            ui.ctx().open_url(eframe::egui::OpenUrl::new_tab(&item.url));
        }
    });
}

/// « À propos » : la photo, les chiffres, les villes et le texte de présentation.
fn story(ui: &mut Ui, cx: &mut Cx, card: &Card, more: &ArtistMore, whole: &mut bool) {
    if more.about.is_empty() && more.cities.is_empty() {
        return;
    }
    heading(ui, "À propos");
    ui.add_space(4.0);
    let width = ui.available_width().min(860.0);
    Frame::NONE.fill(WELL).corner_radius(14).show(ui, |ui| {
        ui.set_width(width);
        let (_, photo) = ui.allocate_space(vec2(width, 250.0));
        widgets::banner(ui, cx, photo, more.banner.as_deref().or(card.image.as_deref()), 14.0);
        let shade = photo.with_min_y(photo.top() + 130.0);
        ui.painter().add(Shape::gradient_rect(shade, Direction::TopDown, [WELL.gamma_multiply(0.0), WELL]));
        Frame::NONE.inner_margin(Margin { left: 22, right: 22, top: 6, bottom: 20 }).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 34.0;
                let facts = [(more.listeners, "auditeurs par mois"), (more.followers, "abonnés")];
                for (number, text) in facts.into_iter().filter_map(|(number, text)| Some((number?, text))) {
                    ui.vertical(|ui| {
                        ui.label(RichText::new(big(number)).font(title(22.0)));
                        soft(ui, text);
                    });
                }
            });
            if !more.cities.is_empty() {
                ui.add_space(10.0);
                let cities: Vec<String> = more.cities.iter().map(|(city, many)| format!("{city} ({})", big(*many))).collect();
                ui.add(Label::new(widgets::prose(&format!("Surtout écouté à {}.", cities.join(", "))).color(SOFT)).wrap());
            }
            if !more.about.is_empty() {
                ui.add_space(10.0);
                let rows = if *whole { usize::MAX } else { 4 };
                let words = widgets::rows(ui, &more.about, body(14.5), crate::theme::TEXT, ui.available_width(), rows);
                let cut = words.elided;
                ui.add(Label::new(words));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if (cut || *whole) && button(ui, if *whole { "Réduire" } else { "Lire la suite" }, Tone::Quiet).clicked() {
                        *whole = !*whole;
                    }
                    widgets::hint(ui, &format!("Texte : {}", more.source));
                });
            }
        });
    });
}
