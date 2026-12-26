//! Boîtes de choix, une à la fois.

use std::sync::Arc;

use eframe::egui::{self, Id, Modal, Rect, RichText, Role, ScrollArea, Sense, Ui, WidgetInfo, pos2, vec2};
use unisson_core::model::{Card, Playlist, PlaylistEdit, Track};
use unisson_core::{ChatAsk, ChatRequest, ChatTarget, Command, Remote, SpotifyChats, SpotifyFriends};
use unisson_protocol::{ClientMessage, Profile};

use crate::cover::CoverPicker;
use crate::cx::Cx;
use crate::pictures::Size;
use crate::theme::{LINE, RAISED, SOFT, TEXT, body, strong, title};
use crate::widgets::{self, Tone, button, button_enabled, checkbox, loaded, paint_line, text_field};

const WIDTH: f32 = 380.0;
const ROW: f32 = 52.0;

pub enum Dialog {
    AddFriend(String),
    PickPlaylist {
        tracks: Arc<[Track]>,
        name: String,
        playlists: Remote<Vec<Card>>,
    },
    NewPlaylist(String),
    EditPlaylist(Box<Editing>),
    Shortcuts,
    PickFriend(Purpose),
    /// À qui envoyer un titre, dans la messagerie de Spotify.
    SendOnSpotify(Track),
    Confirm {
        title: String,
        text: &'static str,
        action: &'static str,
        command: Command,
    },
}

/// Playlist en cours de modification.
pub struct Editing {
    playlist: Playlist,
    name: String,
    description: String,
    public: bool,
    collaborative: bool,
    cover: CoverPicker,
}

pub enum Purpose {
    Share(Track),
    Jam,
}

/// Un code se dicte et se recopie : la casse et les espaces ne comptent pas.
pub fn clean_code(text: &str) -> String {
    text.chars().filter(char::is_ascii_alphanumeric).map(|letter| letter.to_ascii_uppercase()).collect()
}

/// Champ de code avec son bouton. Rend le code une fois validé.
pub fn code_form(ui: &mut Ui, text: &mut String, label: &str, action: &str) -> Option<String> {
    widgets::bar(ui, |ui| {
        let (_, entered) = text_field(ui, text, label, "ABCD2345", 190.0);
        let code = clean_code(text);
        let ready = !code.is_empty();
        ((button_enabled(ui, action, Tone::Main, ready).clicked() || entered) && ready).then_some(code)
    })
}

impl Dialog {
    pub fn pick_playlist(cx: &Cx, tracks: Arc<[Track]>) -> Self {
        Self::PickPlaylist { tracks, name: String::new(), playlists: cx.core.fetch(|api| async move { api.editable_playlists().await }) }
    }

    pub fn edit_playlist(playlist: &Playlist) -> Self {
        Self::EditPlaylist(Box::new(Editing {
            name: playlist.card.name.clone(),
            description: playlist.description.clone(),
            public: playlist.public,
            collaborative: playlist.collaborative,
            playlist: playlist.clone(),
            cover: CoverPicker::default(),
        }))
    }

    pub fn forget_playlist(card: &Card, command: Command) -> Self {
        Self::Confirm {
            title: format!("Retirer « {} » ?", card.name),
            text: "Si c'est ta playlist, elle est supprimée. Spotify permet de la récupérer pendant 90 jours, depuis la page de ton compte.",
            action: "Retirer",
            command,
        }
    }

    fn title(&self) -> &str {
        match self {
            Self::AddFriend(_) => "Ajouter un ami",
            Self::PickPlaylist { .. } => "Ajouter à une playlist",
            Self::NewPlaylist(_) => "Nouvelle playlist",
            Self::EditPlaylist(_) => "Modifier la playlist",
            Self::Shortcuts => "Raccourcis clavier",
            Self::SendOnSpotify(_) => "Envoyer sur Spotify",
            Self::PickFriend(Purpose::Share(_)) => "Envoyer à un ami",
            Self::PickFriend(Purpose::Jam) => "Inviter au jam",
            Self::Confirm { title, .. } => title,
        }
    }

