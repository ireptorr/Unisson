//! Colonne de droite : les amis, ce qu'ils écoutent, et la conversation ouverte.

use std::sync::Arc;
use std::time::Duration;

use eframe::egui::{self, CursorIcon, Id, Popup, Rect, Role, ScrollArea, Sense, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use unisson_core::{ChatAsk, ChatTarget, Command, LinkStatus, Social, SpotifyJamStep, from_shared};
use unisson_protocol::{ClientMessage, Friend, MessageBody, Profile};

use crate::cx::{Ask, Cx};
use crate::dialogs::Dialog;
use crate::format::ago;
use crate::icons;
use crate::pages::Route;
use crate::spotify_people;
use crate::spotify_thread::ChatView;
use crate::theme::{ON_MUSIC, PANEL, PEOPLE, quick, RAISED, SOFT, TEXT, body, strong, title};
use crate::thread::ThreadView;
use crate::widgets::{self, IconButton, Tone, button, menu, menu_item, menu_separator, paint_line};

const ROW: f32 = 68.0;
pub const PAD: f32 = 16.0;
pub const HEAD: f32 = 58.0;

#[derive(Default)]
pub struct People {
    thread: Option<ThreadView>,
    chat: Option<ChatView>,
}

pub fn preview(body: &MessageBody) -> String {
    match body {
        MessageBody::Text { text } => text.replace('\n', " "),
        MessageBody::Track { track } => format!("A partagé « {} »", track.name),
        MessageBody::JamInvite { .. } => "Invitation à un jam".to_owned(),
    }
}

/// Dans un ordre stable : ceux qui écoutent, ceux qui sont là, puis les autres.
fn sorted(social: &Social) -> Vec<&Friend> {
    let rank = |friend: &Friend| {
        let listening = friend.activity.as_ref().is_some_and(|activity| activity.playing);
        (
            if listening { 0 } else { 2 - u8::from(friend.online) },
            std::cmp::Reverse(friend.activity.as_ref().map_or(0, |activity| activity.at)),
        )
    };
    let mut friends: Vec<&Friend> = social.friends.iter().collect();
    friends.sort_by(|a, b| rank(a).cmp(&rank(b)).then_with(|| a.profile.name.to_lowercase().cmp(&b.profile.name.to_lowercase())));
    friends
}

pub fn friend_menu(ui: &mut Ui, cx: &mut Cx, friend: &Friend, in_thread: bool) {
    let id = &friend.profile.id;
    if !in_thread && menu_item(ui, icons::MESSAGE_CIRCLE, "Écrire", false) {
        cx.asks.push(Ask::Thread(Some(id.clone())));
    }
    if cx.state.social.jam.is_some() && menu_item(ui, icons::HEADPHONES, "Inviter au jam", false) {
        cx.send(Command::InviteToJam(id.clone()));
    }
    if ui.min_rect().height() > 1.0 {
        menu_separator(ui);
    }
    if menu_item(ui, icons::TRASH_2, "Retirer des amis", true) {
        cx.open(Dialog::Confirm {
            title: format!("Retirer {} ?", friend.profile.name),
            text: "Vous ne verrez plus vos écoutes et ne pourrez plus vous écrire.",
            action: "Retirer",
            command: Command::Social(ClientMessage::RemoveFriend { user: id.clone() }),
        });
    }
}

impl People {
    pub fn open(&mut self, friend: Option<String>) {
        if self.thread.as_ref().map(ThreadView::friend) != friend.as_deref() {
            self.thread = friend.map(ThreadView::new);
        }
    }

    /// Montre une conversation de Spotify, ou revient à la liste.
    pub fn open_chat(&mut self, cx: &Cx, target: Option<ChatTarget>) {
        if self.chat.as_ref().map(ChatView::target) == target.as_ref() {
            return;
        }
        crate::spotify_thread::ask(cx, target.clone().map_or(ChatAsk::Close, ChatAsk::Show));
        self.chat = target.map(ChatView::new);
    }

    pub fn is_open(&self) -> bool {
        self.thread.is_some() || self.chat.is_some()
    }

    /// Ami dont la conversation est affichée.
    pub fn reading(&self) -> Option<&str> {
        self.thread.as_ref().map(ThreadView::friend)
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let area = ui.max_rect();
        ui.painter().rect_filled(area, 0, PANEL);
        let state = Arc::clone(&cx.state);
        let social = &state.social;
        let reachable = matches!(social.status, LinkStatus::Online | LinkStatus::Connecting);
        if state.spotify_jam.step == SpotifyJamStep::Off || state.spotify_jam.step == SpotifyJamStep::LoggedOut {
            self.chat = None;
        }
        if let Some(chat) = &mut self.chat {
            chat.ui(ui, cx);
        } else if !cx.codes() {
            head(ui, cx, false);
            ui.ctx().request_repaint_after(Duration::from_secs(20));
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                spotify_people::list(ui, cx);
            });
        } else if state.session.server.is_none() {
            head(ui, cx, false);
            spotify_people::list(ui, cx);
            missing(ui, cx);
        } else if social.me.is_some() && reachable {
            // Un ami retiré emporte sa conversation.
            if self.thread.as_ref().is_some_and(|thread| social.friend(thread.friend()).is_none()) {
                self.thread = None;
            }
            match &mut self.thread {
                Some(thread) => thread.ui(ui, cx),
                None => friends(ui, cx, social),
            }
        } else {
            head(ui, cx, false);
            spotify_people::list(ui, cx);
            let (title, text) = trouble(social.status);
            message(ui, title, text);
        }
    }
}

