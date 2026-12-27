//! Colonne de gauche : la bibliothèque, toujours sous la main.

use std::sync::Arc;

use eframe::egui::{
    self, Color32, CursorIcon, DragAndDrop, Id, Key, Popup, Rect, Response, Role, ScrollArea, Sense, Stroke, StrokeKind, Ui, WidgetInfo,
    pos2, vec2,
};
use unisson_core::model::{Card, Kind};
use unisson_core::{Command, FILES, Folder, LIKED, LibrarySort, LibraryView, SpotifyFolder};

use crate::cards::{Heard, card_menu, card_route, heard, picture, play_card, play_or_pause, put_in_folder};
use crate::cx::{Cx, Dragged};
use crate::dialogs::Dialog;
use crate::format::plain;
use crate::icons;
use crate::pages::Route;
use crate::pictures::Size;
use crate::theme::{ON_MUSIC, PEOPLE, RAISED, SOFT, TEXT, body, mix, music, quick, strong, title};
use crate::widgets::{self, IconButton, menu, menu_item, menu_separator, paint_icon, paint_line};

pub const NARROW: f32 = 76.0;
const ROW: f32 = 60.0;
const ART: f32 = 46.0;
const HEAD: f32 = 58.0;
const COMPACT: f32 = 34.0;

const FILTERS: [(Kind, &str); 5] = [
    (Kind::Playlist, "Playlists"),
    (Kind::Artist, "Artistes"),
    (Kind::Album, "Albums"),
    (Kind::Show, "Podcasts"),
    (Kind::Book, "Livres audio"),
];

const SORTS: [(LibrarySort, &str); 4] = [
    (LibrarySort::Played, "Écoutés récemment"),
    (LibrarySort::Added, "Ajoutés récemment"),
    (LibrarySort::Name, "Ordre alphabétique"),
    (LibrarySort::Creator, "Par créateur"),
];

const VIEWS: [(LibraryView, char, &str); 3] = [
    (LibraryView::Compact, icons::ALIGN_JUSTIFY, "Liste compacte"),
    (LibraryView::List, icons::LIST, "Liste"),
    (LibraryView::Grid, icons::LAYOUT_GRID, "Grille"),
];

#[derive(Clone, PartialEq)]
struct Made {
    revisions: [u64; 5],
    recent: Arc<Vec<String>>,
    filter: Option<Kind>,
    mine: bool,
    text: String,
    sort: LibrarySort,
    pins: Vec<String>,
    folders: Vec<Folder>,
    /// La musique de l'ordinateur est montrée.
    files: bool,
    /// Dossiers de l'appli Spotify, et ceux qui sont dépliés.
    theirs: Arc<Vec<SpotifyFolder>>,
    unfolded: Vec<String>,
}

/// Une ligne de la bibliothèque.
#[derive(Clone)]
enum Item {
    /// Titres likés ou épisodes gardés : toujours là, sans être un élément de Spotify.
    Fixed(Route),
    Card {
        card: Card,
        pinned: bool,
        /// Rangé dans le dossier ouvert juste au-dessus.
        inside: bool,
    },
    Folder {
        place: Place,
        name: String,
        count: usize,
        open: bool,
    },
}

/// À qui est un dossier : à Unisson, avec son rang, ou à l'appli Spotify, avec son identifiant.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Place {
    Own(usize),
    Spotify(String),
}

#[derive(Default)]
pub struct Sidebar {
    filter: Option<Kind>,
    /// Seulement les playlists de l'utilisateur.
    mine: bool,
    text: String,
    searching: bool,
    view: Vec<Item>,
    made: Option<Made>,
}

pub fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Playlist => "Playlist",
        Kind::Album => "Album",
        Kind::Artist => "Artiste",
        Kind::Show => "Podcast",
        Kind::Book => "Livre audio",
    }
}

