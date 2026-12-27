//! Éléments communs. Tous se dessinent à la main dans un rectangle donné : la mise en page
//! reste simple à suivre, et une liste ne calcule que ses lignes visibles.

use std::sync::Arc;

use eframe::egui::text::{LayoutJob, TextWrapping};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, FontId, Galley, Id, Key, Pos2, Rect, Response, Role, Sense, Shape, Stroke, StrokeKind,
    TextEdit, Ui, WidgetInfo, pos2, vec2,
};
use unisson_core::{Failure, Remote};
use unisson_protocol::Profile;

use crate::cx::Cx;
use crate::icons;
use crate::pages::Route;
use crate::pictures::Size;
use crate::theme::{self, DANGER, GROUND, LINE, ON_MUSIC, PEOPLE, RAISED, SOFT, TEXT, body, mix, music, quick, strong, title};

// --- Texte -----------------------------------------------------------------

/// Une ligne, coupée par « … » si elle dépasse.
pub fn line(ui: &Ui, text: &str, font: FontId, color: Color32, width: f32) -> Arc<Galley> {
    rows(ui, text, font, color, width, 1)
}

pub fn rows(ui: &Ui, text: &str, font: FontId, color: Color32, width: f32, max_rows: usize) -> Arc<Galley> {
    let mut job = LayoutJob::simple(text.to_owned(), font, color, width.max(1.0));
    job.wrap = TextWrapping { max_width: width.max(1.0), max_rows, break_anywhere: max_rows == 1, overflow_character: Some('…') };
    job.break_on_newline = max_rows > 1;
    ui.painter().layout_job(job)
}

/// Peint une ligne centrée en hauteur sur `left`, et rend sa largeur.
pub fn paint_line(ui: &Ui, left: Pos2, text: &str, font: FontId, color: Color32, width: f32) -> f32 {
    let galley = line(ui, text, font, color, width);
    let size = galley.size();
    ui.painter().galley(pos2(left.x, left.y - size.y / 2.0), galley, color);
    size.x
}

pub fn paint_icon(ui: &Ui, center: Pos2, icon: char, size: f32, color: Color32) {
    ui.painter().text(center, Align2::CENTER_CENTER, icon, theme::icon(size), color);
}

/// Des mots cliquables à la suite, séparés par des virgules.
pub fn links(ui: &mut Ui, cx: &mut Cx, left: Pos2, width: f32, size: f32, id: Id, parts: &[(&str, Option<Route>)]) -> f32 {
    let mut x = left.x;
    let end = left.x + width;
    for (index, (text, route)) in parts.iter().enumerate() {
        if index > 0 {
            x += paint_line(ui, pos2(x, left.y), ", ", body(size), SOFT, end - x);
        }
        if end - x < 14.0 {
            break;
        }
        let galley = line(ui, text, body(size), Color32::PLACEHOLDER, end - x);
        let rect = Rect::from_min_size(pos2(x, left.y - galley.size().y / 2.0), galley.size());
        let mut color = SOFT;
        if let Some(route) = route {
            let response = ui.interact(rect, id.with(index), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            response.widget_info(|| WidgetInfo::labeled(Role::Link, true, text));
            if response.hovered() || response.has_focus() {
                color = TEXT;
                ui.painter().hline(rect.x_range(), rect.bottom() - 1.0, Stroke::new(1.0, TEXT));
            }
            if response.clicked() {
                cx.go(route.clone());
            }
        }
        ui.painter().galley(rect.min, galley, color);
        x = rect.right();
    }
    x - left.x
}

/// Texte courant, avec de l'air entre les lignes.
pub fn prose(text: &str) -> egui::RichText {
    egui::RichText::new(text).font(body(14.5)).line_height(Some(21.0))
}

/// Rangée de boutons et de textes centrés en hauteur.
pub fn bar<R>(ui: &mut Ui, content: impl FnOnce(&mut Ui) -> R) -> R {
    let size = vec2(ui.available_width(), 38.0);
    ui.allocate_ui_with_layout(size, egui::Layout::left_to_right(egui::Align::Center), content).inner
}

pub fn heading(ui: &mut Ui, text: &str) {
    ui.add_space(26.0);
    let response = ui.label(egui::RichText::new(text).font(title(22.0)));
    response.widget_info(|| WidgetInfo::labeled(Role::Heading, true, text));
    ui.add_space(4.0);
}

pub fn page_title(ui: &mut Ui, text: &str) {
    let response = ui.label(egui::RichText::new(text).font(title(36.0)));
    response.widget_info(|| WidgetInfo::labeled(Role::Heading, true, text));
    ui.add_space(6.0);
}

pub fn hint(ui: &mut Ui, text: &str) {
    ui.label(egui::RichText::new(text).font(body(13.0)).color(SOFT));
}

pub fn soft(ui: &mut Ui, text: &str) {
    ui.label(egui::RichText::new(text).color(SOFT));
}

// --- Boutons ---------------------------------------------------------------

pub fn focus_ring(ui: &Ui, response: &Response, rect: Rect, radius: impl Into<CornerRadius>) {
    if response.has_focus() {
        ui.painter().rect_stroke(rect, radius, Stroke::new(2.0, PEOPLE), StrokeKind::Outside);
    }
}

#[derive(Clone, Copy)]
pub struct IconButton<'a> {
    icon: char,
    label: &'a str,
    size: f32,
    color: Color32,
    enabled: bool,
}

