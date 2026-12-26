//! Colonne de gauche : la bibliothèque, toujours sous la main.

use std::sync::Arc;

use eframe::egui::{
    self, Color32, CursorIcon, DragAndDrop, Id, Key, Popup, Rect, Role, ScrollArea, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2,
};
use unisson_core::Command;
use unisson_core::model::{Card, Kind};

use crate::cards::{card_menu, card_route, picture, play_card};
use crate::cx::{Cx, Dragged};
use crate::dialogs::Dialog;
use crate::icons;
use crate::pages::Route;
use crate::pictures::Size;
use crate::theme::{MUSIC, ON_MUSIC, PANEL, PEOPLE, QUICK, RAISED, SOFT, TEXT, body, mix, strong, title};
use crate::widgets::{self, IconButton, menu, menu_item, paint_icon, paint_line};

pub const NARROW: f32 = 76.0;
const ROW: f32 = 60.0;
const ART: f32 = 46.0;
const HEAD: f32 = 58.0;

const FILTERS: [(Kind, &str); 5] = [
    (Kind::Playlist, "Playlists"),
    (Kind::Artist, "Artistes"),
    (Kind::Album, "Albums"),
    (Kind::Show, "Podcasts"),
    (Kind::Book, "Livres audio"),
];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Sort {
    #[default]
    Recent,
    Name,
    Creator,
}

const SORTS: [(Sort, &str); 3] = [(Sort::Recent, "Écoutés récemment"), (Sort::Name, "Ordre alphabétique"), (Sort::Creator, "Par créateur")];

#[derive(Clone, PartialEq)]
struct Made {
    revisions: [u64; 5],
    recent: usize,
    filter: Option<Kind>,
    text: String,
    sort: Sort,
}

