//! La fenêtre : la bibliothèque à gauche, la page au milieu, les gens à droite, le lecteur en bas.

use std::sync::Arc;
use std::time::Duration;

use eframe::egui::{
    self, Align2, Area, Context, CursorIcon, DragAndDrop, Id, Key, Modifiers, Order, PointerButton, Popup, Pos2, Rect, Role, Sense,
    StrokeKind, TextEdit, Ui, UiBuilder, UserAttentionType, Vec2, ViewportCommand, WidgetInfo, WindowLevel, pos2, vec2,
};
use unisson_core::model::Kind;
use unisson_core::{Command, Core, Duplicates, State};
use unisson_windows::zones::Zones;

use crate::bar::{self, Bar};
use crate::caption;
use crate::cx::{Ask, Cx, Dragged, Mode};
use crate::dialogs::Dialog;
use crate::format::count;
use crate::hearts::Hearts;
use crate::icons;
use crate::look::Look;
use crate::news::News;
use crate::pages::welcome::Welcome;
use crate::pages::{History, Route};
use crate::people::People;
use crate::pictures::{Pictures, Size};
use crate::shelf::Shelf;
use crate::side::{Panels, Side};
use crate::sidebar::{self, Sidebar};
use crate::stage::{self, Stage};
use crate::theme::{self, GROUND, ON_MUSIC, PEOPLE, RAISED, SOFT, TEXT, body, music, strong};
use crate::transport::Tint;
use crate::tray::Hide;
use crate::widgets::{self, IconButton, menu, menu_item};

const TOP: f32 = 64.0;
/// Vide entre les colonnes.
const GAP: f32 = 8.0;
/// En dessous de cette largeur, la page étoufferait : la bibliothèque se réduit aux pochettes.
const LEAST_PAGE: f32 = 470.0;
const LIBRARY_WIDTHS: std::ops::RangeInclusive<f32> = 220.0..=480.0;
const PANEL_WIDTHS: std::ops::RangeInclusive<f32> = 260.0..=460.0;
const VOLUME_STEP: f32 = 0.05;
/// Grossissements proposés.
pub const ZOOMS: [f32; 7] = [0.8, 0.9, 1.0, 1.1, 1.25, 1.4, 1.6];
const SEEK_STEP: Duration = Duration::from_secs(5);
/// Tient dans la moitié et dans le quart d'un écran de 1920 × 1080, où l'on ancre volontiers une fenêtre.
pub const LEAST_WINDOW: [f32; 2] = [940.0, 500.0];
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
    /// Teinte de la pochette en cours, qui déteint sur la fenêtre.
    tint: Tint,
    hearts: Hearts,
    /// Colonne en train de changer de largeur.
    resized: Option<(Edge, f32)>,
    mode: Mode,
    /// Taille à retrouver en quittant le mini-lecteur, et si la fenêtre était agrandie.
    window: Option<(Vec2, bool)>,
    /// Présent quand Unisson dessine lui-même sa barre de titre.
    frame: Option<caption::Tell>,
    started: bool,
    /// L'application s'arrête pour de bon, même si la fermer la réduit d'habitude.
    leaving: bool,
    /// L'icône près de l'horloge, là où il y en a une.
    tray: Option<Hide>,
    /// Images dessinées avant de se cacher au démarrage : eframe montre la fenêtre après la première.
    hide_in: Option<u8>,
    welcome: Welcome,
    dialog: Option<Dialog>,
    seen: Seen,
    news: News,
}

/// Ce qui a déjà été signalé au système.
#[derive(Default)]
struct Seen {
    unread: u32,
    starting: bool,
    title: String,
    focus_requests: u64,
    reading: Option<String>,
    /// Playlist neuve déjà ouverte.
    created: Option<String>,
    duplicates: Option<Arc<Duplicates>>,
    refusals: u64,
    /// Spotify imposait une pause à l'image d'avant.
    paused: bool,
    /// Mise à jour déjà annoncée.
    update: Option<String>,
}