impl<'a> IconButton<'a> {
    pub const fn new(icon: char, label: &'a str) -> Self {
        Self { icon, label, size: 18.0, color: SOFT, enabled: true }
    }

    pub const fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }

    /// Allumé : la couleur dit que la fonction est active.
    pub fn lit(mut self, on: bool, color: Color32) -> Self {
        if on {
            self.color = color;
        }
        self
    }

    pub const fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn show(self, ui: &Ui, center: Pos2, id: Id) -> Response {
        let rect = Rect::from_center_size(center, vec2(34.0, 34.0));
        let sense = if self.enabled { Sense::click() } else { Sense::hover() };
        let response = ui.interact(rect, id, sense);
        response.widget_info(|| WidgetInfo::labeled(Role::Button, self.enabled, self.label));
        let hover = ui.ctx().animate_bool_with_time(id.with("survol"), response.hovered() && self.enabled, quick());
        if hover > 0.0 {
            ui.painter().circle_filled(center, 17.0, TEXT.gamma_multiply(0.08 * hover));
        }
        let color = if !self.enabled {
            SOFT.gamma_multiply(0.4)
        } else if self.color == SOFT {
            mix(SOFT, TEXT, hover)
        } else {
            self.color
        };
        let press = if response.is_pointer_button_down_on() { 0.92 } else { 1.0 };
        paint_icon(ui, center, self.icon, self.size * press, color);
        focus_ring(ui, &response, rect, 17);
        if self.enabled { response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(self.label) } else { response }
    }
}

/// Le même pictogramme cliquable, posé dans une rangée.
pub fn round_button(ui: &mut Ui, icon: char, label: &str, on: bool, color: Color32) -> Response {
    let (id, rect) = ui.allocate_space(vec2(36.0, 36.0));
    IconButton::new(icon, label).size(19.0).lit(on, color).show(ui, rect.center(), id)
}

