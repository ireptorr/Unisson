//! Pages d'une playlist, d'un album et d'un artiste.

use std::sync::Arc;
use std::time::Duration;

use eframe::egui::{RichText, Ui};
use unisson_core::model::{Album as AlbumData, Artist as ArtistData, Card, Playlist as PlaylistData, Track};
use unisson_core::{Command, Remote};

use super::Chunks;
use crate::cx::Cx;
use crate::format::{count, duration};
use crate::theme::SOFT;
use crate::tracks::{artist_routes, cards, list, page_head};
use crate::widgets::{self, Tone, button, empty, heading, loaded};

/// Bouton d'enregistrement : il se tait tant qu'on ne sait pas si l'élément est déjà gardé.
struct Saved {
    remote: Remote<Vec<bool>>,
    changed: Option<bool>,
}

impl Saved {
    fn new(cx: &Cx, uri: String) -> Self {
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
}

fn play_button(ui: &mut Ui, cx: &Cx, tracks: &[Track], uri: &str) {
    if button(ui, "Lire", Tone::Main).clicked() {
        cx.send(Command::PlayAll { tracks: Arc::from(tracks), context: Some(uri.to_owned()) });
    }
}

fn soft(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).color(SOFT));
}

pub struct Playlist {
    id: String,
    data: Remote<PlaylistData>,
    tracks: Chunks<Track>,
    saved: Saved,
}

impl Playlist {
    pub fn new(cx: &Cx, id: &str) -> Self {
        let wanted = id.to_owned();
        Self {
            id: id.to_owned(),
            data: cx.core.fetch(|api| async move { api.playlist(&wanted).await }),
            tracks: Chunks::default(),
            saved: Saved::new(cx, format!("spotify:playlist:{id}")),
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let Self { id, data, tracks, saved } = self;
        let retry = loaded(ui, data, |ui, playlist| {
            let card = &playlist.card;
            let mut meta = card.detail.clone();
            if playlist.owned && tracks.ready() {
                meta = [meta, count(tracks.total, "titre")].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ");
            }
            page_head(
                ui,
                cx,
                card,
                "Playlist",
                |ui, _| soft(ui, &meta),
                |ui, cx| {
                    play_button(ui, cx, &tracks.items, &card.uri);
                    if !playlist.owned {
                        saved.ui(ui, cx, card, "Retirer", "Enregistrer");
                    }
                },
            );
            ui.add_space(12.0);
            if !playlist.owned {
                return empty(
                    ui,
                    "Spotify garde cette liste pour lui",
                    "Depuis 2026, les autres applications ne voient que les titres de tes propres playlists. Tu peux quand même la lire.",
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
                return empty(ui, "Cette playlist est vide", "Ajoute des titres depuis leur menu.");
            }
            list(ui, cx, "titres", &tracks.items, Some(&card.uri), false);
            tracks.more(ui, load);
        });
        if retry {
            *self = Self::new(cx, &self.id);
        }
    }
}

pub struct Album {
    id: String,
    data: Remote<AlbumData>,
    saved: Saved,
}

impl Album {
    pub fn new(cx: &Cx, id: &str) -> Self {
        let wanted = id.to_owned();
        Self {
            id: id.to_owned(),
            data: cx.core.fetch(|api| async move { api.album(&wanted).await }),
            saved: Saved::new(cx, format!("spotify:album:{id}")),
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let saved = &mut self.saved;
        let retry = loaded(ui, &self.data, |ui, album| {
            let length = Duration::from_millis(album.tracks.iter().map(|track| track.duration_ms).sum());
            let numbers = format!("{} · {}", count(album.tracks.len(), "titre"), duration(length));
            let meta = |ui: &mut Ui, cx: &mut Cx| {
                soft(ui, &numbers);
                let rect = ui.available_rect_before_wrap();
                let left = eframe::egui::pos2(rect.left(), ui.min_rect().center().y);
                widgets::links(ui, cx, left, rect.width(), 14.5, ui.scope_id().with("artistes"), &artist_routes(&album.artists));
            };
            page_head(ui, cx, &album.card, "Album", meta, |ui, cx| {
                play_button(ui, cx, &album.tracks, &album.card.uri);
                saved.ui(ui, cx, &album.card, "Retirer", "Enregistrer");
            });
            ui.add_space(12.0);
            list(ui, cx, "titres", &album.tracks, Some(&album.card.uri), true);
        });
        if retry {
            *self = Self::new(cx, &self.id);
        }
    }
}

pub struct Artist {
    id: String,
    data: Remote<ArtistData>,
    saved: Saved,
}

impl Artist {
    pub fn new(cx: &Cx, id: &str) -> Self {
        let wanted = id.to_owned();
        Self {
            id: id.to_owned(),
            data: cx.core.fetch(|api| async move { api.artist(&wanted).await }),
            saved: Saved::new(cx, format!("spotify:artist:{id}")),
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let saved = &mut self.saved;
        let retry = loaded(ui, &self.data, |ui, artist| {
            page_head(
                ui,
                cx,
                &artist.card,
                "Artiste",
                |_, _| {},
                |ui, cx| {
                    play_button(ui, cx, &[], &artist.card.uri);
                    saved.ui(ui, cx, &artist.card, "Ne plus suivre", "Suivre");
                },
            );
            heading(ui, "Albums et singles");
            if artist.albums.is_empty() {
                empty(ui, "Aucun album trouvé", "");
            } else {
                cards(ui, cx, "albums", &artist.albums, false);
            }
        });
        if retry {
            *self = Self::new(cx, &self.id);
        }
    }
}
