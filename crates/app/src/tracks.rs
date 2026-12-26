//! Listes de titres : lignes, sélection, menus, tri et déplacement à la souris.

use std::cmp::Ordering;
use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use eframe::egui::{
    self, Color32, CursorIcon, DragAndDrop, Id, Key, Modifiers, Popup, Rect, Response, Role, Sense, Stroke, Ui, WidgetInfo, pos2, vec2,
};
use unisson_core::model::{Named, Page, Track};
use unisson_core::{Command, LinkStatus, Remote, SpotifyJamStep, shareable};
use unisson_protocol::JamAction;

use crate::cx::{Cx, Dragged};
use crate::dialogs::{Dialog, Purpose};
use crate::format::{self, duration};
use crate::icons;
use crate::pages::{Chunks, Route};
use crate::pictures::Size;
use crate::theme::{LINE, MUSIC, PEOPLE, QUICK, RAISED, SOFT, TEXT, body, mix, strong};
use crate::widgets::{self, IconButton, menu, menu_item, menu_separator, paint_icon, paint_line};

pub const ROW: f32 = 56.0;
const HEADER: f32 = 34.0;

pub fn artist_routes(artists: &[Named], episode: bool) -> Vec<(&str, Option<Route>)> {
    let route = if episode { Route::Show } else { Route::Artist };
    artists.iter().map(|artist| (artist.name.as_str(), artist.id.clone().map(route))).collect()
}

fn album_route(track: &Track) -> Option<Route> {
    let id = track.album.as_ref()?.id.clone()?;
    Some(if track.is_episode() { Route::Show(id) } else { Route::Album(id) })
}

/// Adresse web d'un élément à partir de son adresse Spotify.
pub fn link(uri: &str) -> String {
    let mut parts = uri.split(':').skip(1);
    format!("https://open.spotify.com/{}/{}", parts.next().unwrap_or_default(), parts.next().unwrap_or_default())
}

// --- Menu ------------------------------------------------------------------

/// D'où viennent les titres : le menu en dépend.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin<'a> {
    Elsewhere,
    Liked,
    /// Playlist dont l'utilisateur peut changer le contenu.
    Playlist(&'a str),
}

/// Ce que l'utilisateur vient de changer dans la liste. La page l'applique aussitôt.
pub enum Change {
    Removed(Vec<String>),
    /// Des positions croissantes, à placer avant celle de `before`.
    Moved {
        from: Vec<usize>,
        before: usize,
    },
}

/// Si ce titre est liké : demandé à l'ouverture du menu, `None` en attendant.
fn liked(ui: &Ui, cx: &Cx, uri: &str) -> Option<bool> {
    if cx.state.player.is_current(uri) {
        return cx.state.player.saved;
    }
    let id = Id::unique(("aimé", uri, cx.state.library));
    let remote = ui.data(|data| data.get_temp::<Remote<Vec<bool>>>(id)).unwrap_or_else(|| {
        let wanted = [uri.to_owned()];
        let remote = cx.core.fetch(|api| async move { api.saved(&wanted).await });
        ui.data_mut(|data| data.insert_temp(id, remote.clone()));
        remote
    });
    remote.get()?.ok()?.first().copied()
}

pub fn track_menu(ui: &mut Ui, cx: &mut Cx, track: &Track) {
    tracks_menu(ui, cx, std::slice::from_ref(track), Origin::Elsewhere);
}

