//! Une conversation avec un ami.

use std::sync::Arc;

use eframe::egui::{
    self, Align2, CornerRadius, Event, Frame, Key, KeyboardShortcut, Label, Margin, Modifiers, Popup, Rect, RichText, Role, ScrollArea,
    Sense, TextEdit, Ui, WidgetInfo, pos2, vec2,
};
use unisson_core::{Command, Thread, from_shared};
use unisson_protocol::{ClientMessage, Message, MessageBody, Track as Shared, limits};

use crate::cx::{Ask, Cx};
use crate::format;
use crate::icons;
use crate::pages::Route;
use crate::people::{HEAD, PAD, child, friend_menu, offline_note};
use crate::pictures::Size;
use crate::theme::{PANEL, PEOPLE, RAISED, SOFT, TEXT, body, mix, strong, title};
use crate::tracks::track_menu;
use crate::widgets::{self, IconButton, Tone, button_enabled, menu, paint_line};

/// Distance du haut à laquelle les messages plus anciens sont demandés.
const NEAR_TOP: f32 = 120.0;
const COMPOSER_ROWS: f32 = 6.0;
const BUBBLE: Margin = Margin { left: 13, right: 13, top: 9, bottom: 9 };

pub struct ThreadView {
    friend: String,
    composer: Composer,
    /// Premier message affiché et hauteur du contenu, pour ne pas bouger quand l'historique arrive.
    seen: Option<(i64, f32)>,
    /// Position de défilement à imposer au prochain dessin.
    jump: Option<f32>,
}

impl ThreadView {
    pub fn new(friend: String) -> Self {
        Self { friend, composer: Composer::default(), seen: None, jump: None }
    }

    pub fn friend(&self) -> &str {
        &self.friend
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let state = Arc::clone(&cx.state);
        let Some(friend) = state.social.friend(&self.friend) else { return };
        let area = ui.max_rect();
        ui.spacing_mut().item_spacing.y = 0.0;

        let (id, head) = ui.allocate_space(vec2(ui.available_width(), HEAD));
        let middle = head.center().y;
        if IconButton::new(icons::ARROW_LEFT, "Retour aux amis")
            .show(ui, pos2(head.left() + PAD + 8.0, middle), id.with("retour"))
            .clicked()
        {
            cx.asks.push(Ask::Thread(None));
        }
        widgets::avatar(ui, cx, pos2(head.left() + PAD + 46.0, middle), 34.0, &friend.profile, friend.online, PANEL);
        paint_line(ui, pos2(head.left() + PAD + 74.0, middle), &friend.profile.name, title(17.0), TEXT, head.width() - PAD * 2.0 - 100.0);
        let more = IconButton::new(icons::ELLIPSIS, "Options de la conversation").show(
            ui,
            pos2(head.right() - PAD - 12.0, middle),
            id.with("options"),
        );
        menu(Popup::menu(&more), |ui| friend_menu(ui, cx, friend, true));
        offline_note(ui, cx);

        let composer = self.composer.height(ui, area.width());
        let list = Rect::from_min_max(pos2(area.left(), ui.cursor().top()), pos2(area.right(), area.bottom() - composer));
        let thread = state.social.threads.get(&self.friend);
        self.messages(&mut child(ui, list, "messages"), cx, thread.map(AsRef::as_ref), &friend.profile.name);
        if self.composer.ui(ui, area.with_min_y(area.bottom() - composer), &self.friend) {
            // Hors ligne, le texte reste dans le champ : rien n'est perdu.
            if cx.state.social.status == unisson_core::LinkStatus::Online {
                let text = std::mem::take(&mut self.composer.draft).trim().to_owned();
                cx.social(ClientMessage::SendMessage { to: self.friend.clone(), body: MessageBody::Text { text } });
            } else {
                cx.send(Command::Notify("Tu es hors ligne. Ton message reste ici, prêt à partir.".to_owned()));
            }
        }
    }

