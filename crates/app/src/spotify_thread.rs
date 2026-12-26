//! Une conversation de la messagerie de Spotify.

use eframe::egui::{Align2, CursorIcon, Frame, Margin, Rect, Role, ScrollArea, Sense, Ui, WidgetInfo, pos2, vec2};
use unisson_core::{ChatAsk, ChatBody, ChatMessage, ChatRequest, ChatTarget, Command, OpenChat, SpotifyChat, SpotifyChats, SpotifyJamAsk};
use unisson_protocol::Profile;

use crate::cx::{Ask, Cx};
use crate::icons;
use crate::pages::Route;
use crate::people::{HEAD, PAD, child};
use crate::theme::{PANEL, PEOPLE, SOFT, TEXT, body, strong, title};
use crate::thread::{Balloon, Composer, bubble_room, day_line, words, words_width};
use crate::widgets::{self, IconButton, Tone, button, paint_line};

pub struct ChatView {
    target: ChatTarget,
    composer: Composer,
    /// Dernier message dont la lecture a été signalée, et dernier échec déjà remis dans le champ.
    told: Option<String>,
    restored: u64,
}

pub fn ask(cx: &Cx, ask: ChatAsk) {
    cx.send(Command::SpotifyJam(SpotifyJamAsk::Chat(ask)));
}

impl ChatView {
    pub fn new(target: ChatTarget) -> Self {
        Self { target, composer: Composer::default(), told: None, restored: 0 }
    }

    pub fn target(&self) -> &ChatTarget {
        &self.target
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let state = std::sync::Arc::clone(&cx.state);
        let open = state.spotify_jam.chat.as_ref().filter(|open| open.target == self.target);
        let known = match (&state.spotify_jam.chats, open.and_then(|open| open.id.as_ref())) {
            (SpotifyChats::Known(chats), Some(id)) => chats.iter().find(|chat| chat.id == *id),
            _ => None,
        };
        let area = ui.max_rect();
        ui.spacing_mut().item_spacing.y = 0.0;
        self.head(ui, cx, open, known);
        let Some(open) = open else { return };

        if let Some((number, text)) = &open.unsent
            && *number > self.restored
        {
            self.restored = *number;
            // Ce qui a été écrit depuis passe après.
            let since = std::mem::take(&mut self.composer.draft);
            self.composer.draft = if since.is_empty() { text.clone() } else { format!("{text}\n{since}") };
        }
        self.tell_seen(ui, cx, open, known);

        let asked = known.filter(|chat| chat.request == ChatRequest::Received);
        let foot = if asked.is_some() { 118.0 } else { self.composer.height(ui, area.width()) };
        let list = Rect::from_min_max(pos2(area.left(), ui.cursor().top()), pos2(area.right(), area.bottom() - foot));
        messages(&mut child(ui, list, "messages"), cx, open);
        let foot = area.with_min_y(area.bottom() - foot);
        if let Some(chat) = asked {
            answer(&mut child(ui, foot.shrink2(vec2(PAD, 8.0)), "demande"), cx, chat);
        } else if self.composer.ui(ui, foot, &open.name) {
            let text = std::mem::take(&mut self.composer.draft).trim().to_owned();
            ask(cx, ChatAsk::Say(text));
        }
    }

    fn head(&self, ui: &mut Ui, cx: &mut Cx, open: Option<&OpenChat>, known: Option<&SpotifyChat>) {
        let (id, head) = ui.allocate_space(vec2(ui.available_width(), HEAD));
        let middle = head.center().y;
        if IconButton::new(icons::ARROW_LEFT, "Retour aux amis")
            .show(ui, pos2(head.left() + PAD + 8.0, middle), id.with("retour"))
            .clicked()
        {
            cx.asks.push(Ask::Chat(None));
        }
        let Some(open) = open else { return };
        let user = known.and_then(|chat| chat.user.clone()).or_else(|| match &self.target {
            ChatTarget::Person(user) => Some(user.clone()),
            ChatTarget::Chat(_) => None,
        });
        let person = Profile { id: user.clone().unwrap_or_default(), name: open.name.clone(), image: open.image.clone() };
        widgets::avatar(ui, cx, pos2(head.left() + PAD + 46.0, middle), 34.0, &person, false, PANEL);
        paint_line(ui, pos2(head.left() + PAD + 74.0, middle), &open.name, title(17.0), TEXT, head.width() - PAD * 2.0 - 100.0);
        if let Some(user) = user
            && IconButton::new(icons::USER_ROUND, "Voir son profil")
                .show(ui, pos2(head.right() - PAD - 12.0, middle), id.with("profil"))
                .clicked()
        {
            cx.go(Route::Person(user));
        }
    }

    /// Un message n'est lu que si la fenêtre est vraiment regardée.
    fn tell_seen(&mut self, ui: &Ui, cx: &Cx, open: &OpenChat, known: Option<&SpotifyChat>) {
        let newest = open.messages.as_ref().and_then(|messages| messages.last()).map(|message| &message.id);
        if known.is_some_and(|chat| chat.unread && chat.request != ChatRequest::Received)
            && newest.is_some()
            && self.told.as_ref() != newest
            && ui.input(|input| input.focused)
        {
            self.told = newest.cloned();
            ask(cx, ChatAsk::Seen);
        }
    }
}

fn answer(ui: &mut Ui, cx: &Cx, chat: &SpotifyChat) {
    ui.add(eframe::egui::Label::new(widgets::prose(&format!("{} veut t'écrire.", chat.name)).color(SOFT)).wrap());
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        for (label, tone, accept) in [("Accepter", Tone::Main, true), ("Refuser", Tone::Quiet, false)] {
            if button(ui, label, tone).clicked() {
                ask(cx, ChatAsk::Answer { chat: chat.id.clone(), accept });
            }
        }
    });
}