impl Sidebar {
    /// Recompose la liste quand ce dont elle dépend a changé, pas à chaque image.
    fn refresh(&mut self, cx: &Cx) {
        let shelf = cx.shelf;
        let preferences = &cx.state.session.preferences;
        let made = Made {
            revisions: FILTERS.map(|(kind, _)| shelf.of(kind).revision),
            recent: Arc::clone(&cx.state.recent),
            filter: self.filter,
            mine: self.mine,
            text: plain(self.text.trim()),
            sort: preferences.library_sort,
            pins: preferences.pins.clone(),
            folders: preferences.folders.clone(),
            files: preferences.local.on,
            theirs: Arc::clone(shelf.folders()),
            unfolded: preferences.open_folders.clone(),
        };
        if self.made.as_ref() == Some(&made) {
            return;
        }
        let me = shelf.me().map(|me| me.name.clone());
        let kinds = FILTERS.iter().map(|(kind, _)| *kind).filter(|kind| self.filter.is_none_or(|wanted| wanted == *kind));
        let mut cards: Vec<Card> = kinds.flat_map(|kind| shelf.of(kind).items.iter().cloned()).collect();
        if self.mine {
            cards.retain(|card| me.as_ref().is_some_and(|me| card.detail == *me));
        }
        if !made.text.is_empty() {
            cards.retain(|card| plain(&card.name).contains(&made.text) || plain(&card.detail).contains(&made.text));
        }
        match made.sort {
            // À égalité, l'ordre de Spotify reste : il est déjà du plus récent au plus ancien.
            LibrarySort::Played => {
                let rank = |card: &Card| cx.state.recent.iter().position(|uri| *uri == card.uri).unwrap_or(usize::MAX);
                cards.sort_by_cached_key(rank);
            }
            LibrarySort::Added => {}
            LibrarySort::Name => cards.sort_by_cached_key(|card| plain(&card.name)),
            LibrarySort::Creator => cards.sort_by_cached_key(|card| (plain(&card.detail), plain(&card.name))),
        }
        self.view = arranged(cards, &made);
        self.made = Some(made);
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx, route: &Route, forced: bool) {
        let area = ui.max_rect();
        self.refresh(cx);
        ui.spacing_mut().item_spacing.y = 0.0;
        let narrow = area.width() <= NARROW;
        self.head(ui, cx, narrow, forced);
        if !narrow {
            self.filters(ui, cx.look.panel);
            self.tools(ui, cx);
        }
        let view = std::mem::take(&mut self.view);
        let style = if narrow { LibraryView::List } else { cx.state.session.preferences.library_view };
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let id = ui.scope_id().with("élément");
            if style == LibraryView::Grid {
                grid(ui, cx, id, &view, route);
            } else {
                let height = if style == LibraryView::Compact { COMPACT } else { ROW };
                widgets::visible_rows(ui, view.len(), height, |ui, index, rect| {
                    row(ui, cx, rect, id, &view[index], Shape { narrow, compact: style == LibraryView::Compact }, route);
                });
            }
            self.end(ui, cx, !view.iter().any(|item| matches!(item, Item::Card { .. })), narrow);
            if !narrow {
                // Le vide sous la liste a son menu, comme dans Spotify.
                let rest = ui.available_rect_before_wrap();
                let below = ui.interact(rect_below(rest, area), id.with("vide"), Sense::CLICK);
                menu(Popup::context_menu(&below), |ui| create_menu(ui, cx));
            }
        });
        self.view = view;
    }

    fn head(&self, ui: &mut Ui, cx: &mut Cx, narrow: bool, forced: bool) {
        let (id, rect) = ui.allocate_space(vec2(ui.available_width(), HEAD));
        let y = rect.center().y;
        let (icon, label) =
            if narrow { (icons::PANEL_OPEN, "Élargir la bibliothèque") } else { (icons::PANEL_CLOSE, "Réduire la bibliothèque") };
        if narrow && forced {
            // La fenêtre est trop étroite pour l'élargir : le bouton mène à la page.
            if IconButton::new(icons::LIBRARY, "Bibliothèque").size(20.0).show(ui, pos2(rect.center().x, y), id.with("page")).clicked() {
                cx.go(Route::Library);
            }
            return;
        }
        let x = if narrow { rect.center().x } else { rect.left() + 28.0 };
        if IconButton::new(icon, label).size(20.0).show(ui, pos2(x, y), id.with("largeur")).clicked() {
            cx.prefer(|preferences| preferences.narrow_library = !narrow);
        }
        if narrow {
            return;
        }
        let galley = ui.painter().layout_no_wrap("Bibliothèque".to_owned(), title(17.0), TEXT);
        let area = Rect::from_min_size(pos2(rect.left() + 50.0, y - galley.size().y / 2.0), galley.size());
        let open = ui.interact(area, id.with("titre"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        open.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Bibliothèque"));
        let color = if open.hovered() || open.has_focus() { TEXT } else { mix(SOFT, TEXT, 0.7) };
        ui.painter().galley_with_override_text_color(area.min, galley, color);
        if open.clicked() {
            cx.go(Route::Library);
        }
        let create = IconButton::new(icons::PLUS, "Créer").size(20.0).show(ui, pos2(rect.right() - 28.0, y), id.with("créer"));
        menu(Popup::menu(&create), |ui| create_menu(ui, cx));
    }

    fn filters(&mut self, ui: &mut Ui, panel: Color32) {
        widgets::sideways(ui, "filtres", panel, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 7.0;
                ui.set_min_height(36.0);
                ui.add_space(9.0);
                if self.filter.is_some() && widgets::round_button(ui, icons::X, "Tout afficher", false, SOFT).clicked() {
                    (self.filter, self.mine) = (None, false);
                }
                for (kind, label) in FILTERS {
                    let on = self.filter == Some(kind);
                    if (self.filter.is_none() || on) && widgets::chip(ui, label, on).clicked() {
                        self.filter = (!on).then_some(kind);
                        self.mine = false;
                    }
                }
                if self.filter == Some(Kind::Playlist) && widgets::chip(ui, "Par toi", self.mine).clicked() {
                    self.mine = !self.mine;
                }
            });
        });
        ui.add_space(6.0);
    }

    fn tools(&mut self, ui: &mut Ui, cx: &Cx) {
        let (id, rect) = ui.allocate_space(vec2(ui.available_width(), 44.0));
        let y = rect.center().y;
        let right = rect.right() - 14.0;
        let preferences = &cx.state.session.preferences;
        let (sorted, shown) = (preferences.library_sort, preferences.library_view);
        let icon = VIEWS.iter().find(|(view, ..)| *view == shown).map_or(icons::LIST, |(_, icon, _)| *icon);
        let sort = IconButton::new(icon, "Trier et afficher").size(17.0).show(ui, pos2(right - 12.0, y), id.with("tri"));
        menu(Popup::menu(&sort), |ui| {
            caption(ui, "Trier par");
            for (sort, label) in SORTS {
                if menu_item(ui, if sorted == sort { icons::CHECK } else { ' ' }, label, false) {
                    cx.prefer(|preferences| preferences.library_sort = sort);
                }
            }
            menu_separator(ui);
            caption(ui, "Afficher en");
            for (view, icon, label) in VIEWS {
                if menu_item(ui, if shown == view { icons::CHECK } else { icon }, label, false) {
                    cx.prefer(|preferences| preferences.library_view = view);
                }
            }
        });
        if self.searching {
            let field = Rect::from_min_max(pos2(rect.left() + 14.0, y - 19.0), pos2(right - 32.0, y + 19.0));
            let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(field));
            let (response, _) =
                widgets::text_field(&mut inner, &mut self.text, "Chercher dans la bibliothèque", "Chercher ici", field.width());
            if response.has_focus() && ui.input(|input| input.key_pressed(Key::Escape)) || (response.lost_focus() && self.text.is_empty()) {
                self.text.clear();
                self.searching = false;
            }
            return;
        }
        if IconButton::new(icons::SEARCH, "Chercher dans la bibliothèque")
            .size(16.0)
            .show(ui, pos2(rect.left() + 28.0, y), id.with("chercher"))
            .clicked()
        {
            self.searching = true;
        }
        let label = SORTS.iter().find(|(sort, _)| *sort == sorted).map_or("", |(_, label)| label);
        ui.painter().text(pos2(right - 32.0, y), egui::Align2::RIGHT_CENTER, label, body(13.0), SOFT);
    }

    fn end(&self, ui: &mut Ui, cx: &Cx, nothing: bool, narrow: bool) {
        let wanted: Vec<_> =
            FILTERS.iter().map(|(kind, _)| *kind).filter(|kind| self.filter.is_none_or(|filter| filter == *kind)).collect();
        if wanted.iter().any(|kind| !cx.shelf.of(*kind).complete() && cx.shelf.of(*kind).failure.is_none()) {
            return widgets::skeleton(ui, 2);
        }
        if nothing && !narrow {
            let text = match self.filter {
                _ if !self.text.trim().is_empty() => "Rien de ce nom dans ta bibliothèque.",
                Some(Kind::Show) => "Les podcasts que tu suis arrivent ici.",
                Some(Kind::Book) => "Les livres audio que tu gardes arrivent ici.",
                Some(Kind::Album) => "Les albums que tu enregistres arrivent ici.",
                Some(Kind::Artist) => "Les artistes que tu suis arrivent ici.",
                _ => "Tes playlists apparaîtront ici.",
            };
            egui::Frame::NONE.inner_margin(20).show(ui, |ui| ui.add(egui::Label::new(widgets::prose(text).color(SOFT)).wrap()));
        }
        ui.add_space(12.0);
    }
}

