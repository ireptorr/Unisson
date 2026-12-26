//! Pages d'une playlist, des titres likés, d'un album et d'un artiste.

use std::sync::Arc;
use std::time::Duration;

use eframe::egui::{Popup, RichText, Ui, pos2, vec2};
use unisson_core::model::{Album as AlbumData, Card, Group, Kind, Page, Playlist as PlaylistData, Track};
use unisson_core::{Command, Remote};

use super::Chunks;
use crate::cards::{card_menu, cards, page_head};
use crate::cx::Cx;
use crate::dialogs::Dialog;
use crate::format::{count, iso_date, long_duration};
use crate::icons;
use crate::side::{about, facts};
use crate::theme::{music, ON_MUSIC, SOFT, body, strong};
use crate::tracks::{Change, List, Origin, ROW, Table, artist_routes, list, reorder};
use crate::widgets::{self, Tone, button, chip, empty, heading, loaded, menu, menu_item, menu_separator, round_button, soft};

/// Bouton d'enregistrement : il se tait tant qu'on ne sait pas si l'élément est déjà gardé.
pub struct Saved {
    remote: Remote<Vec<bool>>,
    changed: Option<bool>,
}

impl Saved {
    pub fn new(cx: &Cx, uri: String) -> Self {
        Self { remote: cx.core.fetch(|api| async move { api.saved(&[uri]).await }), changed: None }
    }

    fn ui(&mut self, ui: &mut Ui, cx: &Cx, card: &Card, on: &str, off: &str) {
        let known = self.remote.get().and_then(Result::ok).and_then(|saved| saved.first().copied());
        let Some(saved) = self.changed.or(known) else { return };
        if button(ui, if saved { on } else { off }, Tone::Quiet).clicked() {
            self.changed = Some(!saved);
            cx.send(Command::Save { uri: card.uri.clone(), name: card.name.clone(), saved: !saved });
        }
    }

    pub fn keep(&mut self, ui: &mut Ui, cx: &Cx, card: &Card) {
        self.ui(ui, cx, card, "Retirer", "Enregistrer");
    }

    pub fn follow(&mut self, ui: &mut Ui, cx: &Cx, card: &Card) {
        self.ui(ui, cx, card, "Ne plus suivre", "Suivre");
    }
}

/// Lire, puis lire dans le désordre. Le premier met en pause ce qu'il a lancé.
fn play_buttons(ui: &mut Ui, cx: &Cx, tracks: &[Track], uri: Option<&str>) {
    let player = &cx.state.player;
    let here = uri.is_some() && player.context.as_deref() == uri && player.track.is_some();
    let label = match (here, player.paused) {
        (true, false) => "Mettre en pause",
        (true, true) => "Reprendre",
        (false, _) => "Lire",
    };
    if button(ui, label, Tone::Main).clicked() {
        cx.send(if here { Command::Toggle } else { Command::PlayAll { tracks: Arc::from(tracks), context: uri.map(str::to_owned) } });
    }
    if round_button(ui, icons::SHUFFLE, "Lire dans le désordre", false, SOFT).clicked() {
        cx.send(Command::PlayShuffled { tracks: Arc::from(tracks), context: uri.map(str::to_owned) });
    }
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
        let Self { id, tracks, table, saved, .. } = self;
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
                play_buttons(ui, cx, &tracks.items, Some(&card.uri));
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
                table.tools(ui, cx);
            },
        );
        if !playlist.description.trim().is_empty() {
            ui.add_space(10.0);
            about(ui, playlist.description.trim());
        }
        ui.add_space(12.0);
        // Spotify montre tout, sauf les playlists qu'il compose lui-même.
        if !playlist.editable && !tracks.ready() && tracks.failure.is_some() {
            return empty(
                ui,
                "Spotify garde cette liste pour lui",
                "Il ne montre pas aux autres applications les titres des playlists qu'il compose. Tu peux quand même la lire.",
            );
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
    }
}

// --- Titres likés ----------------------------------------------------------------

pub struct Liked {
    tracks: Chunks<Track>,
    table: Table,
    seen: u64,
}