fn messages(ui: &mut Ui, cx: &mut Cx, open: &OpenChat) {
    let note = |ui: &mut Ui, title: &str, text: &str| {
        Frame::NONE.inner_margin(Margin::symmetric(18, 0)).show(ui, |ui| widgets::empty(ui, title, text));
    };
    let Some(list) = &open.messages else {
        if open.failed {
            note(ui, "Conversation illisible", "Spotify n'a pas donné les messages. Nouvel essai dans un instant.");
        }
        return;
    };
    ScrollArea::vertical().auto_shrink(false).stick_to_bottom(true).id_salt(&open.name).show(ui, |ui| {
        if list.is_empty() {
            return note(ui, &format!("Dis bonjour à {}", open.name), "Ton message arrivera dans son appli Spotify.");
        }
        ui.add_space(10.0);
        let mut day = None;
        let mut before: Option<&ChatMessage> = None;
        for (index, message) in list.iter().enumerate() {
            day_line(ui, &mut day, message.at);
            let follows = |next: &ChatMessage| next.author == message.author && next.at.saturating_sub(message.at) <= 5 * 60_000;
            let last = !list.get(index + 1).is_some_and(follows);
            // À plusieurs, on dit qui parle.
            let first = before.is_none_or(|before| before.author != message.author);
            if matches!(open.target, ChatTarget::Chat(_)) && !message.mine && first && message.author != open.name {
                let (_, rect) = ui.allocate_space(vec2(ui.available_width(), 20.0));
                paint_line(ui, pos2(rect.left() + PAD + 2.0, rect.center().y), &message.author, strong(12.5), SOFT, rect.width());
            }
            bubble(ui, cx, message, last);
            before = Some(message);
        }
        ui.add_space(6.0);
    });
}

fn bubble(ui: &mut Ui, cx: &mut Cx, message: &ChatMessage, last: bool) {
    const ELSEWHERE: &str = "À voir dans l'appli Spotify";
    const DELETED: &str = "Message supprimé";
    let width = match &message.body {
        ChatBody::Text(text) => words_width(ui, text),
        ChatBody::Share { .. } => bubble_room(ui) * 0.92,
        ChatBody::Elsewhere => words_width(ui, ELSEWHERE),
        ChatBody::Deleted => words_width(ui, DELETED),
    };
    Balloon { salt: &message.id, mine: message.mine, last, at: message.at, width }.show(ui, |ui| match &message.body {
        ChatBody::Text(text) => words(ui, text),
        ChatBody::Share { uri, name, detail } => share(ui, cx, uri, name, detail),
        ChatBody::Elsewhere => {
            ui.colored_label(SOFT, ELSEWHERE);
        }
        ChatBody::Deleted => {
            ui.colored_label(SOFT, DELETED);
        }
    });
    if !message.reactions.is_empty() {
        let (_, rect) = ui.allocate_space(vec2(ui.available_width(), 22.0));
        let (x, align) = if message.mine { (rect.right() - PAD, Align2::RIGHT_CENTER) } else { (rect.left() + PAD, Align2::LEFT_CENTER) };
        ui.painter().text(pos2(x, rect.center().y - 2.0), align, message.reactions.join(" "), body(14.0), TEXT);
    }
}

/// Ce que désigne une adresse partagée : son genre, et la page où elle mène.
fn kind(uri: &str) -> (&'static str, Option<Route>) {
    let mut parts = uri.split(':').skip(1);
    let (kind, id) = (parts.next().unwrap_or_default(), parts.next().unwrap_or_default().to_owned());
    match kind {
        "track" => ("Titre", None),
        "episode" => ("Épisode", None),
        "album" => ("Album", Some(Route::Album(id))),
        "playlist" => ("Playlist", Some(Route::Playlist(id))),
        "artist" => ("Artiste", Some(Route::Artist(id))),
        "show" => ("Podcast", Some(Route::Show(id))),
        "user" => ("Profil", Some(Route::Person(id))),
        _ => ("Partage", None),
    }
}

fn share(ui: &mut Ui, cx: &mut Cx, uri: &str, name: &str, detail: &str) {
    let (id, rect) = ui.allocate_space(vec2(ui.available_width(), 42.0));
    let (kind, route) = kind(uri);
    let playable = matches!(kind, "Titre" | "Épisode");
    let title = if name.is_empty() { format!("{kind} partagé") } else { name.to_owned() };
    let spoken = if playable { format!("Lire {title}") } else { format!("Ouvrir : {title}") };
    let enabled = playable || route.is_some();
    let area = ui.interact(rect, id.with("partage"), if enabled { Sense::click() } else { Sense::hover() });
    area.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, &spoken));
    let middle = rect.center().y;
    let icon = if playable { icons::PLAY_FILLED } else { icons::LINK };
    widgets::paint_icon(ui, pos2(rect.left() + 14.0, middle), icon, 18.0, PEOPLE);
    let (left, width) = (rect.left() + 38.0, rect.width() - 38.0);
    paint_line(ui, pos2(left, middle - 9.5), &title, strong(14.0), TEXT, width);
    paint_line(ui, pos2(left, middle + 10.0), if detail.is_empty() { kind } else { detail }, body(13.0), SOFT, width);
    widgets::focus_ring(ui, &area, rect, 7);
    if enabled && area.on_hover_cursor(CursorIcon::PointingHand).clicked() {
        match route {
            Some(route) => cx.go(route),
            None => cx.send(Command::PlayUri(uri.to_owned())),
        }
    }
}