/// Range les cartes : l'épinglé d'abord, puis les dossiers avec leur contenu, puis le reste.
fn arranged(cards: Vec<Card>, made: &Made) -> Vec<Item> {
    let plain = made.text.is_empty() && !made.mine;
    let mut view = Vec::new();
    if plain && made.filter.is_none_or(|kind| kind == Kind::Playlist) {
        view.push(Item::Fixed(Route::Liked));
        if made.files {
            view.push(Item::Fixed(Route::Files));
        }
    }
    if plain && (made.filter == Some(Kind::Show)) {
        view.push(Item::Fixed(Route::Episodes));
    }
    // Une recherche ou un filtre montrent tout à plat : un dossier fermé y cacherait des résultats.
    let folders = plain && made.filter.is_none_or(|kind| kind == Kind::Playlist);
    let (mut pinned, mut rest): (Vec<Card>, Vec<Card>) = cards.into_iter().partition(|card| made.pins.contains(&card.uri));
    pinned.sort_by_cached_key(|card| made.pins.iter().position(|uri| *uri == card.uri));
    view.extend(pinned.into_iter().map(|card| Item::Card { card, pinned: true, inside: false }));
    if folders {
        for (index, folder) in made.folders.iter().enumerate() {
            let (inside, others): (Vec<Card>, Vec<Card>) = rest.into_iter().partition(|card| folder.items.contains(&card.uri));
            rest = others;
            view.push(Item::Folder { place: Place::Own(index), name: folder.name.clone(), count: inside.len(), open: folder.open });
            if folder.open {
                view.extend(inside.into_iter().map(|card| Item::Card { card, pinned: false, inside: true }));
            }
        }
        // Ce qui est rangé dans Unisson passe avant le rangement de l'appli Spotify.
        for folder in made.theirs.iter() {
            let (inside, others): (Vec<Card>, Vec<Card>) = rest.into_iter().partition(|card| folder.items.contains(&card.uri));
            rest = others;
            if inside.is_empty() {
                continue;
            }
            let open = made.unfolded.contains(&folder.id);
            view.push(Item::Folder { place: Place::Spotify(folder.id.clone()), name: folder.name.clone(), count: inside.len(), open });
            if open {
                view.extend(inside.into_iter().map(|card| Item::Card { card, pinned: false, inside: true }));
            }
        }
    }
    view.extend(rest.into_iter().map(|card| Item::Card { card, pinned: false, inside: false }));
    view
}