impl Liked {
    pub fn new(cx: &Cx) -> Self {
        Self { tracks: Chunks::default(), table: Table::default(), seen: cx.state.library }
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        if std::mem::replace(&mut self.seen, cx.state.library) != cx.state.library {
            self.tracks.reload();
        }
        let core = cx.core;
        let load = |at| -> Remote<Page<Track>> { core.fetch(move |api| async move { api.liked(at).await }) };
        ui.horizontal(|ui| {
            let (_, art) = ui.allocate_space(vec2(120.0, 120.0));
            ui.painter().rect_filled(art, 16, music());
            widgets::paint_icon(ui, art.center(), icons::HEART_FILLED, 48.0, ON_MUSIC);
            ui.add_space(14.0);
            ui.vertical(|ui| {
                ui.add_space(6.0);
                widgets::page_title(ui, "Titres likés");
                soft(ui, &if self.tracks.ready() { count(self.tracks.total, "titre") } else { String::new() });
                ui.horizontal(|ui| {
                    play_buttons(ui, cx, &self.tracks.items, None);
                    self.table.tools(ui, cx);
                });
            });
        });
        ui.add_space(14.0);
        if !self.tracks.show(ui, load) {
            return;
        }
        if self.tracks.items.is_empty() {
            return empty(ui, "Rien ici pour l'instant", "Le cœur, à côté du titre en lecture, les garde ici.");
        }
        if let Some(change) = self.table.show(ui, cx, &mut self.tracks, None, Origin::Liked, load) {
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
}

impl Album {
    pub fn new(cx: &Cx, id: &str) -> Self {
        let wanted = id.to_owned();
        Self {
            id: id.to_owned(),
            data: cx.core.fetch(|api| async move { api.album(&wanted).await }),
            saved: Saved::new(cx, format!("spotify:album:{id}")),
            others: None,
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let Self { data, saved, others, .. } = self;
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
            discs(ui, cx, album);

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

/// Un album de plusieurs disques les sépare. La liste reste une seule : la lecture les enchaîne.
fn discs(ui: &mut Ui, cx: &mut Cx, album: &AlbumData) {
    let context = Some(album.card.uri.as_str());
    let last = album.tracks.last().map_or(1, |track| track.disc);
    if last <= 1 {
        return list(ui, cx, "titres", &album.tracks, context, true);
    }
    for disc in 1..=last {
        let tracks: Vec<Track> = album.tracks.iter().filter(|track| track.disc == disc).cloned().collect();
        let (_, rect) = ui.allocate_space(vec2(ui.available_width(), ROW * 0.7));
        widgets::paint_icon(ui, pos2(rect.left() + 28.0, rect.center().y), icons::DISC_3, 16.0, SOFT);
        widgets::paint_line(ui, pos2(rect.left() + 62.0, rect.center().y), &format!("Disque {disc}"), strong(13.5), SOFT, 200.0);
        list(ui, cx, &format!("disque-{disc}"), &tracks, context, true);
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
    popular: Option<Remote<Vec<Track>>>,
    all_popular: bool,
    group: usize,
    discography: [Chunks<Card>; 4],
}

impl Artist {
    pub fn new(cx: &Cx, id: &str) -> Self {
        let wanted = id.to_owned();
        Self {
            id: id.to_owned(),
            data: cx.core.fetch(|api| async move { api.artist(&wanted).await }),
            saved: Saved::new(cx, format!("spotify:artist:{id}")),
            popular: None,
            all_popular: false,
            group: 0,
            discography: std::array::from_fn(|_| Chunks::default()),
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let Self { id, data, saved, popular, all_popular, group, discography } = self;
        let retry = loaded(ui, data, |ui, card| {
            debug_assert_eq!(card.kind, Kind::Artist);
            let popular = popular.get_or_insert_with(|| {
                let (id, name) = (id.clone(), card.name.clone());
                cx.core.fetch(|api| async move { api.popular(&id, &name).await })
            });
            page_head(
                ui,
                cx,
                card,
                "Artiste",
                |_, _| {},
                |ui, cx| {
                    play_buttons(ui, cx, &[], Some(&card.uri));
                    saved.follow(ui, cx, card);
                    more_menu(ui, cx, card, |_, _| {});
                },
            );
            if let Some(Ok(tracks)) = popular.get()
                && !tracks.is_empty()
            {
                heading(ui, "Titres populaires");
                let shown = if *all_popular { tracks.len() } else { tracks.len().min(POPULAR) };
                let tracks_shown = List {
                    salt: "populaires",
                    tracks: &tracks[..shown],
                    context: None,
                    numbered: false,
                    origin: Origin::Elsewhere,
                    sortable: false,
                    revision: shown as u64,
                    notes: None,
                };
                tracks_shown.show(ui, cx);
                if tracks.len() > POPULAR && button(ui, if *all_popular { "Voir moins" } else { "Voir plus" }, Tone::Quiet).clicked() {
                    *all_popular = !*all_popular;
                }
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
            ui.add_space(12.0);
            let core = cx.core;
            let (kind, label) = GROUPS[*group];
            let load = |at| {
                let id = id.clone();
                core.fetch(move |api| async move { api.discography(&id, kind, at).await })
            };
            let list = &mut discography[*group];
            if !list.show(ui, load) {
                return;
            }
            if list.items.is_empty() {
                return empty(ui, "Rien dans cette partie", "Regarde dans les autres onglets.");
            }
            cards(ui, cx, label, &list.items, false);
            list.more(ui, load);
        });
        if retry {
            *self = Self::new(cx, &self.id);
        }
    }
}