fn trouble(status: LinkStatus) -> (&'static str, &'static str) {
    match status {
        LinkStatus::Refused => {
            ("Connexion refusée", "Le serveur n'a pas reconnu ton compte Spotify. Déconnecte-toi puis reconnecte-toi dans les réglages.")
        }
        LinkStatus::Outdated => ("Mise à jour nécessaire", "Cette version d'Unisson est trop ancienne pour ce serveur."),
        _ => ("Connexion aux amis", "Le serveur ne répond pas encore. Nouvel essai en cours."),
    }
}

/// Pas de serveur : l'utilisateur a supprimé son compte, ou cette version n'en connaît aucun.
fn missing(ui: &mut Ui, cx: &mut Cx) {
    if cx.state.session.friends_off {
        message(ui, "Tu as supprimé ton compte d'amis", "Tu peux en recréer un quand tu veux. Il repart de zéro.");
        if ui.vertical_centered(|ui| button(ui, "Retrouver des amis", Tone::Main).clicked()).inner {
            cx.send(Command::EnableFriends);
        }
        return;
    }
    message(ui, "Aucun serveur d'amis", "Cette version d'Unisson n'en contient pas. Tu peux en indiquer un dans les réglages avancés.");
    if ui.vertical_centered(|ui| button(ui, "Ouvrir les réglages", Tone::Main).clicked()).inner {
        cx.go(Route::Settings);
    }
}

/// La même explication, pour une page qui a besoin des amis.
pub fn unreachable(ui: &mut Ui, cx: &mut Cx) {
    if cx.state.session.server.is_none() {
        missing(ui, cx);
    } else {
        let (title, text) = trouble(cx.state.social.status);
        message(ui, title, text);
    }
}

fn message(ui: &mut Ui, title: &str, text: &str) {
    ui.scope(|ui| {
        ui.set_max_width(ui.available_width());
        egui::Frame::NONE.inner_margin(egui::Margin::symmetric(18, 0)).show(ui, |ui| widgets::empty(ui, title, text));
    });
}

fn head(ui: &mut Ui, cx: &mut Cx, add: bool) {
    let (_, rect) = ui.allocate_space(vec2(ui.available_width(), HEAD));
    paint_line(ui, pos2(rect.left() + PAD + 4.0, rect.center().y), "Amis", title(20.0), TEXT, 120.0);
    if add
        && IconButton::new(icons::USER_PLUS, "Ajouter un ami")
            .show(ui, pos2(rect.right() - PAD - 12.0, rect.center().y), ui.scope_id().with("ajouter"))
            .clicked()
    {
        cx.open(Dialog::AddFriend(String::new()));
    }
}

pub fn section(ui: &mut Ui, text: &str) {
    let (_, rect) = ui.allocate_space(vec2(ui.available_width(), 34.0));
    paint_line(ui, pos2(rect.left() + PAD + 4.0, rect.center().y + 4.0), text, strong(13.0), SOFT, rect.width());
}