#[derive(Default)]
pub struct Sidebar {
    filter: Option<Kind>,
    text: String,
    searching: bool,
    sort: Sort,
    view: Vec<Card>,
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
        let made = Made {
            revisions: FILTERS.map(|(kind, _)| shelf.of(kind).revision),
            // L'adresse du partage suffit : l'historique est remplacé en entier à chaque lecture.
            recent: Arc::as_ptr(&cx.state.recent) as usize,
            filter: self.filter,
            text: self.text.trim().to_lowercase(),
            sort: self.sort,
        };
        if self.made.as_ref() == Some(&made) {
            return;
        }
        let kinds = FILTERS.iter().map(|(kind, _)| *kind).filter(|kind| self.filter.is_none_or(|wanted| wanted == *kind));
        self.view = kinds.flat_map(|kind| shelf.of(kind).items.iter().cloned()).collect();
        if !made.text.is_empty() {
            self.view.retain(|card| card.name.to_lowercase().contains(&made.text) || card.detail.to_lowercase().contains(&made.text));
        }
        match self.sort {
            // À égalité, l'ordre de Spotify reste : il est déjà du plus récent au plus ancien.
            Sort::Recent => {
                let rank = |card: &Card| cx.state.recent.iter().position(|uri| *uri == card.uri).unwrap_or(usize::MAX);
                self.view.sort_by_cached_key(rank);
            }
            Sort::Name => self.view.sort_by_cached_key(|card| card.name.to_lowercase()),
            Sort::Creator => self.view.sort_by_cached_key(|card| (card.detail.to_lowercase(), card.name.to_lowercase())),
        }
        self.made = Some(made);
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx, route: &Route, forced: bool) {
        let area = ui.max_rect();
        ui.painter().rect_filled(area, 0, PANEL);
        self.refresh(cx);
        ui.spacing_mut().item_spacing.y = 0.0;
        let narrow = area.width() <= NARROW;
        self.head(ui, cx, narrow, forced);
        if !narrow {
            self.filters(ui);
            self.tools(ui);
        }
        let view = std::mem::take(&mut self.view);
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            if self.filter.is_none_or(|kind| kind == Kind::Playlist) && self.text.trim().is_empty() {
                pinned(ui, cx, narrow, icons::HEART_FILLED, "Titres likés", &Route::Liked, route);
            }
            if self.filter == Some(Kind::Show) {
                pinned(ui, cx, narrow, icons::CIRCLE_CHECK, "Épisodes gardés", &Route::Episodes, route);
            }
            let id = ui.scope_id().with("élément");
            widgets::visible_rows(ui, view.len(), ROW, |ui, index, rect| {
                entry(ui, cx, rect, id.with(&view[index].uri), &view[index], narrow, route);
            });
            self.end(ui, cx, view.is_empty(), narrow);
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
        if IconButton::new(icons::PLUS, "Créer une playlist").size(20.0).show(ui, pos2(rect.right() - 28.0, y), id.with("créer")).clicked()
        {
            cx.open(Dialog::NewPlaylist(String::new()));
        }
    }

    fn filters(&mut self, ui: &mut Ui) {
        ScrollArea::horizontal().id_salt("filtres").auto_shrink([false, true]).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 7.0;
                ui.set_min_height(36.0);
                ui.add_space(9.0);
                if self.filter.is_some() && widgets::round_button(ui, icons::X, "Tout afficher", false, SOFT).clicked() {
                    self.filter = None;
                }
                for (kind, label) in FILTERS {
                    let on = self.filter == Some(kind);
                    if (self.filter.is_none() || on) && widgets::chip(ui, label, on).clicked() {
                        self.filter = (!on).then_some(kind);
                    }
                }
            });
        });
        ui.add_space(6.0);
    }

    fn tools(&mut self, ui: &mut Ui) {
        let (id, rect) = ui.allocate_space(vec2(ui.available_width(), 44.0));
        let y = rect.center().y;
        let right = rect.right() - 14.0;
        let sort = IconButton::new(icons::SORT, "Trier la bibliothèque").size(16.0).show(ui, pos2(right - 12.0, y), id.with("tri"));
        menu(Popup::menu(&sort), |ui| {
            for (sort, label) in SORTS {
                let icon = if self.sort == sort { icons::CHECK } else { ' ' };
                if menu_item(ui, icon, label, false) {
                    self.sort = sort;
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
        let label = SORTS.iter().find(|(sort, _)| *sort == self.sort).map_or("", |(_, label)| label);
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

fn background(ui: &Ui, rect: Rect, id: Id, on: bool, hovered: bool) -> Rect {
    let frame = rect.shrink2(vec2(6.0, 1.0));
    let hover = ui.ctx().animate_bool_with_time(id.with("survol"), hovered, QUICK);
    let fill = if on { 1.0 } else { hover * 0.6 };
    if fill > 0.0 {
        ui.painter().rect_filled(frame, 10, RAISED.gamma_multiply(fill));
    }
    frame
}

fn art_rect(rect: Rect, narrow: bool) -> Rect {
    let x = if narrow { rect.center().x } else { rect.left() + 14.0 + ART / 2.0 };
    Rect::from_center_size(pos2(x, rect.center().y), vec2(ART, ART))
}

fn pinned(ui: &mut Ui, cx: &mut Cx, narrow: bool, icon: char, name: &str, target: &Route, route: &Route) {
    let (id, rect) = ui.allocate_space(vec2(ui.available_width(), ROW));
    let open = ui.interact(rect, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    open.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
    let frame = background(ui, rect, id, route == target, open.hovered());
    widgets::focus_ring(ui, &open, frame, 10);
    let art = art_rect(rect, narrow);
    ui.painter().rect_filled(art, 8, MUSIC);
    paint_icon(ui, art.center(), icon, 21.0, ON_MUSIC);
    if !narrow {
        let left = art.right() + 12.0;
        paint_line(ui, pos2(left, rect.center().y), name, strong(14.5), TEXT, rect.right() - left - 14.0);
    }
    let open = if narrow { open.on_hover_text(name) } else { open };
    if open.clicked() {
        cx.go(target.clone());
    }
}

fn entry(ui: &mut Ui, cx: &mut Cx, rect: Rect, id: Id, card: &Card, narrow: bool, route: &Route) {
    let target = card_route(card);
    let open = ui.interact(rect, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    open.widget_info(|| WidgetInfo::labeled(Role::Button, true, &card.name));
    let frame = background(ui, rect, id, *route == target, open.hovered());
    widgets::focus_ring(ui, &open, frame, 10);
    let art = art_rect(rect, narrow);
    picture(ui, cx, art, card, Size::Small, 8.0);
    let playing = cx.state.player.context.as_ref() == Some(&card.uri);
    if !narrow {
        let left = art.right() + 12.0;
        let width = rect.right() - left - if playing { 40.0 } else { 14.0 };
        paint_line(ui, pos2(left, rect.center().y - 9.5), &card.name, strong(14.5), if playing { MUSIC } else { TEXT }, width);
        let kind = kind_name(card.kind);
        let detail = if card.detail.is_empty() || card.detail == kind { kind.to_owned() } else { format!("{kind} · {}", card.detail) };
        paint_line(ui, pos2(left, rect.center().y + 10.5), &detail, body(13.0), SOFT, width);
        if playing && !cx.state.player.paused {
            widgets::bars(ui, pos2(rect.right() - 26.0, rect.center().y), MUSIC);
        }
    } else if playing {
        ui.painter().rect_stroke(art, 8, Stroke::new(2.0, MUSIC), StrokeKind::Outside);
    }
    if card.kind == Kind::Playlist {
        drop_tracks(ui, cx, frame, card);
    }
    menu(Popup::context_menu(&open), |ui| card_menu(ui, cx, card));
    let open = if narrow { open.on_hover_text(&card.name) } else { open };
    if open.double_clicked() {
        play_card(cx, card);
    } else if open.clicked() {
        cx.go(target);
    }
}

/// Lâcher des titres sur une playlist les y ajoute.
fn drop_tracks(ui: &Ui, cx: &Cx, frame: Rect, card: &Card) {
    let Some(dragged) = DragAndDrop::payload::<Dragged>(ui.ctx()) else { return };
    let over =
        ui.input(|input| input.pointer.interact_pos()).is_some_and(|pointer| frame.contains(pointer) && ui.clip_rect().contains(pointer));
    if !over {
        return;
    }
    ui.painter().rect(frame, 10, Color32::TRANSPARENT, Stroke::new(2.0, PEOPLE), StrokeKind::Inside);
    if ui.input(|input| input.pointer.any_released()) {
        DragAndDrop::clear_payload(ui.ctx());
        cx.send(Command::AddToPlaylist {
            playlist: card.id.clone(),
            playlist_name: card.name.clone(),
            tracks: Arc::clone(&dragged.tracks),
        });
    }
}