pub fn tracks_menu(ui: &mut Ui, cx: &mut Cx, tracks: &[Track], origin: Origin) -> Option<Change> {
    let first = tracks.first()?;
    let single = tracks.len() == 1;
    let uris = || tracks.iter().map(|track| track.uri.clone()).collect::<Vec<_>>();
    let mut change = None;
    if !single {
        let (_, rect) = ui.allocate_space(vec2(ui.available_width(), 28.0));
        paint_line(
            ui,
            pos2(rect.left() + 12.0, rect.center().y),
            &format!("{} titres sélectionnés", tracks.len()),
            strong(13.0),
            SOFT,
            rect.width(),
        );
    }
    let in_jam = cx.state.social.jam.is_some();
    let in_spotify_jam = cx.state.spotify_jam.room.is_some();
    let label = match (in_spotify_jam, in_jam) {
        (true, _) => "Ajouter au Jam",
        (false, true) => "Ajouter au jam",
        (false, false) => "Ajouter à la file",
    };
    if menu_item(ui, icons::LIST_PLUS, label, false) {
        cx.send(Command::EnqueueAll(Arc::from(tracks)));
    }
    if single && !in_jam && !in_spotify_jam && !first.is_episode() {
        if menu_item(ui, icons::HEADPHONES, "Lancer un Jam", false) {
            // Sans la connexion des Jams, la page explique comment l'activer.
            if cx.state.spotify_jam.step == SpotifyJamStep::Ready {
                cx.send(Command::CreateSpotifyJamWith(first.clone()));
            }
            cx.go(Route::Jam);
        }
        if cx.state.social.status == LinkStatus::Online
            && shareable(first).is_some()
            && menu_item(ui, icons::HEADPHONES, "Lancer un jam par code", false)
        {
            cx.send(Command::CreateJamWith(first.clone()));
            cx.go(Route::Jam);
        }
    }
    if menu_item(ui, icons::PLUS, "Ajouter à une playlist", false) {
        let dialog = Dialog::pick_playlist(cx, Arc::from(tracks));
        cx.open(dialog);
    }
    let saved = origin == Origin::Liked || (single && liked(ui, cx, &first.uri) == Some(true));
    let (icon, label) = match (saved, first.is_episode()) {
        (true, false) => (icons::HEART_FILLED, "Retirer des titres likés"),
        (false, false) => (icons::HEART, "Ajouter aux titres likés"),
        (true, true) => (icons::CIRCLE_CHECK, "Retirer des épisodes gardés"),
        (false, true) => (icons::CIRCLE_CHECK, "Garder l'épisode"),
    };
    if menu_item(ui, icon, label, false) {
        if single {
            cx.send(Command::Save { uri: first.uri.clone(), name: first.name.clone(), saved: !saved });
        } else {
            cx.send(Command::SaveTracks { uris: uris(), saved: !saved });
        }
        if origin == Origin::Liked {
            change = Some(Change::Removed(uris()));
        }
    }
    if let Origin::Playlist(playlist) = origin
        && menu_item(ui, icons::LIST_X, "Retirer de cette playlist", false)
    {
        cx.send(Command::RemoveFromPlaylist { playlist: playlist.to_owned(), uris: uris() });
        change = Some(Change::Removed(uris()));
    }
    if !single {
        return change;
    }
    if cx.state.social.status == LinkStatus::Online && shareable(first).is_some() && menu_item(ui, icons::SEND, "Envoyer à un ami", false)
    {
        cx.open(Dialog::PickFriend(Purpose::Share(first.clone())));
    }
    if cx.state.spotify_jam.step == SpotifyJamStep::Ready
        && !first.uri.contains(":local:")
        && menu_item(ui, icons::SEND, "Envoyer sur Spotify", false)
    {
        cx.open(Dialog::SendOnSpotify(first.clone()));
    }
    menu_separator(ui);
    if first.is_episode() {
        if let Some(route) = album_route(first)
            && menu_item(ui, icons::PODCAST, "Voir le podcast", false)
        {
            cx.go(route);
        }
    } else {
        for artist in first.artists.iter().take(4) {
            if let Some(id) = &artist.id
                && menu_item(ui, icons::USER_ROUND, &format!("Voir {}", artist.name), false)
            {
                cx.go(Route::Artist(id.clone()));
            }
        }
        if let Some(route) = album_route(first)
            && menu_item(ui, icons::DISC_3, "Voir l'album", false)
        {
            cx.go(route);
        }
    }
    if menu_item(ui, icons::LINK, "Copier le lien", false) {
        cx.copy(ui.ctx(), &link(&first.uri), "Lien copié.");
    }
    change
}

// --- Une ligne ---------------------------------------------------------------

pub struct Row<'a> {
    pub track: &'a Track,
    /// Numéro à la place de la pochette, dans un album.
    pub number: Option<usize>,
    /// À la place de l'album.
    pub note: Option<&'a str>,
    /// Entrée d'un jam que l'on peut retirer.
    pub entry: Option<u64>,
}

/// Bords des colonnes, communs aux lignes et à leur en-tête.
struct Columns {
    left: f32,
    side: Option<f32>,
    date: Option<f32>,
    right: f32,
}