/// Bouton large et rond, avec son pictogramme coloré.
pub fn pill(ui: &mut Ui, icon: char, text: &str) -> Response {
    let galley = ui.painter().layout_no_wrap(text.to_owned(), strong(13.5), TEXT);
    let (rect, response) = ui.allocate_exact_size(vec2(galley.size().x + 56.0, 40.0), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, text));
    let hover = ui.ctx().animate_bool_with_time(response.id.with("survol"), response.hovered(), quick());
    ui.painter().rect_filled(rect, 20, Color32::from_white_alpha(round(14.0 + 14.0 * hover)));
    paint_icon(ui, pos2(rect.left() + 22.0, rect.center().y), icon, 16.0, music());
    ui.painter().galley(pos2(rect.left() + 38.0, rect.center().y - galley.size().y / 2.0 - 1.0), galley, TEXT);
    focus_ring(ui, &response, rect, 20);
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// Grand bouton rond de lecture.
pub fn play_circle(ui: &Ui, center: Pos2, radius: f32, id: Id, label: &str, playing: bool) -> Response {
    let rect = Rect::from_center_size(center, vec2(2.0 * radius, 2.0 * radius));
    let response = ui.interact(rect, id, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
    let hover = ui.ctx().animate_bool_with_time(id.with("survol"), response.hovered(), quick());
    let press = if response.is_pointer_button_down_on() { 0.95 } else { 1.0 + 0.04 * hover };
    let shadow = egui::Shadow { offset: [0, 6], blur: 18, spread: 0, color: Color32::from_black_alpha(90) };
    ui.painter().add(shadow.as_shape(rect.shrink(2.0), CornerRadius::same(round(radius))));
    ui.painter().circle_filled(center, radius * press, mix(music(), Color32::WHITE, 0.22 * hover));
    paint_icon(ui, center, if playing { icons::PAUSE_FILLED } else { icons::PLAY_FILLED }, radius * 0.86 * press, ON_MUSIC);
    focus_ring(ui, &response, rect, CornerRadius::same(round(radius)));
    response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(label)
}

/// Étiquette de filtre, pleine quand elle est choisie.
pub fn chip(ui: &mut Ui, text: &str, on: bool) -> Response {
    let galley = ui.painter().layout_no_wrap(text.to_owned(), strong(13.5), TEXT);
    let (rect, response) = ui.allocate_exact_size(vec2(galley.size().x + 26.0, 32.0), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::Button, true, on, text));
    let hover = ui.ctx().animate_bool_with_time(response.id.with("survol"), response.hovered(), quick());
    let lit = ui.ctx().animate_bool_with_time(response.id.with("choisi"), on, quick());
    ui.painter().rect_filled(rect, 16, mix(mix(RAISED, LINE, hover), TEXT, lit));
    ui.painter().galley_with_override_text_color(rect.center() - galley.size() / 2.0 - vec2(0.0, 1.0), galley, mix(TEXT, GROUND, lit));
    focus_ring(ui, &response, rect, 16);
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// Rangée qui défile de côté quand elle déborde, à la molette aussi. Elle s'efface dans `ground` là où il en reste.
pub fn sideways(ui: &mut Ui, salt: &str, ground: Color32, content: impl FnOnce(&mut Ui)) {
    const FADE: f32 = 34.0;
    let shown = ui
        .scope(|ui| {
            ui.style_mut().always_scroll_the_only_direction = true;
            let bar = egui::scroll_area::ScrollBarVisibility::AlwaysHidden;
            egui::ScrollArea::horizontal().id_salt(salt).auto_shrink([false, true]).scroll_bar_visibility(bar).show(ui, content)
        })
        .inner;
    let (view, clear) = (shown.inner_rect, Color32::from_rgba_unmultiplied(ground.r(), ground.g(), ground.b(), 0));
    let left = shown.state.clamped_offset().x;
    let right = shown.content_size.x - view.width() - left;
    for (hidden, rect, colors) in
        [(left, view.with_max_x(view.left() + FADE), [ground, clear]), (right, view.with_min_x(view.right() - FADE), [clear, ground])]
    {
        if hidden > 1.0 {
            ui.painter().add(egui::Shape::gradient_rect(rect, egui::Direction::LeftToRight, colors));
        }
    }
}

/// Titre de section avec un lien vers la suite.
pub fn heading_more(ui: &mut Ui, text: &str, more: &str) -> bool {
    let top = ui.cursor().top();
    heading(ui, text);
    let galley = ui.painter().layout_no_wrap(more.to_owned(), strong(13.5), SOFT);
    let center = f32::midpoint(top + 26.0, ui.cursor().top() - 8.0);
    let rect = Rect::from_min_size(pos2(ui.max_rect().right() - galley.size().x, center - 12.0), vec2(galley.size().x, 24.0));
    let response = ui.interact(rect, ui.scope_id().with((text, more)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    response.widget_info(|| WidgetInfo::labeled(Role::Link, true, format!("{more} : {text}")));
    let color = if response.hovered() || response.has_focus() { TEXT } else { SOFT };
    ui.painter().galley_with_override_text_color(pos2(rect.left(), center - galley.size().y / 2.0), galley, color);
    response.clicked()
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Main,
    Quiet,
    Danger,
}

pub fn button(ui: &mut Ui, text: &str, tone: Tone) -> Response {
    button_enabled(ui, text, tone, true)
}

pub fn button_enabled(ui: &mut Ui, text: &str, tone: Tone, enabled: bool) -> Response {
    let (fill, hovered, ink) = match tone {
        Tone::Main => (music(), mix(music(), Color32::WHITE, 0.25), ON_MUSIC),
        Tone::Quiet => (RAISED, LINE, TEXT),
        Tone::Danger => (Color32::TRANSPARENT, DANGER.gamma_multiply(0.14), DANGER),
    };
    let galley = ui.painter().layout_no_wrap(text.to_owned(), strong(14.0), ink);
    let size = vec2(galley.size().x + 32.0, 36.0);
    let (rect, response) = ui.allocate_exact_size(size, if enabled { Sense::click() } else { Sense::hover() });
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, text));
    let hover = ui.ctx().animate_bool_with_time(response.id.with("survol"), response.hovered() && enabled, quick());
    let mut painter = ui.painter().clone();
    if !enabled {
        painter.multiply_opacity(0.45);
    }
    painter.rect_filled(rect, 18, mix(fill, hovered, hover));
    if tone == Tone::Danger {
        painter.rect_stroke(rect, 18, Stroke::new(1.0, DANGER.gamma_multiply(0.5)), StrokeKind::Inside);
    }
    // La police pose ses minuscules un peu bas : un pixel les recentre à l'œil.
    painter.galley(rect.center() - galley.size() / 2.0 - vec2(0.0, 1.0), galley, ink);
    focus_ring(ui, &response, rect, 18);
    if enabled { response.on_hover_cursor(CursorIcon::PointingHand) } else { response }
}

/// Un code ou une adresse à copier d'un clic.
pub fn code(ui: &mut Ui, text: &str, label: &str) -> Response {
    let galley = ui.painter().layout_no_wrap(text.to_owned(), strong(14.0), TEXT);
    let (rect, response) = ui.allocate_exact_size(vec2(galley.size().x + 46.0, 32.0), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("{label} : {text}")));
    let hover = ui.ctx().animate_bool_with_time(response.id.with("survol"), response.hovered(), quick());
    ui.painter().rect_filled(rect, 9, mix(RAISED, LINE, hover));
    ui.painter().galley(pos2(rect.left() + 12.0, rect.center().y - galley.size().y / 2.0), galley, TEXT);
    paint_icon(ui, pos2(rect.right() - 18.0, rect.center().y), icons::COPY, 15.0, mix(SOFT, TEXT, hover));
    focus_ring(ui, &response, rect, 9);
    response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(label)
}

