//! La bibliothèque, chargée en entier une fois : la colonne de gauche, l'accueil et la page
//! Bibliothèque s'en servent sans rien redemander.

use std::sync::Arc;

use unisson_core::model::{Card, Kind, Me};
use unisson_core::{Core, Remote, SpotifyFolder};

use crate::pages::Chunks;

/// Versions de la bibliothèque et des sources pour lesquelles une lecture vaut.
type Version = (u64, u64);

pub struct Shelf {
    pub playlists: Chunks<Card>,
    pub albums: Chunks<Card>,
    pub artists: Chunks<Card>,
    pub shows: Chunks<Card>,
    pub books: Chunks<Card>,
    /// Le compte connecté.
    account: Option<Remote<Me>>,
    seen: u64,
    /// Dossiers rangés dans l'appli Spotify, quand la connexion des Jams est ouverte.
    folders: Option<(Version, Remote<Vec<SpotifyFolder>>)>,
    shown: Arc<Vec<SpotifyFolder>>,
}

impl Shelf {
    pub fn new(library: u64) -> Self {
        Self {
            playlists: Chunks::everything(),
            albums: Chunks::everything(),
            artists: Chunks::everything(),
            shows: Chunks::everything(),
            books: Chunks::everything(),
            account: None,
            seen: library,
            folders: None,
            shown: Arc::default(),
        }
    }

    pub fn of(&self, kind: Kind) -> &Chunks<Card> {
        match kind {
            Kind::Playlist => &self.playlists,
            Kind::Album => &self.albums,
            Kind::Artist => &self.artists,
            Kind::Show => &self.shows,
            Kind::Book => &self.books,
        }
    }

    pub fn retry(&mut self) {
        for list in [&mut self.playlists, &mut self.albums, &mut self.artists, &mut self.shows, &mut self.books] {
            list.failure = None;
        }
    }

    /// Range ce qui est arrivé et demande la suite.
    pub fn poll(&mut self, core: &Core, library: u64, sources: u64) {
        self.poll_folders(core, (library, sources));
        if self.seen != library {
            self.seen = library;
            for list in [&mut self.playlists, &mut self.albums, &mut self.artists, &mut self.shows, &mut self.books] {
                list.reload();
            }
        }
        self.account.get_or_insert_with(|| core.fetch(|api| async move { api.profile().await }));
        self.playlists.poll(|at| core.fetch(move |api| async move { api.playlists(at).await }));
        self.albums.poll(|at| core.fetch(move |api| async move { api.albums(at).await }));
        self.artists.poll(|_| core.fetch(|api| async move { api.artists().await }));
        self.shows.poll(|at| core.fetch(move |api| async move { api.shows(at).await }));
        self.books.poll(|at| core.fetch(move |api| async move { api.books(at).await }));
    }

    fn poll_folders(&mut self, core: &Core, version: Version) {
        if self.folders.as_ref().is_none_or(|(known, _)| *known != version) {
            self.folders = Some((version, core.discover(|discover| async move { discover.folders().await })));
        }
        // Un refus garde ce qui est montré : la connexion a pu se couper un instant.
        if let Some(Ok(found)) = self.folders.as_ref().and_then(|(_, folders)| folders.get())
            && !Arc::ptr_eq(&found, &self.shown)
        {
            self.shown = found;
        }
    }

    pub fn folders(&self) -> &Arc<Vec<SpotifyFolder>> {
        &self.shown
    }

    pub fn me(&self) -> Option<Arc<Me>> {
        self.account.as_ref()?.get()?.ok()
    }

    pub fn find(&self, uri: &str) -> Option<&Card> {
        let lists = [&self.playlists, &self.albums, &self.artists, &self.shows, &self.books];
        lists.into_iter().find_map(|list| list.items.iter().find(|card| card.uri == uri))
    }
}