fn rect_below(rest: Rect, area: Rect) -> Rect {
    Rect::from_min_max(rest.min, pos2(rest.right(), area.bottom().max(rest.top())))
}

fn caption(ui: &mut Ui, text: &str) {
    let (_, rect) = ui.allocate_space(vec2(ui.available_width(), 26.0));
    paint_line(ui, pos2(rect.left() + 12.0, rect.center().y), text, strong(12.5), SOFT, rect.width() - 20.0);
}

fn create_menu(ui: &mut Ui, cx: &mut Cx) {
    if menu_item(ui, icons::LIST_MUSIC, "Créer une playlist", false) {
        cx.open(Dialog::NewPlaylist(String::new()));
    }
    if menu_item(ui, icons::FOLDER_PLUS, "Créer un dossier", false) {
        cx.open(Dialog::NewFolder { name: String::new(), item: None });
    }
    if menu_item(ui, icons::HEADPHONES, "Lancer un Jam", false) {
        cx.go(Route::Jam);
    }
    if !cx.state.session.preferences.local.on && menu_item(ui, icons::FOLDER_OPEN, "Ajouter mes fichiers locaux", false) {
        cx.go(Route::Files);
    }
}

#[derive(Clone, Copy)]
struct Shape {
    narrow: bool,
    compact: bool,
}