pub fn checkbox(ui: &mut Ui, on: bool, text: &str) -> bool {
    let galley = ui.painter().layout_no_wrap(text.to_owned(), body(14.5), TEXT);
    let (rect, response) = ui.allocate_exact_size(vec2(galley.size().x + 50.0, 30.0), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, on, text));
    let travel = ui.ctx().animate_bool_with_time(response.id.with("bascule"), on, 0.14);
    let track = Rect::from_min_size(pos2(rect.left(), rect.center().y - 11.0), vec2(38.0, 22.0));
    ui.painter().rect_filled(track, 11, mix(LINE, PEOPLE, travel));
    ui.painter().circle_filled(pos2(track.left() + 11.0 + 16.0 * travel, track.center().y), 8.0, mix(TEXT, GROUND, travel));
    ui.painter().galley(pos2(track.right() + 12.0, rect.center().y - galley.size().y / 2.0), galley, TEXT);
    focus_ring(ui, &response, rect.expand(3.0), 10);
    response.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

/// Interrupteur seul, dont le nom est écrit à côté.
pub fn switch(ui: &mut Ui, on: bool, label: &str) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(44.0, 26.0), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, on, label));
    let travel = ui.ctx().animate_bool_with_time(response.id.with("bascule"), on, if theme::calm() { 0.0 } else { 0.14 });
    let hover = if response.hovered() { 0.15 } else { 0.0 };
    ui.painter().rect_filled(rect, 13, mix(mix(LINE, music(), travel), TEXT, hover));
    ui.painter().circle_filled(pos2(rect.left() + 13.0 + 18.0 * travel, rect.center().y), 9.5, mix(TEXT, ON_MUSIC, travel));
    focus_ring(ui, &response, rect.expand(3.0), 16);
    response.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