    fn messages(&mut self, ui: &mut Ui, cx: &mut Cx, thread: Option<&Thread>, name: &str) {
        let Some(thread) = thread else { return };
        let mut scroll = ScrollArea::vertical().auto_shrink(false).stick_to_bottom(true).id_salt(&self.friend);
        if let Some(offset) = self.jump.take() {
            scroll = scroll.vertical_scroll_offset(offset);
        }
        let output = scroll.show(ui, |ui| {
            if thread.messages.is_empty() {
                if !thread.loading {
                    Frame::NONE.inner_margin(Margin::symmetric(18, 0)).show(ui, |ui| {
                        widgets::empty(
                            ui,
                            &format!("Dis bonjour à {name}"),
                            "Tu peux aussi lui envoyer un titre depuis le menu de n'importe quel morceau.",
                        );
                    });
                }
                return;
            }
            ui.add_space(10.0);
            let mut day = None;
            for (index, message) in thread.messages.iter().enumerate() {
                day_line(ui, &mut day, message.at);
                let last = thread
                    .messages
                    .get(index + 1)
                    .is_none_or(|next| next.from != message.from || next.at.saturating_sub(message.at) > 5 * 60_000);
                bubble(ui, cx, message, message.from == cx.state.social.my_id(), last);
            }
            ui.add_space(6.0);
        });

        // Des messages plus anciens sont arrivés en haut : la lecture ne doit pas bouger.
        let first = thread.messages.first().map_or(0, |message| message.id);
        let height = output.content_size.y;
        if let Some((known, before)) = self.seen
            && first < known
            && height > before
        {
            self.jump = Some(output.state.clamped_offset().y + height - before);
            ui.ctx().request_discard("historique ajouté en haut");
        }
        self.seen = Some((first, height));
        if output.state.clamped_offset().y < NEAR_TOP && thread.more && !thread.loading {
            cx.send(Command::LoadOlder(self.friend.clone()));
        }
    }
}

/// Le champ où l'on écrit, en bas d'une conversation.
#[derive(Default)]
pub struct Composer {
    pub draft: String,
    focused: bool,
}

impl Composer {
    pub fn height(&self, ui: &Ui, width: f32) -> f32 {
        let galley = ui.painter().layout(format!("{} ", self.draft), body(14.5), TEXT, width - PAD * 2.0 - 58.0);
        let row = 18.0;
        galley.size().y.clamp(row, row * COMPOSER_ROWS) + 20.0 + PAD + 8.0
    }

    /// Vrai quand l'utilisateur envoie. Le texte reste dans `draft` : à l'appelant de le prendre.
    pub fn ui(&mut self, ui: &mut Ui, rect: Rect, salt: &str) -> bool {
        let id = ui.scope_id().with(("message", salt));
        let field = Rect::from_min_max(rect.min + vec2(PAD, 8.0), rect.max - vec2(PAD, PAD));
        widgets::field_frame(ui, field, ui.memory(|memory| memory.has_focus(id)), 18);

        // Entrée envoie, Maj + Entrée va à la ligne.
        let entered = ui.memory(|memory| memory.has_focus(id)) && ui.input_mut(|input| take_enter(&mut input.events));
        let mut inner = child(ui, field.shrink2(vec2(14.0, 9.0)).with_max_x(field.right() - 42.0), "champ");
        ScrollArea::vertical().show(&mut inner, |ui| {
            let edit = TextEdit::multiline(&mut self.draft)
                .id(id)
                .frame(Frame::NONE)
                .font(body(14.5))
                .desired_rows(1)
                .desired_width(f32::INFINITY)
                .char_limit(limits::MESSAGE_CHARS)
                .return_key(KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter))
                .hint_text(RichText::new("Écrire un message").color(SOFT.gamma_multiply(0.75)));
            let response = ui.add(edit);
            response.widget_info(|| {
                let mut info = WidgetInfo::labeled(Role::TextInput, true, "Ton message");
                info.current_text_value = Some(self.draft.clone());
                info
            });
            if !self.focused {
                self.focused = true;
                response.request_focus();
            }
        });
        let ready = !self.draft.trim().is_empty();
        let send = IconButton::new(icons::SEND, "Envoyer").lit(ready, PEOPLE).enabled(ready).show(
            ui,
            pos2(field.right() - 22.0, field.bottom() - 19.0),
            id.with("envoyer"),
        );
        ready && (entered || send.clicked())
    }
}

fn take_enter(events: &mut Vec<Event>) -> bool {
    let before = events.len();
    events.retain(|event| !matches!(event, Event::Key { key: Key::Enter, pressed: true, modifiers, .. } if !modifiers.shift));
    events.len() != before
}

/// Ce que dit une bulle, en dehors de son contenu.
pub struct Balloon<'a> {
    pub salt: &'a str,
    pub mine: bool,
    /// Dernière d'une suite : elle a une pointe et l'heure.
    pub last: bool,
    pub at: u64,
    pub width: f32,
}

pub fn words(ui: &mut Ui, text: &str) {
    ui.add(Label::new(RichText::new(text).font(body(14.5)).line_height(Some(20.0))).wrap().selectable(true));
}

/// Largeur d'une bulle qui ne contient que du texte.
pub fn words_width(ui: &Ui, text: &str) -> f32 {
    let galley = ui.painter().layout(text.to_owned(), body(14.5), TEXT, bubble_room(ui) * 0.86 - BUBBLE.sum().x);
    galley.size().x.ceil() + BUBBLE.sum().x
}

pub fn bubble_room(ui: &Ui) -> f32 {
    ui.available_width() - PAD * 2.0
}