impl App {
    pub fn new(ctx: &Context, core: Core) -> Self {
        theme::install(ctx);
        // Unisson retient lui-même le grossissement choisi.
        ctx.options_mut(|options| options.zoom_with_keyboard = false);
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
            tint: Tint::default(),
            hearts: Hearts::default(),
            resized: None,
            mode: Mode::Window,
            window: None,
            frame: None,
            started: false,
            leaving: false,
            tray: None,
            hide_in: None,
            welcome: Welcome::default(),
            dialog: None,
            seen: Seen::default(),
            news: News::default(),
        }
    }

    pub fn hide_with(&mut self, tray: Hide) {
        self.tray = Some(tray);
    }

    /// Ne laisse que l'icône près de l'horloge, ou réduit la fenêtre s'il n'y en a pas.
    fn put_away(&self, ctx: &Context) {
        match &self.tray {
            Some(tray) => tray.now(),
            None => ctx.send_viewport_cmd(ViewportCommand::Minimized(true)),
        }
    }

    /// Dessine aussi la barre de titre. `tell` apprend, à chaque image, ce qui s'y trouve.
    #[must_use]
    pub fn framed(mut self, tell: impl Fn(Zones) + 'static) -> Self {
        self.frame = Some(Box::new(tell));
        self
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
        if state.player.starting && !self.seen.starting && state.session.preferences.panel_on_play {
            self.side = Some(Side::Playing);
        }
        self.seen.starting = state.player.starting;
        if state.focus_requests != self.seen.focus_requests {
            self.seen.focus_requests = state.focus_requests;
            ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(ViewportCommand::Focus);
        }
        self.leaving |= self.tray.as_ref().is_some_and(Hide::leaving);
        if state.session.preferences.close_minimizes && !self.leaving && ctx.input(|input| input.viewport().close_requested()) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.put_away(ctx);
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
                let (size, maximized) = self.window.take().unwrap_or((USUAL_WINDOW.into(), false));
                // Agrandie, la fenêtre avait la taille de l'écran : ce n'est pas celle qu'il faut lui rendre.
                send(ViewportCommand::InnerSize(if maximized { USUAL_WINDOW.into() } else { size }));
                if maximized {
                    send(ViewportCommand::Maximized(true));
                }
            }
        }
        match mode {
            Mode::Window => {}
            Mode::FullScreen => send(ViewportCommand::Fullscreen(true)),
            Mode::Mini => {
                let maximized = ctx.input(|input| input.viewport().maximized == Some(true));
                self.window = Some((ctx.content_rect().size(), maximized));
                let title = if self.frame.is_some() { caption::MINI_HANDLE } else { 0.0 };
                send(ViewportCommand::Maximized(false));
                send(ViewportCommand::MinInnerSize(Vec2::from(stage::MINI_LEAST) + vec2(0.0, title)));
                send(ViewportCommand::InnerSize(Vec2::from(stage::MINI) + vec2(0.0, title)));
                send(ViewportCommand::WindowLevel(WindowLevel::AlwaysOnTop));
            }
        }
        self.mode = mode;
    }

    pub fn show(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let state = self.core.state();
        self.tell_system(&ctx, &state);
        let preferences = &state.session.preferences;
        if !std::mem::replace(&mut self.started, true) {
            restore_size(&ctx);
            if preferences.start_minimized && logged_in(&state) {
                self.hide_in = Some(2);
            }
        }
        if let Some(left) = self.hide_in {
            self.hide_in = left.checked_sub(1);
            if self.hide_in.is_none() {
                self.put_away(&ctx);
            }
            ctx.request_repaint();
        }
        let zoom = preferences.zoom.clamp(ZOOMS[0], ZOOMS[ZOOMS.len() - 1]);
        if (ctx.zoom_factor() - zoom).abs() > 0.001 {
            ctx.set_zoom_factor(zoom);
        }
        self.pictures.begin_frame();
        let logged_in = logged_in(&state);
        if !logged_in {
            // Le compte suivant ne doit rien voir de celui-ci.
            (self.shelf, self.history, self.dialog) = (None, None, None);
            self.panels = Panels::default();
            self.sidebar = Sidebar::default();
            self.set_mode(&ctx, Mode::Window);
        }
        let mut shelf = self.shelf.take().unwrap_or_else(|| Shelf::new(state.library));
        if logged_in {
            shelf.poll(&self.core, state.library, state.sources);
        }
        let mut hearts = std::mem::take(&mut self.hearts);
        if std::mem::replace(&mut self.seen.refusals, state.refusals) != state.refusals {
            // Des cœurs montrés d'avance sont faux : on redemande ceux que l'on voit.
            hearts = Hearts::default();
        }
        let mut cx = Cx {
            core: &self.core,
            state: Arc::clone(&state),
            pictures: &mut self.pictures,
            shelf: &shelf,
            hearts: &hearts,
            side: self.side,
            look: Look::new(ui.max_rect(), None),
            framed: self.frame.is_some(),
            asks: Vec::new(),
        };
        let tone = self.tint.follow(ui, &mut cx, GROUND, 1.0);
        let tone = (logged_in && tone != GROUND).then_some(tone);
        let preferences = &state.session.preferences;
        theme::choose(theme::accent_color(preferences.accent, tone), preferences.reduced_motion);
        cx.look = Look::new(ui.max_rect(), tone.filter(|_| preferences.ambience));
        cx.look.paint(ui);

        crate::update::announce(&cx, &mut self.seen.update);
        if logged_in {
            self.news.poll(&ctx, &cx);
            let history = self.history.get_or_insert_with(|| History::new(&cx));
            if let Some(duplicates) = &state.duplicates
                && self.seen.duplicates.as_ref().is_none_or(|seen| !Arc::ptr_eq(seen, duplicates))
            {
                self.seen.duplicates = Some(Arc::clone(duplicates));
                cx.open(Dialog::Duplicates(Arc::clone(duplicates)));
            }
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
                    shell(ui, &mut cx, history, parts, &mut self.resized);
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
        if let Some(tell) = &self.frame {
            caption::show(&ctx, self.mode, tell);
        }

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
        let paused = self.core.pause().is_some();
        let over = std::mem::replace(&mut self.seen.paused, paused) && !paused;
        if retry || over {
            shelf.retry();
        }
        if logged_in {
            hearts.poll(&ctx, &self.core);
            self.hearts = hearts;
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

fn logged_in(state: &State) -> bool {
    state.session.logged_in
}

/// Bord que l'on tire pour changer la largeur d'une colonne.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Edge {
    Library,
    Panel,
}

fn shell(ui: &mut Ui, cx: &mut Cx, history: &mut History, parts: Parts, resized: &mut Option<(Edge, f32)>) {
    let window = ui.max_rect();
    let area = Rect::from_min_max(window.min + vec2(GAP, TOP), window.max - vec2(GAP, bar::HEIGHT));
    let preferences = cx.state.session.preferences.clone();
    let held = |edge: Edge| resized.filter(|(held, _)| *held == edge).map(|(_, width)| width);
    let usual = (area.width() * 0.23).clamp(270.0, 340.0);
    let panel_width = held(Edge::Panel).or(preferences.panel_width).unwrap_or(usual);
    // Le panneau cède le premier quand la fenêtre rétrécit.
    let room = area.width() - LEAST_PAGE - 2.0 * GAP;
    let right_width = if cx.side.is_some() { panel_width.min(room - sidebar::NARROW).max(*PANEL_WIDTHS.start()).round() } else { -GAP };
    let usual = (area.width() * 0.22).clamp(256.0, 340.0);
    let wide = held(Edge::Library).or(preferences.library_width).unwrap_or(usual).round();
    let wide = if room - right_width >= *LIBRARY_WIDTHS.start() { wide.min(room - right_width) } else { wide };
    let forced = room - right_width < wide;
    let narrow = forced || held(Edge::Library).map_or(preferences.narrow_library, |width| width < 150.0);
    let left_width = if narrow { sidebar::NARROW } else { wide.max(*LIBRARY_WIDTHS.start()) };
    let (left, right) = (area.left() + left_width, area.right() - right_width);

    let look = cx.look;
    let column = |ui: &mut Ui, rect: Rect, salt: &str| {
        ui.painter().rect_filled(rect, crate::look::RADIUS, look.panel);
        let mut child = ui.new_child(UiBuilder::new().max_rect(rect).id_salt(salt));
        child.set_clip_rect(rect);
        child
    };
    let route = history.current().route.clone();
    let library = area.with_max_x(left);
    parts.sidebar.ui(&mut column(ui, library, "bibliothèque"), cx, &route, forced);
    let page = Rect::from_min_max(pos2(left + GAP, area.top()), pos2(right - GAP, area.bottom()));
    history.current().ui(&mut column(ui, page, "page"), cx);
    let panel = area.with_min_x(right);
    match cx.side {
        Some(Side::People) => parts.people.ui(&mut column(ui, panel, "gens"), cx),
        Some(side) => parts.panels.ui(&mut column(ui, panel, "panneau"), cx, side),
        None => {}
    }
    for rect in [Some(library), Some(page), cx.side.map(|_| panel)].into_iter().flatten() {
        look.round(ui, rect);
    }
    let free = |ui: &mut Ui, rect: Rect, salt: &str| ui.new_child(UiBuilder::new().max_rect(rect).id_salt(salt));
    top_bar(&mut free(ui, window.with_max_y(area.top()), "barre"), cx, history);
    parts.bar.ui(&mut free(ui, window.with_min_y(area.bottom()), "lecteur"), cx, route == Route::Lyrics);

    if !forced {
        resize(ui, cx, resized, Edge::Library, area.with_min_x(left).with_max_x(left + GAP), |pointer| pointer - area.left() - GAP / 2.0);
    }
    if cx.side.is_some() {
        resize(ui, cx, resized, Edge::Panel, area.with_min_x(right - GAP).with_max_x(right), |pointer| area.right() - pointer - GAP / 2.0);
    }
}

fn resize(ui: &Ui, cx: &Cx, resized: &mut Option<(Edge, f32)>, edge: Edge, grip: Rect, width: impl Fn(f32) -> f32) {
    let (label, widths) = match edge {
        Edge::Library => ("Largeur de la bibliothèque", LIBRARY_WIDTHS),
        Edge::Panel => ("Largeur du panneau", PANEL_WIDTHS),
    };
    let id = Id::unique(label);
    let response = ui.interact(grip, id, Sense::click_and_drag()).on_hover_cursor(CursorIcon::ResizeHorizontal);
    let lit = ui.ctx().animate_bool_with_time(id.with("survol"), response.hovered() || response.dragged(), theme::quick());
    if lit > 0.0 {
        let line = Rect::from_center_size(grip.center(), vec2(2.0, grip.height() - 24.0));
        ui.painter().rect_filled(line, 1, TEXT.gamma_multiply(0.45 * lit));
    }
    if response.double_clicked() {
        // Retour à la largeur d'origine.
        return cx.prefer(|preferences| match edge {
            Edge::Library => (preferences.library_width, preferences.narrow_library) = (None, false),
            Edge::Panel => preferences.panel_width = None,
        });
    }
    if let Some(pointer) = response.interact_pointer_pos().filter(|_| response.dragged()) {
        let wanted = width(pointer.x);
        let least = if edge == Edge::Library { 0.0 } else { *widths.start() };
        *resized = Some((edge, wanted.clamp(least, *widths.end())));
    }
    if response.drag_stopped()
        && let Some((_, width)) = resized.take()
    {
        cx.prefer(|preferences| match edge {
            Edge::Library if width < 150.0 => preferences.narrow_library = true,
            Edge::Library => (preferences.library_width, preferences.narrow_library) = (Some(width.max(*widths.start())), false),
            Edge::Panel => preferences.panel_width = Some(width),
        });
    }
}

fn top_bar(ui: &mut Ui, cx: &mut Cx, history: &mut History) {
    let area = ui.max_rect();
    let y = area.center().y;
    let id = ui.scope_id();
    let route = history.current().route.clone();
    if IconButton::new(icons::CHEVRON_LEFT, "Page précédente")
        .size(24.0)
        .enabled(history.can_go_back())
        .show(ui, pos2(area.left() + 34.0, y), id.with("retour"))
        .clicked()
    {
        cx.asks.push(Ask::Back);
    }
    if IconButton::new(icons::CHEVRON_RIGHT, "Page suivante")
        .size(24.0)
        .enabled(history.can_go_forward())
        .show(ui, pos2(area.left() + 70.0, y), id.with("suite"))
        .clicked()
    {
        cx.asks.push(Ask::Forward);
    }

    let mut x = area.right() - 36.0 - if cx.framed { caption::WIDTH } else { 0.0 };
    account(ui, cx, pos2(x, y), id.with("compte"));
    x -= 44.0;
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
    x -= 38.0;
    let jam = cx.state.social.jam.is_some() || cx.state.spotify_jam.room.is_some();
    let on = jam || route == Route::Jam;
    if IconButton::new(icons::HEADPHONES, "Jam").size(20.0).lit(on, PEOPLE).show(ui, pos2(x, y), id.with("jam")).clicked() {
        cx.go(Route::Jam);
    }
    x -= 38.0;
    let news = route == Route::Releases;
    if IconButton::new(icons::BELL, "Quoi de neuf").size(20.0).lit(news, music()).show(ui, pos2(x, y), id.with("nouveautés")).clicked() {
        cx.go(Route::Releases);
    }
    let fresh = cx.state.session.preferences.new_releases;
    if news && fresh > 0 {
        cx.prefer(|preferences| preferences.new_releases = 0);
    } else if fresh > 0 {
        let dot = pos2(x + 9.0, y - 9.0);
        ui.painter().circle_filled(dot, 8.0, music());
        ui.painter().text(dot, Align2::CENTER_CENTER, fresh.min(9), strong(10.5), ON_MUSIC);
    }
    x -= 24.0;
    x -= crate::update::restart_button(ui, cx, x, y);

    // Accueil et recherche au milieu de la fenêtre, tant que la place le permet.
    const HOME: f32 = 48.0;
    let (start, end) = (area.left() + 100.0, x - 6.0);
    let width = (end - start).min(530.0);
    let left = (area.center().x - width / 2.0).clamp(start, (end - width).max(start));
    home_button(ui, cx, pos2(left + HOME / 2.0, y), id.with("accueil"), route == Route::Home);
    search_field(ui, cx, history, Rect::from_min_max(pos2(left + HOME + 8.0, y - 23.0), pos2(left + width, y + 23.0)));
}

fn home_button(ui: &Ui, cx: &mut Cx, center: Pos2, id: Id, on: bool) {
    let response =
        ui.interact(Rect::from_center_size(center, vec2(46.0, 46.0)), id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Accueil"));
    let hover = ui.ctx().animate_bool_with_time(id.with("survol"), response.hovered(), theme::quick());
    ui.painter().circle_filled(center, 23.0 + hover, theme::mix(RAISED, theme::LINE, hover));
    widgets::paint_icon(ui, center, icons::HOUSE, 21.0, if on { TEXT } else { theme::mix(SOFT, TEXT, hover) });
    widgets::focus_ring(ui, &response, response.rect, 23);
    if response.on_hover_text("Accueil").clicked() {
        cx.go(Route::Home);
    }
}

/// Portrait du compte et son menu.
fn account(ui: &mut Ui, cx: &mut Cx, center: Pos2, id: Id) {
    let rect = Rect::from_center_size(center, vec2(40.0, 40.0));
    let response = ui.interact(rect, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Compte"));
    let hover = ui.ctx().animate_bool_with_time(id.with("survol"), response.hovered(), theme::quick());
    ui.painter().circle_filled(center, 21.0 + hover, theme::mix(RAISED, theme::LINE, hover));
    let me = cx.shelf.me();
    let (name, image) = me.as_ref().map_or(("", None), |me| (me.name.as_str(), me.image.as_deref()));
    widgets::portrait(ui, cx, Rect::from_center_size(center, vec2(32.0, 32.0)), image, name, Size::Small);
    widgets::focus_ring(ui, &response, rect, 20);
    if cx.state.session.preferences.private {
        let dot = center + vec2(13.0, 13.0);
        ui.painter().circle_filled(dot, 9.0, music());
        widgets::paint_icon(ui, dot, icons::EYE_OFF, 11.0, ON_MUSIC);
    }
    menu(Popup::menu(&response), |ui| {
        if !name.is_empty() {
            let (_, line) = ui.allocate_space(vec2(ui.available_width(), 30.0));
            widgets::paint_line(ui, pos2(line.left() + 12.0, line.center().y), name, strong(14.5), TEXT, line.width() - 20.0);
        }
        for (icon, text, route) in [
            (icons::USER_ROUND, "Profil", Route::Profile),
            (icons::HISTORY, "Écoutés récemment", Route::Recents),
            (icons::CHART_COLUMN, "Tes statistiques", Route::Stats),
        ] {
            if menu_item(ui, icon, text, false) {
                cx.go(route);
            }
        }
        widgets::menu_separator(ui);
        let private = cx.state.session.preferences.private;
        if menu_item(ui, if private { icons::CHECK } else { icons::EYE_OFF }, "Session privée", false) {
            cx.prefer(|preferences| preferences.private = !private);
        }
        if menu_item(ui, icons::MINI, "Mini-lecteur", false) {
            cx.asks.push(Ask::Mode(Mode::Mini));
        }
        if menu_item(ui, icons::KEYBOARD, "Raccourcis clavier", false) {
            cx.open(Dialog::Shortcuts);
        }
        if menu_item(ui, icons::SETTINGS, "Réglages", false) {
            cx.go(Route::Settings);
        }
        widgets::menu_separator(ui);
        if menu_item(ui, icons::LOG_OUT, "Se déconnecter", false) {
            cx.send(Command::Logout);
        }
    });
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
        ui.painter().rect_filled(rect, 14, music());
        ui.painter().galley(rect.center() - galley.size() / 2.0, galley, ON_MUSIC);
    });
}

fn search_id() -> Id {
    Id::unique("recherche")
}

fn search_field(ui: &mut Ui, cx: &mut Cx, history: &mut History, rect: Rect) {
    let id = search_id();
    let focused = ui.memory(|memory| memory.has_focus(id));
    let stroke = if focused { egui::Stroke::new(2.0, TEXT) } else { egui::Stroke::NONE };
    ui.painter().rect(rect, 23, if focused || ui.rect_contains_pointer(rect) { theme::LINE } else { RAISED }, stroke, StrokeKind::Inside);
    widgets::paint_icon(ui, pos2(rect.left() + 25.0, rect.center().y), icons::SEARCH, 19.0, if focused { TEXT } else { SOFT });
    let browse = pos2(rect.right() - 25.0, rect.center().y);
    let line = Rect::from_center_size(pos2(rect.right() - 50.0, rect.center().y), vec2(1.0, 24.0));
    ui.painter().rect_filled(line, 0, SOFT.gamma_multiply(0.4));
    let mut fallback = String::new();
    let searching = history.current().route == Route::Search;
    let text = history.current().search_text().unwrap_or(&mut fallback);
    let edit = TextEdit::singleline(text)
        .id(id)
        .frame(egui::Frame::NONE)
        .font(body(15.0))
        .desired_width(f32::INFINITY)
        .align(egui::Align2::LEFT_CENTER)
        .hint_text(egui::RichText::new("Que veux-tu écouter ?").color(SOFT.gamma_multiply(0.8)));
    let response = ui.put(Rect::from_min_max(pos2(rect.left() + 44.0, rect.top() + 4.0), rect.max - vec2(58.0, 4.0)), edit);
    response.widget_info(|| {
        let mut info = WidgetInfo::labeled(Role::TextInput, true, "Rechercher");
        info.current_text_value = Some(text.clone());
        info
    });
    let clear = searching && !text.is_empty();
    let (icon, label) = if clear { (icons::X, "Effacer la recherche") } else { (icons::COMPASS, "Parcourir") };
    if IconButton::new(icon, label).size(19.0).lit(searching && !clear, TEXT).show(ui, browse, id.with("parcourir")).clicked() {
        text.clear();
        cx.go(Route::Search);
    }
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
    let zoom = cx.state.session.preferences.zoom;
    let bigger = pressed(Modifiers::COMMAND, Key::Plus) || pressed(Modifiers::COMMAND, Key::Equals);
    for (on, wanted) in [
        (bigger, ZOOMS.into_iter().find(|step| *step > zoom + 0.01)),
        (pressed(Modifiers::COMMAND, Key::Minus), ZOOMS.into_iter().rev().find(|step| *step < zoom - 0.01)),
        (pressed(Modifiers::COMMAND, Key::Num0), Some(1.0)),
    ] {
        if let Some(wanted) = wanted.filter(|_| on) {
            cx.prefer(|preferences| preferences.zoom = wanted);
        }
    }
    if mode == Mode::Window {
        // Les plus précis d'abord : egui tolère une touche Maj en trop.
        let playing = cx.state.player.track.clone();
        if pressed(Modifiers::COMMAND | Modifiers::SHIFT, Key::A)
            && let Some(id) = playing.as_ref().and_then(|track| track.artists.first()?.id.clone())
        {
            cx.go(Route::Artist(id));
        }
        if pressed(Modifiers::COMMAND | Modifiers::SHIFT, Key::B)
            && let Some(id) = playing.as_ref().and_then(|track| track.album.as_ref()?.id.clone())
        {
            cx.go(Route::Album(id));
        }
        if pressed(Modifiers::COMMAND, Key::K) {
            cx.open(Dialog::palette());
        }
        if pressed(Modifiers::COMMAND, Key::F) {
            // La page l'ouvre si elle a une liste à filtrer.
            crate::tracks::ask_filter(ctx);
        }
        if pressed(Modifiers::COMMAND, Key::L) || crate::tracks::filter_unused(ctx) {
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
        for (key, route) in [
            (Key::H, Route::Home),
            (Key::Num0, Route::Library),
            (Key::Num1, Route::Shelf(Kind::Playlist)),
            (Key::Num2, Route::Shelf(Kind::Show)),
            (Key::Num3, Route::Shelf(Kind::Artist)),
            (Key::Num4, Route::Shelf(Kind::Album)),
            (Key::Num5, Route::Shelf(Kind::Book)),
            (Key::S, Route::Liked),
            (Key::M, Route::Mixes),
            (Key::N, Route::Releases),
            (Key::C, Route::Charts),
        ] {
            if pressed(LIKE, key) {
                cx.go(route);
            }
        }
        if pressed(LIKE, Key::Q) {
            cx.asks.push(Ask::Side(Side::Queue));
        }
        if pressed(LIKE, Key::R) || pressed(LIKE, Key::J) {
            cx.asks.push(Ask::Side(Side::Playing));
        }
        if pressed(LIKE, Key::L) || pressed(Modifiers::COMMAND, Key::B) {
            cx.prefer(|preferences| preferences.narrow_library = !preferences.narrow_library);
        }
        if pressed(LIKE, Key::F6) {
            cx.send(Command::Logout);
        }
        if pressed(Modifiers::COMMAND, Key::Comma) {
            cx.go(Route::Settings);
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