/// Bouton rond qui porte un mot très court à la place d'un pictogramme.
pub fn text_icon(ui: &Ui, center: Pos2, id: Id, text: &str, label: &str, lit: bool, enabled: bool) -> Response {
    let rect = Rect::from_center_size(center, vec2(38.0, 32.0));
    let response = ui.interact(rect, id, if enabled { Sense::click() } else { Sense::hover() });
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, format!("{label} : {text}")));
    let hover = ui.ctx().animate_bool_with_time(id.with("survol"), response.hovered() && enabled, quick());
    let ink = if lit { music() } else { mix(SOFT, TEXT, hover) };
    ui.painter().text(center, Align2::CENTER_CENTER, text, strong(14.0), ink.gamma_multiply(if enabled { 1.0 } else { 0.4 }));
    focus_ring(ui, &response, rect, 10);
    if enabled { response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(label) } else { response }
}

/// Bouton qui montre le choix en cours et ouvre la liste des autres.
pub fn choice<T: Copy + PartialEq>(ui: &mut Ui, label: &str, now: T, all: &[(T, &str)]) -> Option<T> {
    let text = all.iter().find(|(value, _)| *value == now).map_or("Personnalisé", |(_, text)| text);
    let galley = ui.painter().layout_no_wrap(text.to_owned(), strong(13.5), TEXT);
    let (rect, response) = ui.allocate_exact_size(vec2(galley.size().x + 48.0, 34.0), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("{label} : {text}")));
    ui.painter().rect_filled(rect, 8, if response.hovered() { LINE } else { RAISED });
    ui.painter().galley(pos2(rect.left() + 14.0, rect.center().y - galley.size().y / 2.0), galley, TEXT);
    paint_icon(ui, pos2(rect.right() - 17.0, rect.center().y), icons::CHEVRON_DOWN, 15.0, SOFT);
    focus_ring(ui, &response, rect, 8);
    let response = response.on_hover_cursor(CursorIcon::PointingHand);
    let mut chosen = None;
    menu(egui::Popup::menu(&response), |ui| {
        for (value, text) in all {
            if menu_item(ui, if *value == now { icons::CHECK } else { ' ' }, text, false) {
                chosen = Some(*value);
            }
        }
    });
    chosen
}

/// Ligne d'un menu. Le menu se ferme de lui-même après un clic.
pub fn menu_item(ui: &mut Ui, icon: char, text: &str, danger: bool) -> bool {
    let ink = if danger { DANGER } else { TEXT };
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, text));
    if response.hovered() || response.has_focus() {
        ui.painter().rect_filled(rect, 8, if danger { DANGER.gamma_multiply(0.14) } else { LINE });
    }
    paint_icon(ui, pos2(rect.left() + 20.0, rect.center().y), icon, 16.0, if danger { DANGER } else { SOFT });
    paint_line(ui, pos2(rect.left() + 40.0, rect.center().y), text, body(14.0), ink, rect.width() - 50.0);
    response.clicked()
}

/// Ligne qui ouvre un second menu à côté.
pub fn submenu(ui: &mut Ui, icon: char, text: &str, content: impl FnOnce(&mut Ui)) {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, text));
    let open = egui::containers::menu::SubMenu::default().show(ui, &response, |ui| {
        ui.set_width(228.0);
        ui.spacing_mut().item_spacing.y = 2.0;
        egui::ScrollArea::vertical().max_height(320.0).show(ui, content);
    });
    if response.hovered() || response.has_focus() || open.is_some() {
        ui.painter().rect_filled(rect, 8, LINE.gamma_multiply(0.7));
    }
    paint_icon(ui, pos2(rect.left() + 20.0, rect.center().y), icon, 16.0, SOFT);
    paint_line(ui, pos2(rect.left() + 40.0, rect.center().y), text, body(14.0), TEXT, rect.width() - 66.0);
    paint_icon(ui, pos2(rect.right() - 16.0, rect.center().y), icons::CHEVRON_RIGHT, 14.0, SOFT);
}