    /// Vrai quand la boîte doit se fermer.
    pub fn show(&mut self, ctx: &egui::Context, cx: &mut Cx) -> bool {
        let frame = egui::Frame::window(&ctx.global_style()).inner_margin(24);
        let modal = Modal::new(Id::unique("boite")).frame(frame).backdrop_color(egui::Color32::from_black_alpha(140));
        let response = modal.show(ctx, |ui| {
            ui.set_width(WIDTH);
            ui.label(RichText::new(self.title()).font(title(20.0)));
            ui.add_space(4.0);
            self.content(ui, cx)
        });
        response.inner || response.should_close()
    }

    fn content(&mut self, ui: &mut Ui, cx: &mut Cx) -> bool {
        match self {
            Self::AddFriend(text) => {
                ui.label(RichText::new("Entre le code de ton ami. Il devra accepter ta demande.").color(SOFT));
                ui.add_space(6.0);
                let code = code_form(ui, text, "Code de ton ami", "Ajouter");
                ui.add_space(10.0);
                ui.label(RichText::new("Ton code, à lui envoyer").color(SOFT));
                if widgets::code(ui, &cx.state.social.friend_code, "Copier ton code d'ami").clicked() {
                    cx.copy(ui.ctx(), &cx.state.social.friend_code, "Ton code est copié. Envoie-le à un ami.");
                }
                let sent = code.is_some();
                if let Some(code) = code {
                    cx.social(ClientMessage::AddFriend { code });
                }
                sent
            }
            Self::NewPlaylist(name) => {
                let mut done = false;
                widgets::bar(ui, |ui| {
                    let (field, entered) = text_field(ui, name, "Nom de la playlist", "Ma playlist", 270.0);
                    if name.is_empty() && !field.has_focus() {
                        field.request_focus();
                    }
                    let ready = !name.trim().is_empty();
                    if (button_enabled(ui, "Créer", Tone::Main, ready).clicked() || entered) && ready {
                        cx.send(Command::CreatePlaylist { name: name.clone(), tracks: Arc::from([]) });
                        done = true;
                    }
                });
                done
            }
            Self::EditPlaylist(editing) => editing.ui(ui, cx),
            Self::Shortcuts => {
                shortcuts(ui);
                ui.add_space(8.0);
                button(ui, "Fermer", Tone::Quiet).clicked()
            }
            Self::PickPlaylist { tracks, name, playlists } => {
                let mut done = false;
                widgets::bar(ui, |ui| {
                    let (_, entered) = text_field(ui, name, "Nom de la nouvelle playlist", "Nouvelle playlist", 260.0);
                    let ready = !name.trim().is_empty();
                    if (button_enabled(ui, "Créer", Tone::Main, ready).clicked() || entered) && ready {
                        cx.send(Command::CreatePlaylist { name: name.clone(), tracks: Arc::clone(tracks) });
                        done = true;
                    }
                });
                ui.add_space(6.0);
                let retry = loaded(ui, playlists, |ui, playlists| {
                    if let Some(index) = pick(ui, playlists.len(), |ui, index, rect| {
                        let playlist = &playlists[index];
                        let art = Rect::from_center_size(pos2(rect.left() + 26.0, rect.center().y), vec2(38.0, 38.0));
                        widgets::cover(ui, cx, art, playlist.image.as_deref(), Size::Small, 6.0);
                        playlist.name.clone()
                    }) {
                        let playlist = &playlists[index];
                        cx.send(Command::AddToPlaylist {
                            playlist: playlist.id.clone(),
                            playlist_name: playlist.name.clone(),
                            tracks: Arc::clone(tracks),
                        });
                        done = true;
                    }
                });
                if retry {
                    *self = Self::pick_playlist(cx, Arc::clone(tracks));
                }
                done
            }
            Self::PickFriend(purpose) => {
                let state = std::sync::Arc::clone(&cx.state);
                let friends = &state.social.friends;
                if friends.is_empty() {
                    widgets::empty(ui, "Pas encore d'amis", "Ajoute quelqu'un avec son code, dans la colonne de droite.");
                    return false;
                }
                let picked = pick(ui, friends.len(), |ui, index, rect| {
                    let friend = &friends[index];
                    widgets::avatar(ui, cx, pos2(rect.left() + 26.0, rect.center().y), 36.0, &friend.profile, friend.online, RAISED);
                    friend.profile.name.clone()
                });
                let Some(index) = picked else { return false };
                let friend = friends[index].profile.id.clone();
                cx.send(match purpose {
                    Purpose::Share(track) => Command::ShareTrack { friend, track: track.clone() },
                    Purpose::Jam => Command::InviteToJam(friend),
                });
                true
            }
            Self::SendOnSpotify(track) => {
                let people = spotify_recipients(cx);
                if people.is_empty() {
                    widgets::empty(
                        ui,
                        "Personne à qui l'envoyer",
                        "Tes conversations et les gens que tu suis sur Spotify apparaîtront ici.",
                    );
                    return false;
                }
                let picked = pick(ui, people.len(), |ui, index, rect| {
                    let (_, person) = &people[index];
                    widgets::avatar(ui, cx, pos2(rect.left() + 26.0, rect.center().y), 36.0, person, false, RAISED);
                    person.name.clone()
                });
                let Some(index) = picked else { return false };
                crate::spotify_thread::ask(cx, ChatAsk::Share { to: people[index].0.clone(), uri: track.uri.clone() });
                true
            }
            Self::Confirm { text, action, command, .. } => {
                ui.add(egui::Label::new(widgets::prose(text).color(SOFT)).wrap());
                ui.add_space(12.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                    let confirmed = button(ui, action, Tone::Danger).clicked();
                    if confirmed {
                        cx.send(command.clone());
                    }
                    button(ui, "Annuler", Tone::Quiet).clicked() || confirmed
                })
                .inner
            }
        }
    }
}