impl Balloon<'_> {
    pub fn show(self, ui: &mut Ui, content: impl FnOnce(&mut Ui)) {
        let Self { salt, mine, last, at, width } = self;
        let full = bubble_room(ui);
        let fill = if mine { mix(PANEL, PEOPLE, 0.24) } else { RAISED };
        let tail = if last { 5 } else { 16 };
        let corners =
            if mine { CornerRadius { se: tail, ..CornerRadius::same(16) } } else { CornerRadius { sw: tail, ..CornerRadius::same(16) } };

        let origin = ui.cursor().min + vec2(if mine { PAD + full - width } else { PAD }, 0.0);
        let mut inner =
            ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(origin, vec2(width, f32::INFINITY))).id_salt(salt));
        let shown = Frame::NONE.fill(fill).corner_radius(corners).inner_margin(BUBBLE).show(&mut inner, |ui| {
            ui.set_width(width - BUBBLE.sum().x);
            content(ui);
        });
        let rect = shown.response.rect;
        let clock = format::clock(at);
        if last {
            let (x, align) = if mine { (rect.right() - 2.0, Align2::RIGHT_CENTER) } else { (rect.left() + 2.0, Align2::LEFT_CENTER) };
            ui.painter().text(pos2(x, rect.bottom() + 12.0), align, &clock, body(11.5), SOFT);
        }
        shown.response.on_hover_text(clock);
        ui.allocate_space(vec2(full, rect.height() + if last { 30.0 } else { 3.0 }));
    }
}

fn bubble(ui: &mut Ui, cx: &mut Cx, message: &Message, mine: bool, last: bool) {
    let width = match &message.body {
        MessageBody::Text { text } => words_width(ui, text),
        MessageBody::Track { .. } => bubble_room(ui) * 0.92,
        MessageBody::JamInvite { .. } => bubble_room(ui).min(236.0),
    };
    Balloon { salt: &message.id.to_string(), mine, last, at: message.at, width }.show(ui, |ui| match &message.body {
        MessageBody::Text { text } => words(ui, text),
        MessageBody::Track { track } => shared_track(ui, cx, track),
        MessageBody::JamInvite { code } => invite(ui, cx, code, mine),
    });
}

/// La date, au milieu, quand elle change d'un message à l'autre.
pub fn day_line(ui: &mut Ui, day: &mut Option<chrono::NaiveDate>, at: u64) {
    let date = format::date_of(at);
    if date != *day {
        *day = date;
        let (_, rect) = ui.allocate_space(vec2(ui.available_width(), 34.0));
        let label = date.map_or_else(String::new, |date| format::day(date, format::today()));
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, label, strong(12.5), SOFT);
    }
}

fn shared_track(ui: &mut Ui, cx: &mut Cx, shared: &Shared) {
    let (id, rect) = ui.allocate_space(vec2(ui.available_width(), 46.0));
    let track = from_shared(shared);
    let middle = rect.center().y;
    let art = Rect::from_min_size(rect.min, vec2(46.0, 46.0));
    let play = ui.interact(art, id.with("lire"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    play.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("Lire {}", track.name)));
    widgets::paint_cover(ui, cx, art, track.image.as_deref(), Size::Small, 7.0);
    ui.painter().rect_filled(art, 7, egui::Color32::from_black_alpha(if play.hovered() { 140 } else { 80 }));
    widgets::paint_icon(ui, art.center(), icons::PLAY_FILLED, 17.0, TEXT);
    widgets::focus_ring(ui, &play, art, 7);
    let text = rect.width() - 46.0 - 12.0 - 32.0;
    paint_line(ui, pos2(art.right() + 12.0, middle - 9.5), &track.name, strong(14.0), TEXT, text);
    paint_line(ui, pos2(art.right() + 12.0, middle + 10.0), &shared.artists, body(13.0), SOFT, text);
    let more = IconButton::new(icons::ELLIPSIS, &format!("Options pour {}", track.name)).show(
        ui,
        pos2(rect.right() - 10.0, middle),
        id.with("options"),
    );
    menu(Popup::menu(&more), |ui| track_menu(ui, cx, &track));
    if play.clicked() {
        cx.send(Command::Play { tracks: Arc::from([track]), start: 0, context: None });
    }
}

fn invite(ui: &mut Ui, cx: &mut Cx, code: &str, mine: bool) {
    let inside = cx.state.social.jam.as_ref().is_some_and(|jam| jam.code == code);
    ui.horizontal(|ui| {
        let (_, rect) = ui.allocate_space(vec2(20.0, 22.0));
        widgets::paint_icon(ui, rect.center(), icons::HEADPHONES, 17.0, PEOPLE);
        ui.label(if mine { "Invitation à écouter ensemble" } else { "On écoute ensemble ?" });
    });
    if !mine {
        ui.add_space(8.0);
        if button_enabled(ui, if inside { "Tu y es" } else { "Rejoindre" }, Tone::Main, !inside).clicked() {
            cx.social(ClientMessage::JoinJam { code: code.to_owned() });
            cx.go(Route::Jam);
        }
    }
}
