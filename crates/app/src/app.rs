//! La fenêtre : trois colonnes, la platine, la page, les gens.

use std::sync::Arc;

use eframe::egui::{
    self, Context, CursorIcon, Id, Key, Modifiers, PointerButton, Rect, Role, Sense, TextEdit, Ui, UiBuilder, UserAttentionType,
    ViewportCommand, WidgetInfo, pos2, vec2,
};
use unisson_core::{Command, Core, State};

use crate::cx::{Ask, Cx};
use crate::deck::Deck;
use crate::dialogs::Dialog;
use crate::icons;
use crate::pages::welcome::Welcome;
use crate::pages::{History, Route};
use crate::people::People;
use crate::pictures::Pictures;
use crate::theme::{self, GROUND, MUSIC, PEOPLE, RAISED, SOFT, TEXT, body, mix, strong};
use crate::widgets::{self, IconButton};

const TOP: f32 = 62.0;
/// Largeur sous laquelle les liens du haut deviennent des pictogrammes.
const COMPACT: f32 = 600.0;
const LINKS: [(Route, char, &str); 5] = [
    (Route::Home, icons::HOUSE, "Accueil"),
    (Route::Library, icons::LIBRARY, "Bibliothèque"),
    (Route::Queue, icons::LIST_MUSIC, "À suivre"),
    (Route::Lyrics, icons::MIC_VOCAL, "Paroles"),
    (Route::Jam, icons::HEADPHONES, "Jam"),
];
const VOLUME_STEP: f32 = 0.05;

pub struct App {
    core: Core,
    pictures: Pictures,
    deck: Deck,
    people: People,
    welcome: Welcome,
    /// Absent tant que personne n'est connecté.
    history: Option<History>,
    dialog: Option<Dialog>,
    seen: Seen,
}

/// Ce qui a déjà été signalé au système.
#[derive(Default)]
struct Seen {
    unread: u32,
    focus_requests: u64,
    reading: Option<String>,
}

impl App {
    pub fn new(ctx: &Context, core: Core) -> Self {
        theme::install(ctx);
        Self {
            core,
            pictures: Pictures::default(),
            deck: Deck::default(),
            people: People::default(),
            welcome: Welcome::default(),
            history: None,
            dialog: None,
            seen: Seen::default(),
        }
    }

    pub fn core(&self) -> &Core {
        &self.core
    }

    /// Titre de la fenêtre, retour au premier plan et clignotement dans la barre des tâches.
    fn tell_system(&mut self, ctx: &Context, state: &State) {
        let unread = state.social.unread();
        if unread != self.seen.unread {
            let title = if unread > 0 { format!("({unread}) Unisson") } else { "Unisson".to_owned() };
            ctx.send_viewport_cmd(ViewportCommand::Title(title));
            if unread > self.seen.unread && !ctx.input(|input| input.focused) {
                ctx.send_viewport_cmd(ViewportCommand::RequestUserAttention(UserAttentionType::Informational));
            }
            self.seen.unread = unread;
        }
        if state.focus_requests != self.seen.focus_requests {
            self.seen.focus_requests = state.focus_requests;
            ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(ViewportCommand::Focus);
        }
    }