fn background(ui: &Ui, rect: Rect, id: Id, on: bool, hovered: bool) -> Rect {
    let frame = rect.shrink2(vec2(6.0, 1.0));
    let hover = ui.ctx().animate_bool_with_time(id.with("survol"), hovered, quick());
    let fill = if on { 22.0 + 10.0 * hover } else { 15.0 * hover };
    if fill > 0.0 {
        ui.painter().rect_filled(frame, 8, Color32::from_white_alpha(widgets::round(fill)));
    }
    frame
}

impl Item {
    fn name(&self) -> &str {
        match self {
            Self::Fixed(Route::Liked) => "Titres likés",
            Self::Fixed(Route::Files) => "Fichiers locaux",
            Self::Fixed(_) => "Épisodes gardés",
            Self::Card { card, .. } => &card.name,
            Self::Folder { name, .. } => name,
        }
    }

    fn id(&self, base: Id) -> Id {
        match self {
            Self::Fixed(route) => base.with(match route {
                Route::Liked => "likés",
                Route::Files => "fichiers",
                _ => "épisodes",
            }),
            Self::Card { card, .. } => base.with(&card.uri),
            Self::Folder { place, .. } => base.with(("dossier", place)),
        }
    }

    fn route(&self) -> Option<Route> {
        match self {
            Self::Fixed(route) => Some(route.clone()),
            Self::Card { card, .. } => Some(card_route(card)),
            Self::Folder { .. } => None,
        }
    }

    /// Adresse à lancer. Les épisodes gardés et les dossiers n'en ont pas.
    fn uri(&self) -> Option<&str> {
        match self {
            Self::Fixed(Route::Liked) => Some(LIKED),
            Self::Fixed(Route::Files) => Some(FILES),
            Self::Card { card, .. } => Some(&card.uri),
            Self::Fixed(_) | Self::Folder { .. } => None,
        }
    }

    fn detail(&self) -> String {
        match self {
            Self::Fixed(Route::Files) => "Sur cet ordinateur".to_owned(),
            Self::Fixed(_) => "Playlist".to_owned(),
            Self::Folder { count: 0, .. } => "Dossier vide".to_owned(),
            Self::Folder { count, .. } => format!("Dossier · {}", crate::format::count(*count, "élément")),
            Self::Card { card, .. } => {
                let kind = kind_name(card.kind);
                if card.detail.is_empty() || card.detail == kind { kind.to_owned() } else { format!("{kind} · {}", card.detail) }
            }
        }
    }

    fn picture(&self, ui: &Ui, cx: &mut Cx, art: Rect, size: Size) {
        match self {
            Self::Fixed(Route::Liked) => crate::pages::liked_art(ui, art, 7.0, art.width() * 0.42),
            Self::Fixed(Route::Files) => crate::pages::files_art(ui, art, 7.0, art.width() * 0.42),
            Self::Fixed(_) => {
                ui.painter().rect_filled(art, 7, music());
                paint_icon(ui, art.center(), icons::CIRCLE_CHECK, art.width() * 0.44, ON_MUSIC);
            }
            Self::Card { card, .. } => picture(ui, cx, art, card, size, 7.0),
            Self::Folder { open, .. } => {
                ui.painter().rect_filled(art, 7, RAISED);
                paint_icon(ui, art.center(), if *open { icons::FOLDER_OPEN } else { icons::FOLDER }, art.width() * 0.44, SOFT);
            }
        }
    }