/// Les conversations ouvertes, puis les gens suivis avec qui il n'y en a pas encore.
fn spotify_recipients(cx: &Cx) -> Vec<(ChatTarget, Profile)> {
    let jam = &cx.state.spotify_jam;
    let mut people = Vec::new();
    if let SpotifyChats::Known(chats) = &jam.chats {
        for chat in chats.iter().filter(|chat| chat.request != ChatRequest::Received) {
            let person = Profile { id: chat.user.clone().unwrap_or_default(), name: chat.name.clone(), image: chat.image.clone() };
            people.push((ChatTarget::Chat(chat.id.clone()), person));
        }
    }
    if let SpotifyFriends::Known(friends) = &jam.friends {
        for friend in friends {
            if !people.iter().any(|(_, person)| person.id == friend.id) {
                let person = Profile { id: friend.id.clone(), name: friend.name.clone(), image: friend.image.clone() };
                people.push((ChatTarget::Person(friend.id.clone()), person));
            }
        }
    }
    people
}

impl Editing {
    fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) -> bool {
        let id = self.playlist.card.id.clone();
        ui.horizontal(|ui| {
            let (_, art) = ui.allocate_space(vec2(112.0, 112.0));
            widgets::cover(ui, cx, art, self.playlist.card.image.as_deref(), Size::Medium, 10.0);
            ui.vertical(|ui| {
                ui.add_space(6.0);
                if let Some(jpeg) = self.cover.ui(ui) {
                    cx.send(Command::SetPlaylistCover { playlist: id.clone(), jpeg });
                }
            });
        });
        ui.add_space(8.0);
        text_field(ui, &mut self.name, "Nom", "Nom de la playlist", WIDTH);
        text_field(ui, &mut self.description, "Description", "Description, si tu veux", WIDTH);
        ui.add_space(4.0);
        // Spotify n'accepte de collaborateurs que sur une playlist privée.
        if checkbox(ui, self.public, "Visible sur ton profil") {
            self.public = !self.public;
            self.collaborative &= !self.public;
        }
        if checkbox(ui, self.collaborative, "Tes amis peuvent y ajouter des titres") {
            self.collaborative = !self.collaborative;
            self.public &= !self.collaborative;
        }
        ui.add_space(10.0);
        let ready = !self.name.trim().is_empty();
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
            let saved = button_enabled(ui, "Enregistrer", Tone::Main, ready).clicked() && ready;
            if saved {
                let old = &self.playlist;
                let edit = PlaylistEdit {
                    name: (self.name != old.card.name).then(|| self.name.clone()),
                    description: (self.description != old.description).then(|| self.description.clone()),
                    public: (self.public != old.public).then_some(self.public),
                    collaborative: (self.collaborative != old.collaborative).then_some(self.collaborative),
                };
                if edit != PlaylistEdit::default() {
                    cx.send(Command::EditPlaylist { playlist: id, edit });
                }
            }
            button(ui, "Annuler", Tone::Quiet).clicked() || saved
        })
        .inner
    }
}