impl Columns {
    /// Les colonnes disparaissent quand la place manque, le nom du titre jamais.
    fn new(rect: Rect, side: bool, date: bool) -> Self {
        let width = rect.width();
        let date = date && width > 700.0;
        let share = if date { 0.5 } else { 0.6 };
        Self {
            left: rect.left() + 62.0,
            side: (side && width > 520.0).then(|| rect.left() + (width * share).round()),
            date: date.then(|| rect.left() + (width * 0.76).round()),
            right: rect.right() - 98.0,
        }
    }

    fn after_name(&self) -> f32 {
        self.side.or(self.date).unwrap_or(self.right)
    }
}

struct Drawn {
    area: Response,
    more: Response,
    play: bool,
}

/// Dessine un titre. Vrai si l'utilisateur veut le lire.
pub fn row(ui: &mut Ui, cx: &mut Cx, rect: Rect, id: Id, row: &Row) -> bool {
    let drawn = draw(ui, cx, rect, id, row, false, false);
    let entry = row.entry;
    let mut content = |ui: &mut Ui| {
        track_menu(ui, cx, row.track);
        if let Some(entry) = entry {
            menu_separator(ui);
            if menu_item(ui, icons::TRASH_2, "Retirer de la file", true) {
                cx.send(Command::Jam(JamAction::Dequeue { entry }));
            }
        }
    };
    menu(Popup::menu(&drawn.more), &mut content);
    menu(Popup::context_menu(&drawn.area), &mut content);
    drawn.play
}

fn draw(ui: &mut Ui, cx: &mut Cx, rect: Rect, id: Id, row: &Row, selected: bool, movable: bool) -> Drawn {
    let Row { track, number, note, .. } = *row;
    let current = cx.state.player.is_current(&track.uri);
    let playing = current && !cx.state.player.paused;
    let area = ui.interact(rect, id, if movable { Sense::click_and_drag() } else { Sense::CLICK });
    let hovered = area.hovered() || area.contains_pointer();
    let hover = ui.ctx().animate_bool_with_time(id.with("survol"), hovered, QUICK);
    if selected {
        ui.painter().rect_filled(rect, 10, LINE);
    } else if hover > 0.0 {
        ui.painter().rect_filled(rect, 10, RAISED.gamma_multiply(0.75 * hover));
    }
    if !track.playable {
        ui.set_opacity(0.45);
    }

    let middle = rect.center().y;
    let square = Rect::from_center_size(pos2(rect.left() + 28.0, middle), vec2(40.0, 40.0));
    let play = ui.interact(square, id.with("lire"), if track.playable { Sense::click() } else { Sense::hover() });
    play.widget_info(|| WidgetInfo::labeled(Role::Button, track.playable, format!("Lire {}", track.name)));
    let covered = playing || hovered || play.has_focus();
    if let Some(number) = number {
        if !covered {
            ui.painter().text(square.center(), egui::Align2::CENTER_CENTER, number, body(14.0), if current { MUSIC } else { SOFT });
        }
    } else if covered {
        widgets::paint_cover(ui, cx, square, track.image.as_deref(), Size::Small, 6.0);
        ui.painter().rect_filled(square, 6, Color32::from_black_alpha(135));
    } else {
        widgets::cover(ui, cx, square, track.image.as_deref(), Size::Small, 6.0);
    }
    if playing && !hovered {
        widgets::bars(ui, square.center(), MUSIC);
    } else if covered && track.playable {
        paint_icon(ui, square.center(), if playing { icons::PAUSE_FILLED } else { icons::PLAY_FILLED }, 16.0, TEXT);
    }
    widgets::focus_ring(ui, &play, square, 6);

    let columns = Columns::new(rect, note.is_some() || (number.is_none() && track.album.is_some()), track.added.is_some());
    let width = columns.after_name() - columns.left - 16.0;
    paint_line(ui, pos2(columns.left, middle - 9.5), &track.name, strong(14.5), if current { MUSIC } else { TEXT }, width);
    let mut below = pos2(columns.left, middle + 10.5);
    if track.explicit {
        let mark = Rect::from_center_size(pos2(below.x + 7.0, below.y), vec2(14.0, 14.0));
        ui.painter().rect_filled(mark, 3, SOFT.gamma_multiply(0.85));
        ui.painter().text(mark.center(), egui::Align2::CENTER_CENTER, "E", strong(10.0), crate::theme::GROUND);
        below.x += 20.0;
    }
    let artists = artist_routes(&track.artists, track.is_episode());
    widgets::links(ui, cx, below, columns.left + width - below.x, 13.0, id.with("artistes"), &artists);
    if let Some(side) = columns.side {
        let width = columns.date.unwrap_or(columns.right) - side - 12.0;
        if let Some(note) = note {
            paint_line(ui, pos2(side, middle), note, body(13.5), SOFT, width);
        } else if let Some(album) = &track.album {
            widgets::links(ui, cx, pos2(side, middle), width, 13.5, id.with("album"), &[(&album.name, album_route(track))]);
        }
    }
    if let (Some(date), Some(added)) = (columns.date, &track.added) {
        paint_line(ui, pos2(date, middle), &format::iso_date(added), body(13.5), SOFT, columns.right - date - 4.0);
    }
    let length = duration(Duration::from_millis(track.duration_ms));
    ui.painter().text(pos2(rect.right() - 48.0, middle), egui::Align2::RIGHT_CENTER, length, body(13.5), SOFT);
    ui.set_opacity(1.0);

    let more = IconButton::new(icons::ELLIPSIS, &format!("Options pour {}", track.name)).show(
        ui,
        pos2(rect.right() - 22.0, middle),
        id.with("options"),
    );
    let clicked = play.on_hover_cursor(CursorIcon::PointingHand).clicked();
    if clicked && current {
        // Le bouton de la ligne en cours met en pause et reprend, il ne relance pas.
        cx.send(Command::Toggle);
    }
    Drawn { play: track.playable && ((clicked && !current) || area.double_clicked()), area, more }
}

