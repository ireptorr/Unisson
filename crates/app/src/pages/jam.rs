//! Le jam : qui est là, ce qui joue, ce qui suit.

use eframe::egui::{RichText, Ui, pos2, vec2};
use unisson_core::{Command, LinkStatus, from_shared};
use unisson_protocol::{ClientMessage, JamAction, JamState};

use crate::cx::Cx;
use crate::dialogs::{Dialog, Purpose, code_form};
use crate::format::count;
use crate::icons;
use crate::theme::{GROUND, PEOPLE, SOFT, TEXT, body, music, strong, title};
use crate::tracks::{ROW, Row, row};
use crate::widgets::{self, IconButton, Tone, button, checkbox, empty, heading, page_title, paint_line};

#[derive(Default)]
pub struct Jam {
    code: String,
    spotify: super::spotify_jam::SpotifyJams,
}

impl Jam {
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        page_title(ui, "Jam");
        match cx.state.social.jam.clone() {
            Some(jam) => room(ui, cx, &jam),
            None => {
                if !self.spotify.ui(ui, cx) && cx.codes() {
                    self.start(ui, cx);
                }
            }
        }
    }

    fn start(&mut self, ui: &mut Ui, cx: &mut Cx) {
        if cx.state.social.status != LinkStatus::Online {
            return crate::people::unreachable(ui, cx);
        }
        let block = |ui: &mut Ui, heading: &str, text: &str, content: &mut dyn FnMut(&mut Ui)| {
            eframe::egui::Frame::NONE.fill(crate::theme::WELL).corner_radius(16).inner_margin(24).show(ui, |ui| {
                ui.set_width(ui.available_width().min(560.0));
                ui.label(RichText::new(heading).font(title(20.0)));
                ui.add(eframe::egui::Label::new(widgets::prose(text).color(SOFT)).wrap());
                ui.add_space(8.0);
                content(ui);
            });
            ui.add_space(6.0);
        };
        ui.add_space(8.0);
        block(
            ui,
            "Lancer un jam",
            "Vous entendez la même chose au même moment, chacun avec son compte Premium. Le titre en cours devient le premier du jam.",
            &mut |ui| {
                if button(ui, "Lancer un jam", Tone::Main).clicked() {
                    cx.send(Command::CreateJam);
                }
            },
        );
        block(ui, "Rejoindre", "Entre le code qu'un ami t'a donné, ou accepte son invitation dans vos messages.", &mut |ui| {
            if let Some(code) = code_form(ui, &mut self.code, "Code du jam", "Rejoindre") {
                cx.social(ClientMessage::JoinJam { code });
                self.code.clear();
            }
        });
    }
}

fn room(ui: &mut Ui, cx: &mut Cx, jam: &JamState) {
    let host = cx.state.social.is_host();
    widgets::bar(ui, |ui| {
        ui.label(RichText::new("Code").color(SOFT));
        if widgets::code(ui, &jam.code, "Copier le code du jam").clicked() {
            cx.copy(ui.ctx(), &jam.code, "Code du jam copié.");
        }
        if button(ui, "Inviter un ami", Tone::Main).clicked() {
            cx.open(Dialog::PickFriend(Purpose::Jam));
        }
        if button(ui, "Quitter le jam", Tone::Quiet).clicked() {
            cx.social(ClientMessage::LeaveJam);
        }
    });
    if host {
        ui.add_space(4.0);
        if checkbox(ui, jam.guests_control, "Tout le monde contrôle la lecture") {
            cx.send(Command::Jam(JamAction::GuestsControl { enabled: !jam.guests_control }));
        }
    } else if !jam.guests_control {
        ui.add_space(4.0);
        ui.label(RichText::new("L'hôte choisit ce qui joue. Tu peux ajouter des titres à la suite.").color(SOFT));
    }

    heading(ui, &count(jam.members.len(), "personne"));
    members(ui, cx, jam, host);

    heading(ui, "En lecture");
    if let Some(playback) = &jam.playback {
        let id = ui.scope_id().with("en-lecture");
        let track = from_shared(&playback.track);
        widgets::visible_rows(ui, 1, ROW, |ui, _, rect| {
            if row(ui, cx, rect, id, &Row { track: &track, number: None, note: None, entry: None, place: 0, beside: false })
                && playback.paused
            {
                cx.send(Command::Toggle);
            }
        });
    } else {
        empty(ui, "Le jam attend un titre", "Le premier titre ajouté démarre tout de suite, pour tout le monde.");
    }

    if jam.queue.is_empty() {
        return;
    }
    heading(ui, "À suivre");
    let control = cx.state.social.may_control();
    let me = cx.state.social.my_id().to_owned();
    let id = ui.scope_id().with("file");
    widgets::visible_rows(ui, jam.queue.len(), ROW, |ui, index, rect| {
        let entry = &jam.queue[index];
        let note = format!("Ajouté par {}", if entry.added_by == me { "toi" } else { cx.state.social.name_of(&entry.added_by) });
        let removable = (control || entry.added_by == me).then_some(entry.id);
        let track = from_shared(&entry.track);
        if row(
            ui,
            cx,
            rect,
            id.with(entry.id),
            &Row { track: &track, number: None, note: Some(&note), entry: removable, place: index, beside: false },
        ) && control
        {
            cx.send(Command::Jam(JamAction::Play { track: entry.track.clone() }));
        }
    });
}

fn members(ui: &mut Ui, cx: &mut Cx, jam: &JamState, host: bool) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
        for member in &jam.members {
            let name = cx.state.social.name_of(&member.id).to_owned();
            let leads = member.id == jam.host;
            let removable = host && !leads;
            let galley = widgets::line(ui, &name, strong(14.0), TEXT, 180.0);
            let extra = if leads {
                62.0
            } else if removable {
                32.0
            } else {
                0.0
            };
            let (id, rect) = ui.allocate_space(vec2(56.0 + galley.size().x + 14.0 + extra, 44.0));
            ui.painter().rect_filled(rect, 22, crate::theme::WELL);
            let middle = rect.center().y;
            widgets::avatar(ui, cx, pos2(rect.left() + 24.0, middle), 34.0, member, false, GROUND);
            let x = rect.left() + 50.0;
            let end = x + galley.size().x;
            ui.painter().galley(pos2(x, middle - galley.size().y / 2.0), galley, TEXT);
            if leads {
                widgets::paint_icon(ui, pos2(end + 18.0, middle), icons::CROWN, 14.0, music());
                paint_line(ui, pos2(end + 29.0, middle), "Hôte", body(13.0), SOFT, 40.0);
            } else if removable
                && IconButton::new(icons::X, &format!("Exclure {name}"))
                    .size(15.0)
                    .show(ui, pos2(end + 24.0, middle), id.with("exclure"))
                    .clicked()
            {
                cx.send(Command::Jam(JamAction::Kick { user: member.id.clone() }));
            }
            if member.id == cx.state.social.my_id() {
                ui.painter().rect_stroke(
                    rect,
                    22,
                    eframe::egui::Stroke::new(1.5, PEOPLE.gamma_multiply(0.6)),
                    eframe::egui::StrokeKind::Inside,
                );
            }
        }
    });
}
