//! Les pages du milieu, et l'historique qui permet d'y revenir telles qu'on les a laissées.

mod blend;
mod charts;
mod chunks;
mod collections;
mod concerts;
mod dj;
mod episode;
mod files;
mod genres;
mod home;
mod jam;
mod library;
mod lyrics;
mod mixes;
mod person;
mod profile;
mod recents;
mod releases;
mod search;
pub mod settings;
mod shows;
mod song;
mod spotify_jam;
mod stats;
mod tops;
pub mod welcome;

use eframe::egui::{Frame, Id, Margin, ScrollArea, Ui, UiBuilder, vec2};
use unisson_core::StartPage;
use unisson_core::model::Kind;

pub use self::chunks::Chunks;
pub use self::concerts::PlaceSearch;
pub use self::files::files_art;
pub use self::home::liked_art;
pub use self::lyrics::{Lyrics, wanted};
pub use self::search::{Target, target};
use crate::cx::Cx;

const FADE: f64 = 0.16;
const HISTORY: usize = 40;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route {
    Home,
    Library,
    /// La bibliothèque, ouverte sur un genre d'éléments.
    Shelf(Kind),
    /// Le compte de l'utilisateur.
    Profile,
    /// Historique d'écoute.
    Recents,
    Stats,
    Charts,
    /// Playlists que Spotify compose pour ce compte.
    Mixes,
    /// Rang dans la liste des genres.
    Genre(usize),
    Liked,
    /// La musique de cet ordinateur.
    Files,
    /// Épisodes de podcast enregistrés.
    Episodes,
    Search,
    Playlist(String),
    Album(String),
    Artist(String),
    /// Un titre, avec ses paroles et ce qui va avec.
    Song(String),
    Episode(String),
    /// Profil d'un ami Spotify.
    Person(String),
    Show(String),
    Book(String),
    Tops,
    Releases,
    Concerts,
    Concert(String),
    /// Mélanges de goûts à plusieurs.
    Blends,
    Blend(String),
    Dj,
    Lyrics,
    Jam,
    Settings,
}

enum View {
    Home(home::Home),
    Library(library::Library),
    Profile(profile::Profile),
    Recents(recents::Recents),
    Stats(Box<stats::Stats>),
    Charts(charts::Charts),
    Mixes(mixes::Mixes),
    Genre(genres::Genre),
    Liked(Box<collections::Liked>),
    Files(Box<files::Files>),
    Song(Box<song::Song>),
    Episode(Box<episode::Episode>),
    Episodes(shows::Episodes),
    Search(Box<search::Search>),
    Playlist(Box<collections::Playlist>),
    Album(Box<collections::Album>),
    Artist(Box<collections::Artist>),
    Person(person::Person),
    Show(Box<shows::Show>),
    Tops(tops::Tops),
    Releases(releases::Releases),
    Concerts(Box<concerts::Concerts>),
    Concert(Box<concerts::Concert>),
    Blends(Box<blend::Blends>),
    Blend(Box<blend::Blend>),
    Dj,
    Lyrics(Lyrics),
    Jam(jam::Jam),
    Settings(settings::Settings),
}

/// Une page ouverte, avec ses données et sa position de défilement.
pub struct Page {
    pub route: Route,
    view: View,
    id: Id,
    shown_at: Option<f64>,
}