    pub fn show(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let state = self.core.state();
        self.tell_system(&ctx, &state);
        self.pictures.begin_frame();
        let mut cx = Cx { core: &self.core, state: Arc::clone(&state), pictures: &mut self.pictures, asks: Vec::new() };
        ui.painter().rect_filled(ui.max_rect(), 0, GROUND);

        if state.session.logged_in {
            let history = self.history.get_or_insert_with(|| History::new(&cx));
            if self.dialog.is_none() {
                shortcuts(&ctx, &mut cx, self.people.is_open());
            }
            shell(ui, &mut cx, history, &mut self.deck, &mut self.people);
        } else {
            self.history = None;
            self.dialog = None;
            self.welcome.ui(ui, &mut cx);
        }
        if self.dialog.as_mut().is_some_and(|dialog| dialog.show(&ctx, &mut cx)) {
            self.dialog = None;
        }
        crate::toasts::show(&ctx, &mut cx);

        for ask in std::mem::take(&mut cx.asks) {
            match (ask, &mut self.history) {
                (Ask::Dialog(dialog), _) => self.dialog = Some(*dialog),
                (Ask::Thread(friend), _) => self.people.open(friend),
                (Ask::Go(route), Some(history)) => history.go(&cx, route),
                (Ask::Back, Some(history)) => history.back(),
                (Ask::Forward, Some(history)) => history.forward(),
                (_, None) => {}
            }
            ctx.request_repaint();
        }

        // Un message n'est lu que si la fenêtre est vraiment regardée.
        let reading = self.people.reading().filter(|_| ctx.input(|input| input.focused)).map(str::to_owned);
        if reading != self.seen.reading {
            self.core.send(Command::Reading(reading.clone()));
            self.seen.reading = reading;
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.show(ui);
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        GROUND.to_normalized_gamma_f32()
    }

    fn persist_egui_memory(&self) -> bool {
        false
    }
}

fn shell(ui: &mut Ui, cx: &mut Cx, history: &mut History, deck: &mut Deck, people: &mut People) {
    let area = ui.max_rect();
    let left = area.left() + (area.width() * 0.23).clamp(256.0, 340.0).round();
    let right = area.right() - (area.width() * 0.22).clamp(256.0, 330.0).round();
    let column = |ui: &mut Ui, rect: Rect, salt: &str| {
        let mut child = ui.new_child(UiBuilder::new().max_rect(rect).id_salt(salt));
        child.set_clip_rect(rect);
        child
    };
    deck.ui(&mut column(ui, area.with_max_x(left), "platine"), cx);
    let middle = Rect::from_min_max(pos2(left, area.top()), pos2(right, area.bottom()));
    let page = middle.with_min_y(middle.top() + TOP);
    history.current().ui(&mut column(ui, page, "page"), cx);
    top_bar(&mut column(ui, middle.with_max_y(page.top()), "barre"), cx, history);
    people.ui(&mut column(ui, area.with_min_x(right), "gens"), cx);
}

fn top_bar(ui: &mut Ui, cx: &mut Cx, history: &mut History) {
    let area = ui.max_rect();
    let y = area.center().y + 2.0;
    let id = ui.scope_id();
    if IconButton::new(icons::ARROW_LEFT, "Page précédente")
        .enabled(history.can_go_back())
        .show(ui, pos2(area.left() + 34.0, y), id.with("retour"))
        .clicked()
    {
        cx.asks.push(Ask::Back);
    }
    if IconButton::new(icons::ARROW_RIGHT, "Page suivante")
        .enabled(history.can_go_forward())
        .show(ui, pos2(area.left() + 68.0, y), id.with("suite"))
        .clicked()
    {
        cx.asks.push(Ask::Forward);
    }
    let settings = history.current().route == Route::Settings;
    if IconButton::new(icons::SETTINGS, "Réglages")
        .lit(settings, MUSIC)
        .show(ui, pos2(area.right() - 38.0, y), id.with("reglages"))
        .clicked()
    {
        cx.go(Route::Settings);
    }

    let mut x = area.left() + 92.0;
    let compact = area.width() < COMPACT;
    for (route, icon, label) in LINKS {
        let current = history.current().route == route;
        let live = route == Route::Jam && cx.state.social.jam.is_some();
        let galley = if compact {
            ui.painter().layout_no_wrap(icon.to_string(), theme::icon(18.0), TEXT)
        } else {
            ui.painter().layout_no_wrap(label.to_owned(), strong(14.5), TEXT)
        };
        let pad = if compact { 18.0 } else { 22.0 };
        let rect = Rect::from_min_size(pos2(x, y - 17.0), vec2(galley.size().x + pad + if live { 13.0 } else { 0.0 }, 34.0));
        let response = ui.interact(rect, id.with(label), Sense::click());
        response.widget_info(|| WidgetInfo::selected(Role::Button, true, current, label));
        let lit = ui.ctx().animate_bool_with_time(response.id.with("actif"), current || response.hovered(), theme::QUICK);
        let fill = ui.ctx().animate_bool_with_time(response.id.with("fond"), current, theme::QUICK);
        ui.painter().rect_filled(rect, 17, RAISED.gamma_multiply(fill));
        let at = pos2(rect.left() + pad / 2.0, y - galley.size().y / 2.0);
        if live {
            ui.painter().circle_filled(pos2(rect.right() - pad / 2.0 - 3.0, y + 1.0), 3.5, PEOPLE);
        }
        ui.painter().galley_with_override_text_color(at, galley, mix(SOFT, TEXT, lit));
        widgets::focus_ring(ui, &response, rect, 17);
        let response = response.on_hover_cursor(CursorIcon::PointingHand);
        if response.clicked() {
            cx.go(route);
        }
        if compact {
            response.on_hover_text(label);
        }
        x = rect.right() + 2.0;
    }

    let end = area.right() - 64.0;
    let start = (end - 280.0).max(x + 10.0);
    if end - start > 120.0 {
        search_field(ui, cx, history, Rect::from_min_max(pos2(start, y - 18.0), pos2(end, y + 18.0)));
    } else if IconButton::new(icons::SEARCH, "Rechercher").show(ui, pos2(end - 14.0, y), id.with("chercher")).clicked() {
        cx.go(Route::Search);
    }
}

fn search_id() -> Id {
    Id::unique("recherche")
}

fn search_field(ui: &mut Ui, cx: &mut Cx, history: &mut History, rect: Rect) {
    let id = search_id();
    let focused = ui.memory(|memory| memory.has_focus(id));
    widgets::field_frame(ui, rect, focused, 18);
    widgets::paint_icon(ui, pos2(rect.left() + 20.0, rect.center().y), icons::SEARCH, 15.0, if focused { TEXT } else { SOFT });
    let mut fallback = String::new();
    let searching = history.current().route == Route::Search;
    let text = history.current().search_text().unwrap_or(&mut fallback);
    let edit = TextEdit::singleline(text)
        .id(id)
        .frame(egui::Frame::NONE)
        .font(body(14.0))
        .desired_width(f32::INFINITY)
        .align(egui::Align2::LEFT_CENTER)
        .hint_text(egui::RichText::new("Rechercher").color(SOFT.gamma_multiply(0.8)));
    let response = ui.put(Rect::from_min_max(pos2(rect.left() + 36.0, rect.top() + 4.0), rect.max - vec2(14.0, 4.0)), edit);
    response.widget_info(|| {
        let mut info = WidgetInfo::labeled(Role::TextInput, true, "Rechercher");
        info.current_text_value = Some(text.clone());
        info
    });
    // Ouvrir la page au premier clic évite de perdre la première lettre tapée.
    if response.has_focus() && !searching {
        cx.go(Route::Search);
    }
}

fn shortcuts(ctx: &Context, cx: &mut Cx, in_thread: bool) {
    let pressed = |modifiers: Modifiers, key: Key| ctx.input_mut(|input| input.consume_key(modifiers, key));
    if pressed(Modifiers::COMMAND, Key::K) || pressed(Modifiers::COMMAND, Key::F) {
        cx.go(Route::Search);
        ctx.memory_mut(|memory| memory.request_focus(search_id()));
    }
    let clicked = |button| ctx.input(|input| input.pointer.button_pressed(button));
    if pressed(Modifiers::ALT, Key::ArrowLeft) || clicked(PointerButton::Extra1) {
        cx.asks.push(Ask::Back);
    }
    if pressed(Modifiers::ALT, Key::ArrowRight) || clicked(PointerButton::Extra2) {
        cx.asks.push(Ask::Forward);
    }
    // Le reste gênerait la frappe.
    if ctx.memory(|memory| memory.focused().is_some()) || egui::Popup::is_any_open(ctx) {
        return;
    }
    if pressed(Modifiers::NONE, Key::Space) {
        cx.send(Command::Toggle);
    }
    if pressed(Modifiers::COMMAND, Key::ArrowRight) {
        cx.send(Command::Next);
    }
    if pressed(Modifiers::COMMAND, Key::ArrowLeft) {
        cx.send(Command::Previous);
    }
    for (key, step) in [(Key::ArrowUp, VOLUME_STEP), (Key::ArrowDown, -VOLUME_STEP)] {
        if pressed(Modifiers::COMMAND, key) {
            cx.send(Command::Volume(cx.state.player.volume + step));
        }
    }
    if in_thread && pressed(Modifiers::NONE, Key::Escape) {
        cx.asks.push(Ask::Thread(None));
    }
}