pub fn menu_separator(ui: &mut Ui) {
    let (_, rect) = ui.allocate_space(vec2(ui.available_width(), 1.0));
    ui.painter().hline(rect.x_range(), rect.center().y, Stroke::new(1.0, LINE));
}

/// Taille et comportement communs à tous les menus.
pub fn menu(popup: egui::Popup, content: impl FnOnce(&mut Ui)) {
    popup.width(252.0).show(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        content(ui);
    });
}

// --- Curseur ---------------------------------------------------------------

pub struct Slider<'a> {
    pub label: &'a str,
    pub spoken: String,
    /// De 0 à 1.
    pub value: f32,
    pub step: f32,
    pub enabled: bool,
}

#[derive(Default)]
pub struct Slid {
    pub value: Option<f32>,
    /// Le geste est fini : la valeur peut être appliquée.
    pub done: bool,
}

impl Slider<'_> {
    pub fn show(self, ui: &Ui, rect: Rect, id: Id) -> Slid {
        let response = ui.interact(rect, id, if self.enabled { Sense::click_and_drag() } else { Sense::hover() });
        let mut slid = Slid::default();
        let place = |pointer: Pos2| ((pointer.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
        if let Some(pointer) =
            response.interact_pointer_pos().filter(|_| response.dragged() || response.clicked() || response.is_pointer_button_down_on())
        {
            slid.value = Some(place(pointer));
        }
        slid.done = response.clicked() || response.drag_stopped();
        if slid.done && slid.value.is_none() {
            slid.value = response.interact_pointer_pos().or_else(|| response.hover_pos()).map(place).or(Some(self.value));
        }
        if response.has_focus() {
            let moved =
                ui.input(|input| f32::from(i8::from(input.key_pressed(Key::ArrowRight)) - i8::from(input.key_pressed(Key::ArrowLeft))));
            ui.memory_mut(|memory| {
                memory.set_focus_lock_filter(id, egui::EventFilter { horizontal_arrows: true, ..Default::default() });
            });
            if moved != 0.0 {
                slid = Slid { value: Some((self.value + moved * self.step).clamp(0.0, 1.0)), done: true };
            }
        }
        let shown = slid.value.unwrap_or(self.value);
        response.widget_info(|| {
            let mut info = WidgetInfo::slider(self.enabled, f64::from(shown), self.label);
            info.current_text_value = Some(self.spoken.clone());
            info
        });
        let held = response.hovered() || response.dragged() || response.has_focus();
        let hover = ui.ctx().animate_bool_with_time(id.with("survol"), held && self.enabled, quick());
        let track = Rect::from_center_size(rect.center(), vec2(rect.width(), 4.0 + 2.0 * hover));
        let x = track.left() + track.width() * shown;
        ui.painter().rect_filled(track, 3, TEXT.gamma_multiply(0.16));
        if shown > 0.0 {
            ui.painter().rect_filled(track.with_max_x(x), 3, mix(TEXT, music(), hover));
        }
        if hover > 0.0 {
            ui.painter().circle_filled(pos2(x, track.center().y), 7.0 * hover, TEXT);
        }
        if self.enabled {
            response.on_hover_cursor(CursorIcon::PointingHand);
        }
        slid
    }
}

// --- Images ----------------------------------------------------------------

pub fn paint_cover(ui: &Ui, cx: &mut Cx, rect: Rect, url: Option<&str>, size: Size, radius: f32) -> bool {
    let shown = url.and_then(|url| cx.pictures.get(ui.ctx(), cx.core, url, size));
    let radius = CornerRadius::same(round(radius));
    let opaque = shown.as_ref().is_some_and(|shown| shown.alpha >= 1.0);
    if !opaque {
        ui.painter().rect_filled(rect, radius, RAISED);
    }
    if let Some(shown) = &shown {
        let shape = egui::epaint::RectShape::filled(rect, radius, Color32::from_white_alpha(round(shown.alpha * 255.0)));
        ui.painter().add(shape.with_texture(shown.texture, shown.uv));
    }
    shown.is_some()
}

/// Photo large, recadrée par le haut pour garder les visages.
pub fn banner(ui: &Ui, cx: &mut Cx, rect: Rect, url: Option<&str>, radius: impl Into<CornerRadius>) {
    let radius = radius.into();
    let shown = url.and_then(|url| cx.pictures.wide(ui.ctx(), cx.core, url, rect.width() / rect.height()));
    ui.painter().rect_filled(rect, radius, RAISED);
    let Some(shown) = shown else { return };
    let shape = egui::epaint::RectShape::filled(rect, radius, Color32::from_white_alpha(round(shown.alpha * 255.0)));
    ui.painter().add(shape.with_texture(shown.texture, shown.uv));
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub fn round(value: f32) -> u8 {
    value.round() as u8
}

pub fn cover(ui: &Ui, cx: &mut Cx, rect: Rect, url: Option<&str>, size: Size, radius: f32) {
    if !paint_cover(ui, cx, rect, url, size, radius) {
        paint_icon(ui, rect.center(), icons::MUSIC, (rect.width() * 0.36).min(56.0), SOFT.gamma_multiply(0.5));
    }
}

/// Portrait rond, avec l'initiale à défaut de photo.
pub fn portrait(ui: &Ui, cx: &mut Cx, rect: Rect, url: Option<&str>, name: &str, size: Size) {
    let radius = rect.width() / 2.0;
    if !paint_cover(ui, cx, rect, url, size, radius) {
        ui.painter().circle_filled(rect.center(), radius, LINE);
        let initial: String = name.chars().next().map(|letter| letter.to_uppercase().collect()).unwrap_or_default();
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, initial, title(rect.width() * 0.42), SOFT);
    }
}

pub fn avatar(ui: &Ui, cx: &mut Cx, center: Pos2, side: f32, person: &Profile, online: bool, behind: Color32) {
    let rect = Rect::from_center_size(center, vec2(side, side));
    portrait(ui, cx, rect, person.image.as_deref(), &person.name, Size::Small);
    if online {
        let dot = rect.right_bottom() - vec2(side * 0.13, side * 0.13);
        ui.painter().circle(dot, 5.5, PEOPLE, Stroke::new(2.5, behind));
    }
}

/// Trois barres qui dansent tant que le titre joue.
pub fn bars(ui: &Ui, center: Pos2, color: Color32) {
    let (time, focused) = ui.input(|input| (input.time, input.focused));
    if focused {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
    }
    for (index, speed) in [7.3, 5.1, 8.9].into_iter().enumerate() {
        #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
        let (height, x) = ((4.5 + 4.5 * (time * speed + index as f64).sin().abs()) as f32, center.x - 5.0 + 5.0 * index as f32);
        ui.painter().rect_filled(Rect::from_min_max(pos2(x - 1.5, center.y + 5.0 - height), pos2(x + 1.5, center.y + 5.0)), 1, color);
    }
}

// --- États d'une page ------------------------------------------------------

pub fn empty(ui: &mut Ui, heading: &str, text: &str) {
    ui.add_space(26.0);
    ui.vertical_centered(|ui| {
        ui.set_max_width(ui.available_width().min(420.0));
        ui.label(egui::RichText::new(heading).font(title(18.0)));
        ui.add_space(3.0);
        ui.add(egui::Label::new(prose(text).color(SOFT)).wrap());
    });
    ui.add_space(8.0);
}

pub fn skeleton(ui: &mut Ui, count: usize) {
    let (id, rect) = ui.allocate_space(vec2(ui.available_width(), 56.0 * f32::from(u16::try_from(count).unwrap_or(8))));
    ui.interact(rect, id, Sense::hover()).widget_info(|| WidgetInfo::labeled(Role::Status, true, "Chargement"));
    #[allow(clippy::cast_possible_truncation)]
    let pulse = (0.75 + 0.25 * (ui.input(|input| input.time) * 3.0).sin()) as f32;
    let (ink, faint) = (RAISED.gamma_multiply(pulse), RAISED.gamma_multiply(pulse * 0.6));
    let mut top = rect.top();
    while top + 56.0 <= rect.bottom() + 1.0 {
        let painter = ui.painter();
        painter.rect_filled(Rect::from_min_size(pos2(rect.left() + 8.0, top + 8.0), vec2(40.0, 40.0)), 6, ink);
        painter.rect_filled(Rect::from_min_size(pos2(rect.left() + 62.0, top + 14.0), vec2(rect.width() * 0.3, 11.0)), 5, ink);
        painter.rect_filled(Rect::from_min_size(pos2(rect.left() + 62.0, top + 33.0), vec2(rect.width() * 0.18, 9.0)), 4, faint);
        top += 56.0;
    }
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
}

/// Montre une donnée distante : chargement, échec avec nouvel essai, ou contenu.
/// Vrai si l'utilisateur demande à réessayer.
pub fn loaded<T>(ui: &mut Ui, remote: &Remote<T>, content: impl FnOnce(&mut Ui, &T)) -> bool {
    match remote.get() {
        None => {
            skeleton(ui, 8);
            false
        }
        Some(Err(failure)) => failed(ui, &failure),
        Some(Ok(value)) => {
            content(ui, &value);
            false
        }
    }
}

pub fn failed(ui: &mut Ui, failure: &Failure) -> bool {
    empty(ui, "Le chargement a échoué", &failure.to_string());
    ui.vertical_centered(|ui| button(ui, "Réessayer", Tone::Quiet).clicked()).inner
}

// --- Listes ----------------------------------------------------------------

/// Réserve la place de `count` lignes et n'appelle `draw` que pour celles à l'écran.
pub fn visible_rows(ui: &mut Ui, count: usize, height: f32, mut draw: impl FnMut(&mut Ui, usize, Rect)) {
    #[allow(clippy::cast_precision_loss)]
    let (_, area) = ui.allocate_space(vec2(ui.available_width(), height * count as f32));
    let clip = ui.clip_rect();
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let row = |y: f32| ((y - area.top()) / height).max(0.0) as usize;
    let (first, last) = (row(clip.top()), (row(clip.bottom()) + 1).min(count));
    for index in first..last {
        #[allow(clippy::cast_precision_loss)]
        let top = area.top() + height * index as f32;
        draw(ui, index, Rect::from_min_size(pos2(area.left(), top), vec2(area.width(), height)));
    }
}

// --- Champs ----------------------------------------------------------------

pub fn field_frame(ui: &Ui, rect: Rect, focused: bool, radius: u8) {
    let stroke = if focused { Stroke::new(2.0, PEOPLE) } else { Stroke::new(1.0, LINE) };
    ui.painter().rect(rect, radius, theme::WELL, stroke, StrokeKind::Inside);
}

/// Champ d'une ligne. Rend vrai quand Entrée le valide.
pub fn text_field(ui: &mut Ui, text: &mut String, label: &str, placeholder: &str, width: f32) -> (Response, bool) {
    let background = ui.painter().add(Shape::Noop);
    let (rect, _) = ui.allocate_exact_size(vec2(width, 38.0), Sense::hover());
    let edit = TextEdit::singleline(text)
        .hint_text(egui::RichText::new(placeholder).color(SOFT.gamma_multiply(0.75)))
        .frame(egui::Frame::NONE)
        .font(body(14.5))
        .desired_width(f32::INFINITY)
        .align(egui::Align2::LEFT_CENTER);
    let inside = egui::UiBuilder::new()
        .max_rect(rect.shrink2(vec2(13.0, 4.0)))
        .layout(egui::Layout::centered_and_justified(egui::Direction::LeftToRight));
    let response = ui.new_child(inside).add(edit);
    response.widget_info(|| {
        let mut info = WidgetInfo::labeled(Role::TextInput, true, label);
        info.current_text_value = Some(text.clone());
        info
    });
    let stroke = if response.has_focus() { Stroke::new(2.0, PEOPLE) } else { Stroke::new(1.0, LINE) };
    ui.painter().set(background, egui::epaint::RectShape::new(rect, 10, theme::WELL, stroke, StrokeKind::Inside));
    let entered = response.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
    (response, entered)
}
