//! La fenêtre : la bibliothèque à gauche, la page au milieu, les gens à droite, le lecteur en bas.

use std::sync::Arc;
use std::time::Duration;

use eframe::egui::{
    self, Align2, Area, Context, DragAndDrop, Id, Key, Modifiers, Order, PointerButton, Rect, Role, TextEdit, Ui, UiBuilder,
    UserAttentionType, Vec2, ViewportCommand, WidgetInfo, WindowLevel, pos2, vec2,
};
use unisson_core::{Command, Core, State};

use crate::bar::{self, Bar};
use crate::cx::{Ask, Cx, Dragged, Mode};
use crate::dialogs::Dialog;
use crate::format::count;
use crate::icons;
use crate::pages::welcome::Welcome;
use crate::pages::{History, Route};
use crate::people::People;
use crate::pictures::Pictures;
use crate::shelf::Shelf;
use crate::side::{Panels, Side};
use crate::sidebar::{self, Sidebar};
use crate::stage::{self, Stage};
use crate::theme::{self, GROUND, MUSIC, ON_MUSIC, PEOPLE, SOFT, TEXT, body, strong};
use crate::widgets::{self, IconButton};

const TOP: f32 = 62.0;
/// En dessous de cette largeur, la page étoufferait : la bibliothèque se réduit aux pochettes.
const LEAST_PAGE: f32 = 480.0;
const VOLUME_STEP: f32 = 0.05;
const SEEK_STEP: Duration = Duration::from_secs(5);
pub const LEAST_WINDOW: [f32; 2] = [940.0, 600.0];
pub const USUAL_WINDOW: [f32; 2] = [1280.0, 800.0];

pub struct App {
    core: Core,
    pictures: Pictures,
    /// Absente tant que personne n'est connecté, comme `history`.
    shelf: Option<Shelf>,
    history: Option<History>,
    sidebar: Sidebar,
    bar: Bar,
    people: People,
    panels: Panels,
    side: Option<Side>,
    stage: Stage,
    mode: Mode,
    /// Taille à retrouver en quittant le mini-lecteur.
    window: Option<Vec2>,
    started: bool,
    /// L'application s'arrête pour de bon, même si la fermer la réduit d'habitude.
    leaving: bool,
    welcome: Welcome,
    dialog: Option<Dialog>,
    seen: Seen,
}

/// Ce qui a déjà été signalé au système.
#[derive(Default)]
struct Seen {
    unread: u32,
    title: String,
    focus_requests: u64,
    reading: Option<String>,
    /// Playlist neuve déjà ouverte.
    created: Option<String>,
    /// Mise à jour déjà annoncée.
    update: Option<String>,
}

impl App {
    pub fn new(ctx: &Context, core: Core) -> Self {
        theme::install(ctx);
        Self {
            core,
            pictures: Pictures::default(),
            shelf: None,
            history: None,
            sidebar: Sidebar::default(),
            bar: Bar::default(),
            people: People::default(),
            panels: Panels::default(),
            side: Some(Side::People),
            stage: Stage::default(),
            mode: Mode::Window,
            window: None,
            started: false,
            leaving: false,
            welcome: Welcome::default(),
            dialog: None,
            seen: Seen::default(),
        }
    }

    pub fn core(&self) -> &Core {
        &self.core
    }