    /// Clic, double clic, menu et dépôt, communs aux trois affichages. Rend vrai quand le contexte joue.
    fn act(&self, ui: &mut Ui, cx: &mut Cx, open: &Response, frame: Rect) {
        match self {
            Self::Card { card, .. } => {
                if card.kind == Kind::Playlist {
                    drop_tracks(ui, cx, frame, card);
                }
                if open.drag_started() {
                    DragAndDrop::set_payload(ui.ctx(), Moved(card.uri.clone()));
                }
                menu(Popup::context_menu(open), |ui| card_menu(ui, cx, card));
                if open.double_clicked() {
                    return play_card(cx, card);
                }
            }
            Self::Folder { place: Place::Spotify(id), open: opened, .. } => {
                if open.clicked() {
                    let opened = *opened;
                    cx.prefer(|preferences| {
                        preferences.open_folders.retain(|known| known != id);
                        if !opened {
                            preferences.open_folders.push(id.clone());
                        }
                    });
                }
                menu(Popup::context_menu(open), |ui| create_menu(ui, cx));
            }
            Self::Folder { place: Place::Own(index), name, open: opened, .. } => {
                let index = *index;
                drop_in_folder(ui, cx, frame, index);
                menu(Popup::context_menu(open), |ui| folder_menu(ui, cx, index, name));
                if open.clicked() {
                    let opened = *opened;
                    cx.prefer(|preferences| {
                        if let Some(folder) = preferences.folders.get_mut(index) {
                            folder.open = !opened;
                        }
                    });
                }
            }
            Self::Fixed(_) => {}
        }
        if open.clicked()
            && let Some(route) = self.route()
        {
            cx.go(route);
        }
    }
}

/// Élément de la bibliothèque tenu à la souris, pour le ranger dans un dossier.
struct Moved(String);

fn drop_in_folder(ui: &Ui, cx: &Cx, frame: Rect, index: usize) {
    if DragAndDrop::payload::<Moved>(ui.ctx()).is_none() || !under_pointer(ui, frame) {
        return;
    }
    ui.painter().rect_stroke(frame, 8, Stroke::new(2.0, music()), StrokeKind::Inside);
    if ui.input(|input| input.pointer.any_released())
        && let Some(moved) = DragAndDrop::take_payload::<Moved>(ui.ctx())
    {
        cx.prefer(|preferences| put_in_folder(&mut preferences.folders, &moved.0, Some(index)));
    }
}

fn folder_menu(ui: &mut Ui, cx: &mut Cx, index: usize, name: &str) {
    if menu_item(ui, icons::PENCIL, "Renommer", false) {
        cx.open(Dialog::RenameFolder { old: name.to_owned(), name: name.to_owned() });
    }
    // Les éléments retournent dans la liste : rien n'est perdu.
    if menu_item(ui, icons::TRASH_2, "Supprimer le dossier", false) {
        cx.prefer(|preferences| {
            if index < preferences.folders.len() {
                preferences.folders.remove(index);
            }
        });
    }
    menu_separator(ui);
    create_menu(ui, cx);
}

