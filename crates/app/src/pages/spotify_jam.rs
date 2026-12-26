//! Les vrais Jams de Spotify : l'accord dans les réglages, la salle dans la page Jam.

use eframe::egui::{Frame, RichText, Ui};
use unisson_core::{Command, Room, SpotifyJamAsk as Ask, SpotifyJamStep as Step};

use crate::cx::Cx;
use crate::format::count;
use crate::theme::{PANEL, SOFT, title};
use crate::widgets::{self, Tone, bar, button, button_enabled, heading, text_field};

const RISK: &str = "Spotify n'ouvre pas ses Jams aux autres applis. Unisson passe donc par des adresses internes, ce que ses règles interdisent : ton compte peut être suspendu, et cette fonction peut cesser de marcher à tout moment.";

fn text(ui: &mut Ui, text: &str) {
    ui.scope(|ui| {
        ui.set_max_width(ui.available_width().min(620.0));
        ui.add(eframe::egui::Label::new(widgets::prose(text).color(SOFT)).wrap());
    });
}

/// La section des réglages, désactivée tant que le risque n'est pas accepté.
pub fn settings(ui: &mut Ui, cx: &mut Cx) {
    heading(ui, "Jams de l'appli Spotify");
    text(ui, RISK);
    ui.add_space(6.0);
    if cx.state.spotify_jam.step == Step::Off {
        text(ui, "Spotify te demandera de te connecter une seconde fois, au nom de sa propre appli.");
        ui.add_space(6.0);
        if button(ui, "J'accepte le risque, activer", Tone::Quiet).clicked() {
            cx.send(Command::AllowSpotifyJams(true));
        }
    } else if button(ui, "Désactiver et oublier la connexion", Tone::Quiet).clicked() {
        cx.send(Command::AllowSpotifyJams(false));
    }
}

#[derive(Default)]
pub struct SpotifyJams {
    invitation: String,
}

impl SpotifyJams {
    /// Vrai pendant un Jam de Spotify : la page n'en propose alors pas d'autre.
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) -> bool {
        let jam = cx.state.spotify_jam.clone();
        if jam.step == Step::Off {
            return false;
        }
        if let Some(room) = &jam.room {
            inside(ui, cx, room, jam.step == Step::Busy);
            return true;
        }
        ui.add_space(8.0);
        Frame::NONE.fill(PANEL).corner_radius(16).inner_margin(24).show(ui, |ui| {
            ui.set_width(ui.available_width().min(560.0));
            ui.label(RichText::new("Jam de l'appli Spotify").font(title(20.0)));
            match jam.step {
                Step::LoggedOut => {
                    text(ui, "Connecte-toi une seconde fois pour rejoindre les Jams de Spotify.");
                    ui.add_space(8.0);
                    bar(ui, |ui| {
                        if button(ui, "Se connecter pour les Jams", Tone::Main).clicked() {
                            cx.send(Command::SpotifyJam(Ask::Login));
                        }
                        if let Some(page) = &jam.login_page
                            && button(ui, "Copier le lien de connexion", Tone::Quiet).clicked()
                        {
                            cx.copy(ui.ctx(), page, "Lien copié. Ouvre-le dans ton navigateur.");
                        }
                    });
                }
                Step::Busy => text(ui, "Spotify répond…"),
                Step::Off | Step::Ready => {
                    text(ui, "Colle le lien d'invitation d'un ami qui utilise l'appli Spotify.");
                    ui.add_space(8.0);
                    bar(ui, |ui| {
                        let (_, entered) = text_field(ui, &mut self.invitation, "Lien du Jam Spotify", "https://spotify.link/…", 300.0);
                        let ready = !self.invitation.trim().is_empty();
                        if (button_enabled(ui, "Rejoindre ce Jam", Tone::Main, ready).clicked() || entered) && ready {
                            cx.send(Command::SpotifyJam(Ask::Join(std::mem::take(&mut self.invitation))));
                        }
                    });
                    if button(ui, "Lancer un Jam Spotify", Tone::Quiet).clicked() {
                        cx.send(Command::SpotifyJam(Ask::Create));
                    }
                }
            }
        });
        ui.add_space(6.0);
        false
    }
}

fn inside(ui: &mut Ui, cx: &mut Cx, room: &Room, busy: bool) {
    text(ui, if room.host { "Tu es l'hôte de ce Jam Spotify." } else { "Tu es dans un Jam Spotify." });
    ui.add_space(6.0);
    bar(ui, |ui| {
        if button(ui, "Écouter dans Unisson", Tone::Main).clicked() {
            cx.send(Command::ListenHere);
        }
        if let Some(link) = &room.link
            && button(ui, "Copier l'invitation", Tone::Quiet).clicked()
        {
            cx.copy(ui.ctx(), link, "Lien du Jam copié.");
        }
        if button_enabled(ui, "Quitter le Jam Spotify", Tone::Quiet, !busy).clicked() {
            cx.send(Command::SpotifyJam(Ask::Leave));
        }
    });
    heading(ui, &count(room.members.len(), "personne"));
    for member in &room.members {
        ui.label(&member.name);
    }
}