    /// Titre de la fenêtre, retour au premier plan et clignotement dans la barre des tâches.
    fn tell_system(&mut self, ctx: &Context, state: &State) {
        let unread = state.social.unread() + state.spotify_jam.unread();
        let playing = state.player.track.as_ref().filter(|_| !state.player.paused);
        let name = playing.map_or_else(|| "Unisson".to_owned(), |track| format!("{} · {}", track.name, track.artist_names()));
        let title = if unread > 0 { format!("({unread}) {name}") } else { name };
        if title != self.seen.title {
            self.seen.title.clone_from(&title);
            ctx.send_viewport_cmd(ViewportCommand::Title(title));
        }
        if unread > self.seen.unread && !ctx.input(|input| input.focused) {
            ctx.send_viewport_cmd(ViewportCommand::RequestUserAttention(UserAttentionType::Informational));
        }
        self.seen.unread = unread;
        if state.focus_requests != self.seen.focus_requests {
            self.seen.focus_requests = state.focus_requests;
            ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(ViewportCommand::Focus);
        }
        if state.session.preferences.close_minimizes && !self.leaving && ctx.input(|input| input.viewport().close_requested()) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
        }
    }

    fn set_mode(&mut self, ctx: &Context, mode: Mode) {
        if self.mode == mode {
            return;
        }
        let send = |command| ctx.send_viewport_cmd(command);
        match self.mode {
            Mode::Window => {}
            Mode::FullScreen => send(ViewportCommand::Fullscreen(false)),
            Mode::Mini => {
                send(ViewportCommand::WindowLevel(WindowLevel::Normal));
                send(ViewportCommand::MinInnerSize(LEAST_WINDOW.into()));
                send(ViewportCommand::InnerSize(self.window.take().unwrap_or(USUAL_WINDOW.into())));
            }
        }
        match mode {
            Mode::Window => {}
            Mode::FullScreen => send(ViewportCommand::Fullscreen(true)),
            Mode::Mini => {
                self.window = Some(ctx.content_rect().size());
                send(ViewportCommand::Maximized(false));
                send(ViewportCommand::MinInnerSize(stage::MINI_LEAST.into()));
                send(ViewportCommand::InnerSize(stage::MINI.into()));
                send(ViewportCommand::WindowLevel(WindowLevel::AlwaysOnTop));
            }
        }
        self.mode = mode;
    }

    pub fn show(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let state = self.core.state();
        self.tell_system(&ctx, &state);
        if !std::mem::replace(&mut self.started, true) {
            restore_size(&ctx);
        }
        self.pictures.begin_frame();
        ui.painter().rect_filled(ui.max_rect(), 0, GROUND);
        let logged_in = state.session.logged_in;
        if !logged_in {
            // Le compte suivant ne doit rien voir de celui-ci.
            (self.shelf, self.history, self.dialog) = (None, None, None);
            self.panels = Panels::default();
            self.sidebar = Sidebar::default();
            self.set_mode(&ctx, Mode::Window);
        }
        let mut shelf = self.shelf.take().unwrap_or_else(|| Shelf::new(state.library));
        if logged_in {
            shelf.poll(&self.core, state.library);
        }
        let mut cx = Cx {
            core: &self.core,
            state: Arc::clone(&state),
            pictures: &mut self.pictures,
            shelf: &shelf,
            side: self.side,
            asks: Vec::new(),
        };

        crate::update::announce(&cx, &mut self.seen.update);
        if logged_in {
            let history = self.history.get_or_insert_with(|| History::new(&cx));
            let created = state.created.as_ref().map(|playlist| playlist.id.clone());
            if created != self.seen.created {
                self.seen.created.clone_from(&created);
                cx.asks.extend(created.map(|id| Ask::Go(Route::Playlist(id))));
            }
            if self.dialog.is_none() {
                shortcuts(&ctx, &mut cx, &mut self.bar, self.people.is_open(), self.mode);
            }
            match self.mode {
                Mode::Window => {
                    let parts =
                        Parts { sidebar: &mut self.sidebar, bar: &mut self.bar, people: &mut self.people, panels: &mut self.panels };
                    shell(ui, &mut cx, history, parts);
                }
                Mode::Mini => self.stage.mini(ui, &mut cx),
                Mode::FullScreen => self.stage.full(ui, &mut cx),
            }
        } else {
            self.welcome.ui(ui, &mut cx);
        }
        if self.dialog.as_mut().is_some_and(|dialog| dialog.show(&ctx, &mut cx)) {
            self.dialog = None;
        }
        let bar = match self.mode {
            Mode::Window => Some(if logged_in { bar::HEIGHT } else { 0.0 }),
            Mode::FullScreen | Mode::Mini => None,
        };
        crate::toasts::show(&ctx, &mut cx, bar);
        dragged(&ctx);

        let mut mode = None;
        let mut retry = false;
        for ask in std::mem::take(&mut cx.asks) {
            match (ask, &mut self.history) {
                (Ask::Dialog(dialog), _) => self.dialog = Some(*dialog),
                (Ask::Thread(friend), _) => {
                    self.people.open(friend);
                    self.people.open_chat(&cx, None);
                    self.side = Some(Side::People);
                    mode = mode.or((self.mode != Mode::Window).then_some(Mode::Window));
                }
                (Ask::Chat(target), _) => {
                    if target.is_some() {
                        self.people.open(None);
                        self.side = Some(Side::People);
                        mode = mode.or((self.mode != Mode::Window).then_some(Mode::Window));
                    }
                    self.people.open_chat(&cx, target);
                }
                (Ask::Side(side), _) => self.side = (self.side != Some(side)).then_some(side),
                (Ask::Mode(wanted), _) => mode = Some(wanted),
                (Ask::RetryShelf, _) => retry = true,
                (Ask::Restart, _) if self.core.relaunch() => {
                    self.leaving = true;
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
                (Ask::Restart, _) => cx.send(Command::Notify("Ferme Unisson et rouvre-le pour changer de version.".to_owned())),
                (Ask::Go(route), Some(history)) => history.go(&cx, route),
                (Ask::Search(text), Some(history)) => {
                    history.go(&cx, Route::Search);
                    if let Some(field) = history.current().search_text() {
                        *field = text;
                    }
                }
                (Ask::Back, Some(history)) => history.back(),
                (Ask::Forward, Some(history)) => history.forward(),
                (_, None) => {}
            }
            ctx.request_repaint();
        }
        if self.side != Some(Side::People) {
            // Une conversation cachée ne se relit pas toutes les secondes.
            self.people.open_chat(&cx, None);
        }
        if retry {
            shelf.retry();
        }
        if logged_in {
            self.shelf = Some(shelf);
        }
        if let Some(mode) = mode {
            self.set_mode(&ctx, mode);
        }

        // Un message n'est lu que si la fenêtre est vraiment regardée.
        let watching = self.side == Some(Side::People) && self.mode == Mode::Window && ctx.input(|input| input.focused);
        let reading = self.people.reading().filter(|_| watching).map(str::to_owned);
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

/// Fermée réduite ou en mini-lecteur, la fenêtre a retenu une taille inutilisable et une place au hasard.
fn restore_size(ctx: &Context) {
    let size = ctx.content_rect().size();
    if size.x >= LEAST_WINDOW[0] - 1.0 && size.y >= LEAST_WINDOW[1] - 1.0 {
        return;
    }
    let screen = ctx.input(|input| input.viewport().monitor_size);
    let usual: Vec2 = USUAL_WINDOW.into();
    // Un peu de marge pour le titre de la fenêtre et la barre des tâches.
    let size = screen.map_or(usual, |screen| usual.min(screen * 0.88)).max(LEAST_WINDOW.into());
    ctx.send_viewport_cmd(ViewportCommand::InnerSize(size));
    if let Some(screen) = screen {
        ctx.send_viewport_cmd(ViewportCommand::OuterPosition(((screen - size) / 2.0).max(Vec2::ZERO).to_pos2()));
    }
}

struct Parts<'a> {
    sidebar: &'a mut Sidebar,
    bar: &'a mut Bar,
    people: &'a mut People,
    panels: &'a mut Panels,
}

fn shell(ui: &mut Ui, cx: &mut Cx, history: &mut History, parts: Parts) {
    let window = ui.max_rect();
    let area = window.with_max_y(window.bottom() - bar::HEIGHT);
    let right_width = if cx.side.is_some() { (area.width() * 0.23).clamp(256.0, 340.0).round() } else { 0.0 };
    let wide = (area.width() * 0.21).clamp(248.0, 330.0).round();
    let forced = area.width() - right_width - wide < LEAST_PAGE;
    let left_width = if forced || cx.state.session.preferences.narrow_library { sidebar::NARROW } else { wide };
    let (left, right) = (area.left() + left_width, area.right() - right_width);
    let column = |ui: &mut Ui, rect: Rect, salt: &str| {
        let mut child = ui.new_child(UiBuilder::new().max_rect(rect).id_salt(salt));
        child.set_clip_rect(rect);
        child
    };
    let route = history.current().route.clone();
    parts.sidebar.ui(&mut column(ui, area.with_max_x(left), "bibliothèque"), cx, &route, forced);
    let middle = Rect::from_min_max(pos2(left, area.top()), pos2(right, area.bottom()));
    let page = middle.with_min_y(middle.top() + TOP);
    history.current().ui(&mut column(ui, page, "page"), cx);
    top_bar(&mut column(ui, middle.with_max_y(page.top()), "barre"), cx, history);
    let panel = area.with_min_x(right);
    match cx.side {
        Some(Side::People) => parts.people.ui(&mut column(ui, panel, "gens"), cx),
        Some(side) => parts.panels.ui(&mut column(ui, panel, "panneau"), cx, side),
        None => {}
    }
    parts.bar.ui(&mut column(ui, window.with_min_y(area.bottom()), "lecteur"), cx, route == Route::Lyrics);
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
    let home = history.current().route == Route::Home;
    if IconButton::new(icons::HOUSE, "Accueil")
        .size(20.0)
        .lit(home, TEXT)
        .show(ui, pos2(area.left() + 108.0, y), id.with("accueil"))
        .clicked()
    {
        cx.go(Route::Home);
    }

    let mut x = area.right() - 34.0;
    let settings = history.current().route == Route::Settings;
    if IconButton::new(icons::SETTINGS, "Réglages").lit(settings, MUSIC).show(ui, pos2(x, y), id.with("reglages")).clicked() {
        cx.go(Route::Settings);
    }
    x -= 36.0;
    let people = cx.side == Some(Side::People);
    let friends = pos2(x, y);
    if IconButton::new(icons::USERS_ROUND, "Amis").size(20.0).lit(people, PEOPLE).show(ui, friends, id.with("amis")).clicked() {
        cx.asks.push(Ask::Side(Side::People));
    }
    // La liste ouverte montre déjà qui a écrit.
    let waiting = cx.state.spotify_jam.unread() + cx.state.social.unread() + u32::try_from(cx.state.social.incoming.len()).unwrap_or(0);
    if waiting > 0 && !people {
        let dot = friends + vec2(11.0, -10.0);
        ui.painter().circle_filled(dot, 8.5, PEOPLE);
        ui.painter().text(dot, Align2::CENTER_CENTER, waiting.min(9), strong(11.0), ON_MUSIC);
    }
    x -= 36.0;
    let jam = cx.state.social.jam.is_some() || cx.state.spotify_jam.room.is_some();
    let on = jam || history.current().route == Route::Jam;
    if IconButton::new(icons::HEADPHONES, "Jam").size(20.0).lit(on, PEOPLE).show(ui, pos2(x, y), id.with("jam")).clicked() {
        cx.go(Route::Jam);
    }

    x -= 22.0;
    x -= crate::update::restart_button(ui, cx, x, y);

    let (start, end) = (area.left() + 136.0, x - 6.0);
    let width = (end - start).min(460.0);
    // Au milieu quand la place le permet, comme on s'attend à la trouver.
    let left = (area.center().x - width / 2.0).clamp(start, end - width);
    search_field(ui, cx, history, Rect::from_min_size(pos2(left, y - 19.0), vec2(width, 38.0)));
}

/// Les titres tenus à la souris suivent le pointeur.
fn dragged(ctx: &Context) {
    let Some(held) = DragAndDrop::payload::<Dragged>(ctx) else { return };
    let Some(pointer) = ctx.input(|input| input.pointer.interact_pos()) else { return };
    let text = match &*held.tracks {
        [track] => track.name.clone(),
        tracks => count(tracks.len(), "titre"),
    };
    Area::new(Id::unique("déplacement")).order(Order::Tooltip).interactable(false).fixed_pos(pointer + vec2(14.0, 10.0)).show(ctx, |ui| {
        let galley = widgets::line(ui, &text, strong(13.5), ON_MUSIC, 220.0);
        let (_, rect) = ui.allocate_space(galley.size() + vec2(24.0, 14.0));
        ui.painter().rect_filled(rect, 14, MUSIC);
        ui.painter().galley(rect.center() - galley.size() / 2.0, galley, ON_MUSIC);
    });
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
        .hint_text(egui::RichText::new("Que veux-tu écouter ?").color(SOFT.gamma_multiply(0.8)));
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

fn shortcuts(ctx: &Context, cx: &mut Cx, bar: &mut Bar, in_thread: bool, mode: Mode) {
    const LIKE: Modifiers = Modifiers { alt: true, shift: true, ..Modifiers::NONE };
    let pressed = |modifiers: Modifiers, key: Key| ctx.input_mut(|input| input.consume_key(modifiers, key));
    let switch = |wanted: Mode| Ask::Mode(if mode == wanted { Mode::Window } else { wanted });
    if pressed(Modifiers::NONE, Key::F11) {
        cx.asks.push(switch(Mode::FullScreen));
    }
    if pressed(Modifiers::COMMAND, Key::M) {
        cx.asks.push(switch(Mode::Mini));
    }
    if mode == Mode::Window {
        if pressed(Modifiers::COMMAND, Key::K) || pressed(Modifiers::COMMAND, Key::F) || pressed(Modifiers::COMMAND, Key::L) {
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
        if pressed(LIKE, Key::Q) {
            cx.asks.push(Ask::Side(Side::Queue));
        }
        if pressed(LIKE, Key::H) {
            cx.go(Route::Home);
        }
        if pressed(Modifiers::COMMAND, Key::N) {
            cx.open(Dialog::NewPlaylist(String::new()));
        }
        if pressed(Modifiers::COMMAND, Key::Slash) {
            cx.open(Dialog::Shortcuts);
        }
    }
    // Le reste gênerait la frappe.
    if ctx.memory(|memory| memory.focused().is_some()) || egui::Popup::is_any_open(ctx) {
        return;
    }
    let state = Arc::clone(&cx.state);
    let player = &state.player;
    if pressed(LIKE, Key::B)
        && let Some(track) = &player.track
    {
        cx.send(Command::Save { uri: track.uri.clone(), name: track.name.clone(), saved: player.saved != Some(true) });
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
    let position = player.position_at(std::time::Instant::now());
    if pressed(Modifiers::SHIFT, Key::ArrowRight) {
        cx.send(Command::Seek((position + SEEK_STEP).min(player.duration)));
    }
    if pressed(Modifiers::SHIFT, Key::ArrowLeft) {
        cx.send(Command::Seek(position.saturating_sub(SEEK_STEP)));
    }
    let alone = state.social.jam.is_none();
    if pressed(Modifiers::COMMAND, Key::S) && alone {
        cx.send(Command::Shuffle);
    }
    if pressed(Modifiers::COMMAND, Key::R) && alone {
        cx.send(Command::Repeat);
    }
    if pressed(Modifiers::NONE, Key::M) {
        bar.volume.toggle(cx);
    }
    for (key, step) in [(Key::ArrowUp, VOLUME_STEP), (Key::ArrowDown, -VOLUME_STEP)] {
        if pressed(Modifiers::COMMAND, key)
            && let Some(volume) = state.volume()
        {
            cx.send(Command::Volume(volume + step));
        }
    }
    if pressed(Modifiers::NONE, Key::Escape) {
        if mode == Mode::FullScreen {
            cx.asks.push(Ask::Mode(Mode::Window));
        } else if in_thread && cx.side == Some(Side::People) {
            cx.asks.push(Ask::Thread(None));
        }
    }
}