// --- Une liste ---------------------------------------------------------------

#[derive(Clone, Default)]
struct Selection {
    rows: BTreeSet<usize>,
    /// Ligne d'où part une sélection étendue avec Maj.
    anchor: usize,
    /// Une liste qui change oublie sa sélection.
    revision: u64,
}

pub struct List<'a> {
    pub salt: &'a str,
    pub tracks: &'a [Track],
    /// Adresse Spotify de la liste, pour que la lecture continue au-delà des titres chargés.
    pub context: Option<&'a str>,
    pub numbered: bool,
    pub origin: Origin<'a>,
    /// L'ordre montré est celui de la playlist, et l'utilisateur peut le changer.
    pub sortable: bool,
    pub revision: u64,
}

pub fn list(ui: &mut Ui, cx: &mut Cx, salt: &str, tracks: &[Track], context: Option<&str>, numbered: bool) {
    let list = List { salt, tracks, context, numbered, origin: Origin::Elsewhere, sortable: false, revision: tracks.len() as u64 };
    list.show(ui, cx);
}

impl List<'_> {
    pub fn show(self, ui: &mut Ui, cx: &mut Cx) -> Option<Change> {
        let Self { salt, tracks, context, numbered, origin, sortable, revision } = self;
        let id = ui.scope_id().with(salt);
        let memory = id.with("sélection");
        let mut selection =
            ui.data(|data| data.get_temp::<Selection>(memory)).filter(|known| known.revision == revision).unwrap_or_default();
        selection.revision = revision;
        let before = selection.rows.clone();
        let (mut wanted, mut change) = (None, None);
        let top = ui.cursor().top();
        let modifiers = ui.input(|input| input.modifiers);

        widgets::visible_rows(ui, tracks.len(), ROW, |ui, index, rect| {
            let track = &tracks[index];
            // Le numéro d'album repart de un à chaque disque.
            let number = numbered.then(|| 1 + tracks[..index].iter().filter(|other| other.disc == track.disc).count());
            let picked = selection.rows.contains(&index);
            let drawn = draw(ui, cx, rect, id.with(index), &Row { track, number, note: None, entry: None }, picked, true);
            if drawn.play {
                wanted = Some(index);
            }
            if drawn.area.clicked() {
                select(&mut selection, index, modifiers);
            }
            if (drawn.area.secondary_clicked() || drawn.more.clicked() || drawn.area.drag_started()) && !picked {
                select(&mut selection, index, Modifiers::NONE);
            }
            let chosen = || selection.rows.iter().filter_map(|row| tracks.get(*row)).cloned().collect::<Vec<_>>();
            if drawn.area.drag_started() {
                let rows = selection.rows.iter().copied().collect();
                DragAndDrop::set_payload(ui.ctx(), Dragged { tracks: chosen().into(), list: id, rows });
            }
            let mut content = |ui: &mut Ui| {
                if let Some(done) = tracks_menu(ui, cx, &chosen(), origin) {
                    change = Some(done);
                }
            };
            menu(Popup::menu(&drawn.more), &mut content);
            menu(Popup::context_menu(&drawn.area), &mut content);
        });

        let area = Rect::from_min_max(pos2(ui.max_rect().left(), top), pos2(ui.max_rect().right(), ui.cursor().top()));
        if sortable && let Some(moved) = drop_target(ui, id, area, tracks.len()) {
            change = Some(moved);
        }
        if ui.memory(|memory| memory.focused().is_none()) && !Popup::is_any_open(ui.ctx()) && !selection.rows.is_empty() {
            keys(ui, cx, tracks, origin, &mut selection, &mut wanted, &mut change);
        }
        if let Some(start) = wanted {
            cx.send(Command::Play { tracks: Arc::from(tracks), start, context: context.map(str::to_owned) });
        }
        if selection.rows != before || !selection.rows.is_empty() {
            ui.data_mut(|data| data.insert_temp(memory, selection));
        }
        change
    }
}