fn shortcuts(ui: &mut Ui) {
    const KEYS: [(&str, &str); 17] = [
        ("Espace", "Lecture ou pause"),
        ("Ctrl + droite", "Titre suivant"),
        ("Ctrl + gauche", "Titre précédent"),
        ("Maj + droite ou gauche", "Avancer ou reculer de 5 s"),
        ("Ctrl + haut ou bas", "Volume"),
        ("M", "Couper le son"),
        ("Ctrl + S", "Lecture aléatoire"),
        ("Ctrl + R", "Répéter"),
        ("Alt + Maj + B", "Liker le titre en cours"),
        ("Ctrl + K", "Rechercher"),
        ("Alt + gauche ou droite", "Page précédente ou suivante"),
        ("Alt + Maj + Q", "File d'attente"),
        ("Ctrl + N", "Nouvelle playlist"),
        ("Ctrl + clic, Maj + clic", "Choisir plusieurs titres"),
        ("Suppr", "Retirer de la playlist"),
        ("Ctrl + M", "Mini-lecteur"),
        ("F11", "Plein écran"),
    ];
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        for (keys, action) in KEYS {
            let (_, rect) = ui.allocate_space(vec2(ui.available_width(), 21.0));
            paint_line(ui, rect.left_center(), keys, strong(13.5), TEXT, 170.0);
            paint_line(ui, pos2(rect.left() + 180.0, rect.center().y), action, body(13.5), SOFT, rect.width() - 180.0);
        }
    });
}

/// Liste à choix unique. `draw` peint l'image d'une ligne et rend son nom.
fn pick(ui: &mut Ui, count: usize, mut draw: impl FnMut(&Ui, usize, Rect) -> String) -> Option<usize> {
    let id = ui.scope_id().with("choix");
    let mut picked = None;
    ScrollArea::vertical().max_height(ROW * 6.5).min_scrolled_height(ROW * 6.5).auto_shrink([false, true]).show(ui, |ui| {
        widgets::visible_rows(ui, count, ROW, |ui, index, rect| {
            let response = ui.interact(rect, id.with(index), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            if response.hovered() || response.has_focus() {
                ui.painter().rect_filled(rect, 10, LINE);
            }
            let name = draw(ui, index, rect);
            response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
            paint_line(ui, pos2(rect.left() + 58.0, rect.center().y), &name, body(14.5), TEXT, rect.width() - 68.0);
            if response.clicked() {
                picked = Some(index);
            }
        });
    });
    picked
}

#[cfg(test)]
mod tests {
    use super::clean_code;

    #[test]
    fn un_code_recopie_a_la_main_passe() {
        assert_eq!(clean_code(" abcd-2345\n"), "ABCD2345");
    }
}