fn row(ui: &mut Ui, cx: &mut Cx, rect: Rect, base: Id, item: &Item, shape: Shape, route: &Route) {
    let id = item.id(base);
    let name = item.name();
    let sense = if matches!(item, Item::Card { .. }) { Sense::click_and_drag() } else { Sense::click() };
    let open = ui.interact(rect, id, sense).on_hover_cursor(CursorIcon::PointingHand);
    open.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
    let frame = background(ui, rect, id, item.route().as_ref() == Some(route), open.contains_pointer());
    widgets::focus_ring(ui, &open, frame, 8);
    let (pinned, inside) = match item {
        Item::Card { pinned, inside, .. } => (*pinned, *inside),
        _ => (matches!(item, Item::Fixed(_)), false),
    };
    let Heard { here: playing, running } = item.uri().map_or(Heard { here: false, running: false }, |uri| heard(cx, uri));
    let ink = if playing { music() } else { TEXT };
    let y = rect.center().y;
    let indent = if inside && !shape.narrow { 16.0 } else { 0.0 };
    let mut left = rect.left() + 14.0 + indent;
    let mut lit = None;
    if !shape.compact {
        let x = if shape.narrow { rect.center().x } else { left + ART / 2.0 };
        let art = Rect::from_center_size(pos2(x, y), vec2(ART, ART));
        item.picture(ui, cx, art, Size::Small);
        if let Some(uri) = item.uri().filter(|_| !shape.narrow && open.contains_pointer()) {
            lit = cover_play(ui, cx, art, id, item, uri, running);
        } else if shape.narrow && playing {
            ui.painter().rect_stroke(art, 8, Stroke::new(2.0, music()), StrokeKind::Outside);
        }
        left = art.right() + 12.0;
    } else if matches!(item, Item::Folder { .. }) {
        paint_icon(ui, pos2(left + 8.0, y), icons::FOLDER, 15.0, SOFT);
        left += 24.0;
    }
    if !shape.narrow {
        let mut right = rect.right() - 14.0;
        if running {
            widgets::bars(ui, pos2(right - 10.0, y), music());
            right -= 28.0;
        } else if let Item::Folder { open, .. } = item {
            paint_icon(ui, pos2(right - 8.0, y), if *open { icons::CHEVRON_DOWN } else { icons::CHEVRON_RIGHT }, 16.0, SOFT);
            right -= 24.0;
        }
        let detail = item.detail();
        if shape.compact {
            let used = paint_line(ui, pos2(left, y), name, strong(14.0), ink, (right - left) * 0.78);
            let rest = left + used + 8.0;
            if pinned {
                paint_icon(ui, pos2(rest + 5.0, y), icons::PIN, 12.0, music());
            } else {
                paint_line(ui, pos2(rest, y), &detail, body(13.0), SOFT, right - rest);
            }
        } else {
            paint_line(ui, pos2(left, y - 9.5), name, strong(14.5), ink, right - left);
            let mut below = left;
            if pinned {
                paint_icon(ui, pos2(left + 6.0, y + 11.0), icons::PIN, 12.5, music());
                below += 18.0;
            }
            paint_line(ui, pos2(below, y + 10.5), &detail, body(13.0), SOFT, right - below);
        }
    }
    let open = if shape.narrow { open.on_hover_text(name) } else { open };
    if lit != Some(true) {
        item.act(ui, cx, &open, frame);
    }
}