impl Page {
    fn new(cx: &Cx, route: Route, number: u64) -> Self {
        let view = match &route {
            Route::Home => View::Home(home::Home::new(cx)),
            Route::Library => View::Library(library::Library::default()),
            Route::Shelf(kind) => View::Library(library::Library::on(*kind)),
            Route::Profile => View::Profile(profile::Profile::new(cx)),
            Route::Recents => View::Recents(recents::Recents::new(cx)),
            Route::Stats => View::Stats(Box::default()),
            Route::Charts => View::Charts(charts::Charts::new(cx)),
            Route::Mixes => View::Mixes(mixes::Mixes::new(cx)),
            Route::Genre(index) => View::Genre(genres::Genre::new(cx, *index)),
            Route::Liked => View::Liked(Box::new(collections::Liked::new(cx))),
            Route::Files => View::Files(Box::new(files::Files::new(cx))),
            Route::Song(id) => View::Song(Box::new(song::Song::new(cx, id))),
            Route::Episode(id) => View::Episode(Box::new(episode::Episode::new(cx, id))),
            Route::Episodes => View::Episodes(shows::Episodes::default()),
            Route::Search => View::Search(Box::default()),
            Route::Playlist(id) => View::Playlist(Box::new(collections::Playlist::new(cx, id))),
            Route::Album(id) => View::Album(Box::new(collections::Album::new(cx, id))),
            Route::Artist(id) => View::Artist(Box::new(collections::Artist::new(cx, id))),
            Route::Person(id) => View::Person(person::Person::new(cx, id)),
            Route::Show(id) => View::Show(Box::new(shows::Show::new(cx, id, false))),
            Route::Book(id) => View::Show(Box::new(shows::Show::new(cx, id, true))),
            Route::Tops => View::Tops(tops::Tops::new(cx)),
            Route::Releases => View::Releases(releases::Releases::new(cx)),
            Route::Concerts => View::Concerts(Box::new(concerts::Concerts::new(cx))),
            Route::Concert(id) => View::Concert(Box::new(concerts::Concert::new(cx, id))),
            Route::Blends => View::Blends(Box::new(blend::Blends::new(cx))),
            Route::Blend(id) => View::Blend(Box::new(blend::Blend::new(cx, id))),
            Route::Dj => View::Dj,
            Route::Lyrics => View::Lyrics(Lyrics::default()),
            Route::Jam => View::Jam(jam::Jam::default()),
            Route::Settings => View::Settings(settings::Settings::new(cx)),
        };
        Self { route, view, id: Id::unique(("page", number)), shown_at: None }
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        // Entrée en fondu, avec une montée de quelques pixels.
        let now = ui.input(|input| input.time);
        let since = now - *self.shown_at.get_or_insert(now);
        #[allow(clippy::cast_possible_truncation)]
        let entry = 1.0 - (1.0 - (since / if crate::theme::calm() { 0.001 } else { FADE }).min(1.0) as f32).powi(3);
        let area = ui.max_rect();
        let mut ui = ui.new_child(UiBuilder::new().max_rect(area.translate(vec2(0.0, 8.0 * (1.0 - entry)))).scope_id(self.id));
        ui.set_clip_rect(area.intersect(ui.clip_rect()));
        if entry < 1.0 {
            ui.set_opacity(entry);
            ui.ctx().request_repaint();
        }
        if let View::Lyrics(lyrics) = &mut self.view {
            return lyrics.page(&mut ui, cx);
        }
        ScrollArea::vertical().auto_shrink(false).show(&mut ui, |ui| {
            Frame::NONE.inner_margin(Margin { left: 28, right: 28, top: 12, bottom: 48 }).show(ui, |ui| match &mut self.view {
                View::Home(view) => view.ui(ui, cx),
                View::Library(view) => view.ui(ui, cx),
                View::Profile(view) => view.ui(ui, cx),
                View::Recents(view) => view.ui(ui, cx),
                View::Stats(view) => view.ui(ui, cx),
                View::Charts(view) => view.ui(ui, cx),
                View::Mixes(view) => view.ui(ui, cx),
                View::Genre(view) => view.ui(ui, cx),
                View::Liked(view) => view.ui(ui, cx),
                View::Files(view) => view.ui(ui, cx),
                View::Song(view) => view.ui(ui, cx),
                View::Episode(view) => view.ui(ui, cx),
                View::Episodes(view) => view.ui(ui, cx),
                View::Search(view) => view.ui(ui, cx),
                View::Playlist(view) => view.ui(ui, cx),
                View::Album(view) => view.ui(ui, cx),
                View::Artist(view) => view.ui(ui, cx),
                View::Person(view) => view.ui(ui, cx),
                View::Show(view) => view.ui(ui, cx),
                View::Tops(view) => view.ui(ui, cx),
                View::Releases(view) => view.ui(ui, cx),
                View::Concerts(view) => view.ui(ui, cx),
                View::Concert(view) => view.ui(ui, cx),
                View::Blends(view) => view.ui(ui, cx),
                View::Blend(view) => view.ui(ui, cx),
                View::Dj => dj::ui(ui, cx),
                View::Jam(view) => view.ui(ui, cx),
                View::Settings(view) => view.ui(ui, cx),
                View::Lyrics(_) => {}
            });
        });
    }

    pub fn search_text(&mut self) -> Option<&mut String> {
        if let View::Search(search) = &mut self.view { Some(&mut search.text) } else { None }
    }
}

pub struct History {
    pages: Vec<Page>,
    current: usize,
    opened: u64,
}

impl History {
    pub fn new(cx: &Cx) -> Self {
        let first = match cx.state.session.preferences.start_page {
            StartPage::Home => Route::Home,
            StartPage::Library => Route::Library,
            StartPage::Liked => Route::Liked,
        };
        Self { pages: vec![Page::new(cx, first, 0)], current: 0, opened: 0 }
    }

    pub fn current(&mut self) -> &mut Page {
        &mut self.pages[self.current]
    }

    pub fn go(&mut self, cx: &Cx, route: Route) {
        if self.current().route == route {
            return;
        }
        self.opened += 1;
        self.pages.truncate(self.current + 1);
        self.pages.push(Page::new(cx, route, self.opened));
        if self.pages.len() > HISTORY {
            self.pages.remove(0);
        }
        self.current = self.pages.len() - 1;
    }

    pub fn can_go_back(&self) -> bool {
        self.current > 0
    }

    pub fn can_go_forward(&self) -> bool {
        self.current + 1 < self.pages.len()
    }

    pub fn back(&mut self) {
        self.current = self.current.saturating_sub(1);
        self.current().shown_at = None;
    }

    pub fn forward(&mut self) {
        self.current = (self.current + 1).min(self.pages.len() - 1);
        self.current().shown_at = None;
    }
}