fn select(selection: &mut Selection, index: usize, modifiers: Modifiers) {
    if modifiers.shift {
        let (from, to) = (selection.anchor.min(index), selection.anchor.max(index));
        selection.rows = (from..=to).collect();
        return;
    }
    selection.anchor = index;
    if modifiers.command {
        if !selection.rows.remove(&index) {
            selection.rows.insert(index);
        }
    } else {
        selection.rows = BTreeSet::from([index]);
    }
}

fn keys(
    ui: &Ui,
    cx: &Cx,
    tracks: &[Track],
    origin: Origin,
    selection: &mut Selection,
    wanted: &mut Option<usize>,
    change: &mut Option<Change>,
) {
    let pressed = |modifiers: Modifiers, key: Key| ui.input_mut(|input| input.consume_key(modifiers, key));
    if pressed(Modifiers::COMMAND, Key::A) {
        selection.rows = (0..tracks.len()).collect();
    }
    if pressed(Modifiers::NONE, Key::Escape) {
        selection.rows.clear();
    }
    if pressed(Modifiers::NONE, Key::Enter) {
        *wanted = selection.rows.first().copied();
    }
    for (key, step) in [(Key::ArrowDown, 1), (Key::ArrowUp, -1)] {
        if pressed(Modifiers::NONE, key) && !tracks.is_empty() {
            let next = selection.anchor.saturating_add_signed(step).min(tracks.len() - 1);
            select(selection, next, Modifiers::NONE);
        }
    }
    if let Origin::Playlist(playlist) = origin
        && pressed(Modifiers::NONE, Key::Delete)
    {
        let uris: Vec<String> = selection.rows.iter().filter_map(|row| tracks.get(*row)).map(|track| track.uri.clone()).collect();
        cx.send(Command::RemoveFromPlaylist { playlist: playlist.to_owned(), uris: uris.clone() });
        *change = Some(Change::Removed(uris));
    }
}

/// Trait qui montre où tomberont les titres déplacés dans leur propre liste.
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn drop_target(ui: &Ui, list: Id, area: Rect, count: usize) -> Option<Change> {
    let dragged = DragAndDrop::payload::<Dragged>(ui.ctx()).filter(|dragged| dragged.list == list)?;
    let pointer = ui.input(|input| input.pointer.interact_pos())?;
    let clip = ui.clip_rect();
    if !clip.contains(pointer) {
        return None;
    }
    // Près d'un bord, la liste défile sous les titres tenus.
    const EDGE: f32 = 56.0;
    let push = (clip.top() + EDGE - pointer.y).max(0.0) - (pointer.y - clip.bottom() + EDGE).max(0.0);
    if push != 0.0 {
        ui.scroll_with_delta(vec2(0.0, push * 0.2));
        ui.ctx().request_repaint();
    }
    let before = (((pointer.y - area.top()) / ROW).round().max(0.0) as usize).min(count);
    let y = area.top() + ROW * before as f32;
    ui.painter().hline(area.left() + 6.0..=area.right() - 6.0, y, Stroke::new(3.0, PEOPLE));
    if !ui.input(|input| input.pointer.any_released()) {
        return None;
    }
    DragAndDrop::clear_payload(ui.ctx());
    Some(Change::Moved { from: dragged.rows.clone(), before })
}