/// Lecture depuis la pochette survolée. `Some(true)` si le clic a été pris.
fn cover_play(ui: &Ui, cx: &Cx, art: Rect, id: Id, item: &Item, uri: &str, running: bool) -> Option<bool> {
    let label = if running { format!("Mettre {} en pause", item.name()) } else { format!("Lancer {}", item.name()) };
    let play = ui.interact(art, id.with("lire"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    play.widget_info(|| WidgetInfo::labeled(Role::Button, true, &label));
    let dark = Color32::from_black_alpha(if play.hovered() { 170 } else { 120 });
    let round = matches!(item, Item::Card { card, .. } if card.kind == Kind::Artist);
    ui.painter().rect_filled(art, if round { art.width() / 2.0 } else { 7.0 }, dark);
    paint_icon(ui, art.center(), if running { icons::PAUSE_FILLED } else { icons::PLAY_FILLED }, 19.0, TEXT);
    let clicked = play.on_hover_text(label).clicked();
    if clicked {
        play_or_pause(cx, uri);
    }
    Some(clicked)
}

fn grid(ui: &mut Ui, cx: &mut Cx, base: Id, view: &[Item], route: &Route) {
    const TEXTS: f32 = 44.0;
    let width = ui.available_width() - 12.0;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let columns = ((width / 118.0) as usize).max(2);
    #[allow(clippy::cast_precision_loss)]
    let cell = (width / columns as f32).floor();
    widgets::visible_rows(ui, view.len().div_ceil(columns), cell + TEXTS, |ui, line, rect| {
        for (column, item) in view.iter().skip(line * columns).take(columns).enumerate() {
            #[allow(clippy::cast_precision_loss)]
            let left = rect.left() + 6.0 + cell * column as f32;
            let tile = Rect::from_min_size(pos2(left, rect.top()), vec2(cell, cell + TEXTS));
            let id = item.id(base);
            let sense = if matches!(item, Item::Card { .. }) { Sense::click_and_drag() } else { Sense::click() };
            let open = ui.interact(tile, id, sense).on_hover_cursor(CursorIcon::PointingHand);
            open.widget_info(|| WidgetInfo::labeled(Role::Button, true, item.name()));
            let on = item.route().as_ref() == Some(route);
            let hover = if on || open.contains_pointer() { 20 } else { 0 };
            ui.painter().rect_filled(tile, 8, Color32::from_white_alpha(hover));
            widgets::focus_ring(ui, &open, tile, 8);
            let art = Rect::from_min_size(tile.min + vec2(8.0, 8.0), vec2(cell - 16.0, cell - 16.0));
            item.picture(ui, cx, art, Size::Medium);
            let playing = item.uri().is_some_and(|uri| heard(cx, uri).here);
            let mut taken = false;
            if let Some(uri) = item.uri().filter(|_| open.contains_pointer()) {
                let running = playing && !cx.state.player.paused;
                let label = if running { format!("Mettre {} en pause", item.name()) } else { format!("Lancer {}", item.name()) };
                let center = art.right_bottom() - vec2(21.0, 21.0);
                taken = widgets::play_circle(ui, center, 17.0, id.with("lire"), &label, running).clicked();
                if taken {
                    play_or_pause(cx, uri);
                }
            }
            let ink = if playing { music() } else { TEXT };
            paint_line(ui, pos2(art.left(), art.bottom() + 15.0), item.name(), strong(13.5), ink, art.width());
            paint_line(ui, pos2(art.left(), art.bottom() + 33.0), &item.detail(), body(12.5), SOFT, art.width());
            if !taken {
                item.act(ui, cx, &open, tile);
            }
        }
    });
}

fn under_pointer(ui: &Ui, frame: Rect) -> bool {
    ui.input(|input| input.pointer.interact_pos()).is_some_and(|pointer| frame.contains(pointer) && ui.clip_rect().contains(pointer))
}

/// Lâcher des titres sur une playlist les y ajoute.
fn drop_tracks(ui: &Ui, cx: &Cx, frame: Rect, card: &Card) {
    let Some(dragged) = DragAndDrop::payload::<Dragged>(ui.ctx()) else { return };
    if !under_pointer(ui, frame) {
        return;
    }
    ui.painter().rect(frame, 10, Color32::TRANSPARENT, Stroke::new(2.0, PEOPLE), StrokeKind::Inside);
    if ui.input(|input| input.pointer.any_released()) {
        DragAndDrop::clear_payload(ui.ctx());
        cx.send(Command::AddToPlaylist {
            playlist: card.id.clone(),
            playlist_name: card.name.clone(),
            tracks: Arc::clone(&dragged.tracks),
            twice: false,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(name: &str) -> Card {
        Card {
            kind: Kind::Playlist,
            id: name.to_owned(),
            uri: format!("spotify:playlist:{name}"),
            name: name.to_owned(),
            detail: String::new(),
            image: None,
            date: String::new(),
        }
    }

    #[test]
    fn range_les_epingles_puis_les_dossiers() {
        let uri = |name: &str| format!("spotify:playlist:{name}");
        let folder =
            |name: &str, items: &[&str], open| Folder { name: name.into(), items: items.iter().map(|item| uri(item)).collect(), open };
        let mut made = Made {
            revisions: [0; 5],
            recent: Arc::default(),
            filter: None,
            mine: false,
            text: String::new(),
            sort: LibrarySort::Added,
            pins: vec![uri("d"), uri("a")],
            files: false,
            theirs: Arc::new(vec![SpotifyFolder { id: "1".into(), name: "Soirées".into(), items: vec![uri("b"), uri("e")] }]),
            unfolded: vec!["1".into()],
            folders: vec![folder("Ouvert", &["b"], true), folder("Fermé", &["c"], false)],
        };
        let names = |made: &Made| -> Vec<String> {
            arranged(["a", "b", "c", "d", "e"].map(card).to_vec(), made).iter().map(|item| item.name().to_owned()).collect()
        };
        assert_eq!(names(&made), ["Titres likés", "d", "a", "Ouvert", "b", "Fermé", "Soirées", "e"]);
        made.files = true;
        assert_eq!(names(&made)[..2], ["Titres likés", "Fichiers locaux"]);
        // Une recherche oublie les dossiers : rien ne doit y rester caché.
        made.text = "x".into();
        assert_eq!(names(&made), ["d", "a", "b", "c", "e"]);
    }
}
