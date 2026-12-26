//! Boîtes de choix, une à la fois.

use eframe::egui::{self, Id, Modal, Rect, RichText, Role, ScrollArea, Sense, Ui, WidgetInfo, pos2, vec2};
use unisson_core::model::{Card, Page, Track};
use unisson_core::{Command, Remote};
use unisson_protocol::ClientMessage;

use crate::cx::Cx;
use crate::pictures::Size;
use crate::theme::{LINE, RAISED, SOFT, TEXT, body, title};
use crate::widgets::{self, Tone, button, button_enabled, loaded, paint_line, text_field};

const WIDTH: f32 = 380.0;
const ROW: f32 = 52.0;

pub enum Dialog {
    AddFriend(String),
    PickPlaylist { track: Track, name: String, playlists: Remote<Page<Card>> },
    PickFriend(Purpose),
    Confirm { title: String, text: &'static str, action: &'static str, command: Command },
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
    pub fn pick_playlist(cx: &Cx, track: Track) -> Self {
        Self::PickPlaylist { track, name: String::new(), playlists: cx.core.fetch(|api| async move { api.playlists(0).await }) }
    }

    fn title(&self) -> &str {
        match self {
            Self::AddFriend(_) => "Ajouter un ami",
            Self::PickPlaylist { .. } => "Ajouter à une playlist",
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
            Self::PickPlaylist { track, name, playlists } => {
                let mut done = false;
                widgets::bar(ui, |ui| {
                    let (_, entered) = text_field(ui, name, "Nom de la nouvelle playlist", "Nouvelle playlist", 260.0);
                    let ready = !name.trim().is_empty();
                    if (button_enabled(ui, "Créer", Tone::Main, ready).clicked() || entered) && ready {
                        cx.send(Command::CreatePlaylist { name: name.clone(), track: track.clone() });
                        done = true;
                    }
                });
                ui.add_space(6.0);
                let retry = loaded(ui, playlists, |ui, page| {
                    if let Some(index) = pick(ui, page.items.len(), |ui, index, rect| {
                        let playlist = &page.items[index];
                        let art = Rect::from_center_size(pos2(rect.left() + 26.0, rect.center().y), vec2(38.0, 38.0));
                        widgets::cover(ui, cx, art, playlist.image.as_deref(), Size::Small, 6.0);
                        playlist.name.clone()
                    }) {
                        let playlist = &page.items[index];
                        cx.send(Command::AddToPlaylist {
                            playlist: playlist.id.clone(),
                            playlist_name: playlist.name.clone(),
                            track: track.clone(),
                        });
                        done = true;
                    }
                });
                if retry {
                    *self = Self::pick_playlist(cx, track.clone());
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