/// Applique à la liste montrée ce que Spotify va faire de son côté.
pub fn reorder(tracks: &mut Vec<Track>, from: &[usize], before: usize) {
    let mut moved = Vec::with_capacity(from.len());
    let mut before = before;
    for index in from.iter().rev() {
        if *index < tracks.len() {
            moved.push(tracks.remove(*index));
            before -= usize::from(*index < before);
        }
    }
    for track in moved {
        tracks.insert(before.min(tracks.len()), track);
    }
}

// --- Tri et filtre -----------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Column {
    Name,
    Album,
    Date,
    Length,
}

/// Colonne, et vrai pour l'ordre inverse. `None` pour l'ordre de Spotify.
type Sort = Option<(Column, bool)>;

/// Une longue liste que l'on peut trier et filtrer. Trier demande de tout charger : cela ne se
/// fait que si l'utilisateur s'en sert.
#[derive(Default)]
pub struct Table {
    filter: String,
    filtering: bool,
    sort: Sort,
    view: Vec<Track>,
    /// Ce dont `view` est tirée.
    made_of: Option<(u64, String, Sort)>,
    views: u64,
}

fn folded(text: &str) -> String {
    text.to_lowercase()
}

fn compare(a: &Track, b: &Track, column: Column) -> Ordering {
    let album = |track: &Track| track.album.as_ref().map(|album| folded(&album.name)).unwrap_or_default();
    match column {
        Column::Name => folded(&a.name).cmp(&folded(&b.name)),
        Column::Album => album(a).cmp(&album(b)),
        Column::Date => a.added.cmp(&b.added),
        Column::Length => a.duration_ms.cmp(&b.duration_ms),
    }
}

impl Table {
    /// Bouton et champ de filtre, à placer dans la barre d'actions de la page.
    pub fn tools(&mut self, ui: &mut Ui) {
        if self.filtering {
            let (field, _) = widgets::text_field(ui, &mut self.filter, "Filtrer la liste", "Titre, artiste ou album", 210.0);
            if ui.input(|input| input.key_pressed(Key::Escape)) && (field.has_focus() || field.lost_focus()) {
                self.filter.clear();
                self.filtering = false;
            }
        } else if widgets::round_button(ui, icons::FILTER, "Filtrer la liste", false, SOFT).clicked() {
            self.filtering = true;
        }
    }

    fn altered(&self) -> bool {
        self.sort.is_some() || !self.filter.trim().is_empty()
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        cx: &mut Cx,
        chunks: &mut Chunks<Track>,
        context: Option<&str>,
        origin: Origin,
        load: impl Fn(u32) -> Remote<Page<Track>>,
    ) -> Option<Change> {
        self.header(ui, chunks.items.iter().any(|track| track.added.is_some()));
        if !self.altered() {
            self.made_of = None;
            let sortable = matches!(origin, Origin::Playlist(_));
            let list =
                List { salt: "titres", tracks: &chunks.items, context, numbered: false, origin, sortable, revision: chunks.revision };
            let change = list.show(ui, cx);
            chunks.more(ui, load);
            return change;
        }
        chunks.load_everything();
        let wanted = (chunks.revision, folded(self.filter.trim()), self.sort);
        if self.made_of.as_ref() != Some(&wanted) {
            let words: Vec<&str> = wanted.1.split_whitespace().collect();
            self.view = chunks.items.iter().filter(|track| matches(track, &words)).cloned().collect();
            if let Some((column, reversed)) = self.sort {
                self.view.sort_by(|a, b| if reversed { compare(b, a, column) } else { compare(a, b, column) });
            }
            self.views += 1;
            self.made_of = Some(wanted);
        }
        if self.view.is_empty() && chunks.complete() {
            widgets::empty(ui, "Aucun titre ne correspond", "Essaie avec un autre mot.");
        }
        // L'ordre montré n'est plus celui de Spotify : on lui donne les titres un par un.
        let list = List {
            salt: "titres",
            tracks: &self.view,
            context: None,
            numbered: false,
            origin,
            sortable: false,
            revision: self.views << 32,
        };
        let change = list.show(ui, cx);
        chunks.more(ui, load);
        change
    }