/// Bandeau discret au-dessus de la liste pendant une coupure.
pub fn offline_note(ui: &mut Ui, cx: &Cx) {
    if cx.state.social.status == LinkStatus::Connecting {
        let (_, rect) = ui.allocate_space(vec2(ui.available_width(), 26.0));
        paint_line(ui, pos2(rect.left() + PAD + 4.0, rect.center().y), "Hors ligne, reconnexion…", body(13.0), SOFT, rect.width());
    }
}

fn friends(ui: &mut Ui, cx: &mut Cx, social: &Social) {
    ui.spacing_mut().item_spacing.y = 0.0;
    head(ui, cx, true);
    offline_note(ui, cx);
    // « Il y a 3 min » doit avancer même quand rien ne bouge.
    ui.ctx().request_repaint_after(Duration::from_secs(20));
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        if !social.incoming.is_empty() {
            section(ui, "Demandes reçues");
            for person in &social.incoming {
                request(ui, cx, person, true);
            }
            ui.add_space(8.0);
        }
        let alone = spotify_people::list(ui, cx);
        if !social.friends.is_empty() && !alone {
            section(ui, "Sur Unisson");
        }
        if social.friends.is_empty() && alone {
            message(ui, "Personne pour l'instant", "Partage ton code pour voir ce que tes amis écoutent, leur écrire et lancer un jam.");
            ui.vertical_centered(|ui| {
                if widgets::code(ui, &social.friend_code, "Copier ton code d'ami").clicked() {
                    cx.copy(ui.ctx(), &social.friend_code, "Ton code est copié. Envoie-le à un ami.");
                }
                ui.add_space(10.0);
                if button(ui, "Ajouter un ami", Tone::Main).clicked() {
                    cx.open(Dialog::AddFriend(String::new()));
                }
            });
        }
        let friends = sorted(social);
        let id = ui.scope_id().with("ami");
        widgets::visible_rows(ui, friends.len(), ROW, |ui, index, rect| {
            friend_row(ui, cx, rect, id.with(&friends[index].profile.id), friends[index])
        });
        if !social.outgoing.is_empty() {
            section(ui, "En attente de réponse");
            for person in &social.outgoing {
                request(ui, cx, person, false);
            }
        }
        ui.add_space(PAD);
    });
}

fn request(ui: &mut Ui, cx: &mut Cx, person: &Profile, incoming: bool) {
    let (id, rect) = ui.allocate_space(vec2(ui.available_width(), 50.0));
    let middle = rect.center().y;
    widgets::avatar(ui, cx, pos2(rect.left() + PAD + 20.0, middle), 34.0, person, false, PANEL);
    let right = rect.right() - PAD - 12.0;
    paint_line(
        ui,
        pos2(rect.left() + PAD + 48.0, middle),
        &person.name,
        strong(14.5),
        TEXT,
        right - rect.left() - PAD - 48.0 - if incoming { 58.0 } else { 24.0 },
    );
    let label = if incoming { format!("Refuser {}", person.name) } else { format!("Annuler la demande à {}", person.name) };
    if IconButton::new(icons::X, &label).show(ui, pos2(right, middle), id.with("non")).clicked() {
        cx.social(ClientMessage::RemoveFriend { user: person.id.clone() });
    }
    if incoming
        && IconButton::new(icons::CHECK, &format!("Accepter {}", person.name))
            .lit(true, PEOPLE)
            .show(ui, pos2(right - 36.0, middle), id.with("oui"))
            .clicked()
    {
        cx.social(ClientMessage::AcceptFriend { user: person.id.clone() });
    }
}

fn friend_row(ui: &mut Ui, cx: &mut Cx, rect: Rect, id: Id, friend: &Friend) {
    let person = &friend.profile;
    let state = Arc::clone(&cx.state);
    let conversation = state.social.conversations.get(&person.id);
    let unread = conversation.map_or(0, |conversation| conversation.unread);
    let spoken = if unread > 0 { format!("Écrire à {}, {unread} non lus", person.name) } else { format!("Écrire à {}", person.name) };

    let frame = rect.shrink2(vec2(8.0, 2.0));
    let open = ui.interact(frame, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    open.widget_info(|| WidgetInfo::labeled(Role::Button, true, &spoken));
    let inside = open.contains_pointer();
    let hover = ui.ctx().animate_bool_with_time(id.with("survol"), inside, quick());
    let behind = crate::theme::mix(PANEL, RAISED, hover * 0.8);
    if hover > 0.0 {
        ui.painter().rect_filled(frame, 12, behind);
    }
    widgets::focus_ring(ui, &open, frame, 12);

    let middle = rect.center().y;
    let listening = friend.activity.as_ref().filter(|activity| activity.playing);
    let face = pos2(rect.left() + PAD + 22.0, middle);
    if listening.is_some() {
        ui.painter().circle_stroke(face, 23.0, egui::Stroke::new(2.0, PEOPLE));
    }
    widgets::avatar(ui, cx, face, 40.0, person, friend.online && listening.is_none(), behind);

    let left = rect.left() + PAD + 54.0;
    let right = rect.right() - PAD;
    let buttons = inside || open.has_focus();
    let width = right - left - if buttons { 66.0 } else { 0.0 };
    let when = match &friend.activity {
        Some(_) if friend.in_jam => "Dans un jam".to_owned(),
        Some(activity) if !activity.playing => ago(activity.at, state.social.server_now()),
        _ => String::new(),
    };
    let badge = if unread > 0 && !buttons { 28.0 } else { 0.0 };
    let name_width = paint_line(ui, pos2(left, middle - 10.0), &person.name, strong(14.5), TEXT, width - badge);
    if !when.is_empty() && badge == 0.0 && !buttons {
        paint_line(
            ui,
            pos2(left + name_width + 8.0, middle - 9.5),
            &when,
            body(12.5),
            if friend.in_jam { PEOPLE } else { SOFT },
            width - name_width - 8.0,
        );
    }
    if badge > 0.0 {
        let text = if unread > 9 { "9+".to_owned() } else { unread.to_string() };
        let pill = Rect::from_center_size(pos2(right - 11.0, middle - 10.0), vec2(if unread > 9 { 28.0 } else { 20.0 }, 20.0));
        ui.painter().rect_filled(pill, 10, PEOPLE);
        ui.painter().text(pill.center(), egui::Align2::CENTER_CENTER, text, strong(12.0), ON_MUSIC);
    }
    let below = pos2(left, middle + 11.0);
    if let Some(conversation) = conversation.filter(|_| unread > 0) {
        paint_line(ui, below, &preview(&conversation.last.body), strong(13.0), TEXT, width);
    } else if let Some(activity) = &friend.activity {
        let mut start = below;
        if activity.playing {
            widgets::bars(ui, pos2(below.x + 6.0, below.y), PEOPLE);
            start.x += 19.0;
        }
        let words = format!("{} · {}", activity.track.name, activity.track.artists);
        paint_line(ui, start, &words, body(13.0), if activity.playing { TEXT } else { SOFT }, width - (start.x - below.x));
    } else {
        paint_line(ui, below, if friend.online { "En ligne" } else { "Hors ligne" }, body(13.0), SOFT, width);
    }

    if buttons {
        if let Some(activity) = &friend.activity {
            let label = format!("Lire {}", activity.track.name);
            if IconButton::new(icons::PLAY_FILLED, &label).size(15.0).show(ui, pos2(right - 46.0, middle), id.with("lire")).clicked() {
                cx.send(Command::Play { tracks: Arc::from([from_shared(&activity.track)]), start: 0, context: None });
            }
        }
        let more = IconButton::new(icons::ELLIPSIS, &format!("Options pour {}", person.name)).show(
            ui,
            pos2(right - 12.0, middle),
            id.with("options"),
        );
        menu(Popup::menu(&more), |ui| friend_menu(ui, cx, friend, false));
    }
    menu(Popup::context_menu(&open), |ui| friend_menu(ui, cx, friend, false));
    if open.clicked() {
        cx.asks.push(Ask::Thread(Some(person.id.clone())));
    }
}

/// Zone de contenu sous l'en-tête, pour la conversation.
pub fn child(ui: &mut Ui, rect: Rect, salt: &str) -> Ui {
    ui.new_child(UiBuilder::new().max_rect(rect).id_salt(salt))
}