    fn header(&mut self, ui: &mut Ui, dated: bool) {
        let (id, rect) = ui.allocate_space(vec2(ui.available_width(), HEADER));
        let columns = Columns::new(rect, true, dated);
        let mut cell = |x: f32, column: Column, text: &str, spoken: &str, right: bool| {
            let sorted = self.sort.filter(|(sorted, _)| *sorted == column);
            let galley = ui.painter().layout_no_wrap(text.to_owned(), strong(13.0), SOFT);
            let size = vec2(galley.size().x + if sorted.is_some() { 20.0 } else { 0.0 }, 24.0);
            let left = if right { x - size.x } else { x };
            let area = Rect::from_min_size(pos2(left, rect.center().y - 12.0), size);
            let response = ui.interact(area, id.with(text), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            response.widget_info(|| WidgetInfo::labeled(Role::Button, true, spoken));
            let color = if sorted.is_some() || response.hovered() || response.has_focus() { TEXT } else { SOFT };
            ui.painter().galley_with_override_text_color(pos2(left, rect.center().y - galley.size().y / 2.0), galley, color);
            if let Some((_, reversed)) = sorted {
                let icon = if reversed { icons::ARROW_DOWN } else { icons::ARROW_UP };
                paint_icon(ui, pos2(area.right() - 8.0, rect.center().y), icon, 13.0, MUSIC);
            }
            if response.clicked() {
                self.sort = match sorted {
                    None => Some((column, false)),
                    Some((_, false)) => Some((column, true)),
                    Some((_, true)) => None,
                };
            }
        };
        cell(columns.left, Column::Name, "Titre", "Trier par titre", false);
        if let Some(side) = columns.side {
            cell(side, Column::Album, "Album", "Trier par album", false);
        }
        if let Some(date) = columns.date {
            cell(date, Column::Date, "Ajouté", "Trier par date d'ajout", false);
        }
        cell(rect.right() - 48.0, Column::Length, "Durée", "Trier par durée", true);
        ui.painter().hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, mix(RAISED, LINE, 0.5)));
        ui.add_space(6.0);
    }
}

fn matches(track: &Track, words: &[&str]) -> bool {
    let album = track.album.as_ref().map(|album| album.name.as_str()).unwrap_or_default();
    let text = folded(&format!("{} {} {album}", track.name, track.artist_names()));
    words.iter().all(|word| text.contains(word))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tracks() -> Vec<Track> {
        ["a", "b", "c", "d", "e"].iter().map(|name| Track { name: (*name).to_owned(), ..Track::default() }).collect()
    }

    fn names(tracks: &[Track]) -> String {
        tracks.iter().map(|track| track.name.as_str()).collect()
    }

    #[test]
    fn deplace_comme_spotify() {
        for (from, before, wanted) in
            [(vec![0], 5, "bcdea"), (vec![4], 0, "eabcd"), (vec![0, 3], 2, "badce"), (vec![1, 2], 2, "abcde"), (vec![0, 1], 4, "cdabe")]
        {
            let mut list = tracks();
            reorder(&mut list, &from, before);
            assert_eq!(names(&list), wanted, "{from:?} avant {before}");
        }
    }

    #[test]
    fn selectionne_comme_un_explorateur_de_fichiers() {
        let mut selection = Selection::default();
        select(&mut selection, 2, Modifiers::NONE);
        select(&mut selection, 5, Modifiers::SHIFT);
        assert_eq!(selection.rows, BTreeSet::from([2, 3, 4, 5]));
        select(&mut selection, 3, Modifiers::COMMAND);
        select(&mut selection, 8, Modifiers::COMMAND);
        assert_eq!(selection.rows, BTreeSet::from([2, 4, 5, 8]));
        select(&mut selection, 1, Modifiers::NONE);
        assert_eq!(selection.rows, BTreeSet::from([1]));
    }

    #[test]
    fn fait_un_lien_partageable() {
        assert_eq!(link("spotify:track:abc"), "https://open.spotify.com/track/abc");
    }
}
