use eframe::egui::{Label, RichText, Ui};
use unisson_core::{Command, LinkStatus, PlayerStatus};
use unisson_protocol::ClientMessage;

use crate::cx::Cx;
use crate::dialogs::Dialog;
use crate::theme::{SOFT, strong};
use crate::widgets::{Tone, bar, button, checkbox, code, heading, hint, page_title, text_field};

const FIELD: f32 = 380.0;

pub struct Settings {
    client_id: ClientId,
    server: String,
    advanced: bool,
}

/// Champ du Client ID, commun à l'accueil et aux réglages.
#[derive(Default)]
pub struct ClientId(String);

impl ClientId {
    pub fn new(cx: &Cx) -> Self {
        Self(cx.state.session.client_id.clone().unwrap_or_default())
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &Cx, action: &str) {
        ui.label(RichText::new("Client ID Spotify").font(strong(14.0)));
        bar(ui, |ui| {
            let (_, entered) = text_field(ui, &mut self.0, "Client ID Spotify", "32 caractères", FIELD);
            if button(ui, action, Tone::Main).clicked() || entered {
                cx.send(Command::SetClientId(self.0.clone()));
            }
        });
        bar(ui, |ui| {
            hint(ui, "Adresse de retour à déclarer :");
            if code(ui, &cx.state.session.redirect, "Copier l'adresse de retour").clicked() {
                cx.copy(ui.ctx(), &cx.state.session.redirect, "Adresse copiée.");
            }
        });
    }
}

fn wrapped_hint(ui: &mut Ui, text: &str) {
    ui.scope(|ui| {
        ui.set_max_width(ui.available_width().min(620.0));
        ui.add(Label::new(RichText::new(text).size(13.0).color(SOFT)).wrap());
    });
}

impl Settings {
    pub fn new(cx: &Cx) -> Self {
        Self { client_id: ClientId::new(cx), server: cx.state.session.server.clone().unwrap_or_default(), advanced: false }
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        page_title(ui, "Réglages");
        heading(ui, "Compte Spotify");
        if cx.state.session.outdated {
            wrapped_hint(ui, "Reconnecte-toi une fois pour reprendre tes podcasts où tu t'es arrêté et changer l'image de tes playlists.");
        }
        bar(ui, |ui| {
            if cx.state.session.outdated && button(ui, "Autoriser", Tone::Main).clicked() {
                cx.send(Command::Login);
            }
            if button(ui, "Se déconnecter", Tone::Quiet).clicked() {
                cx.send(Command::Logout);
            }
        });

        super::spotify_jam::settings(ui, cx);

        if cx.codes() {
            heading(ui, "Amis par code");
            if cx.state.social.status == LinkStatus::Online {
                Self::account(ui, cx);
            } else {
                crate::people::unreachable(ui, cx);
            }
        }

        heading(ui, "Application");
        let minimizes = cx.state.session.preferences.close_minimizes;
        if checkbox(ui, minimizes, "Fermer la fenêtre la réduit, sans couper la musique") {
            cx.prefer(|preferences| preferences.close_minimizes = !minimizes);
        }
        #[cfg(windows)]
        {
            let starts = unisson_windows::autostart::enabled();
            if checkbox(ui, starts, "Lancer Unisson au démarrage de Windows") && !unisson_windows::autostart::set(!starts) {
                cx.send(Command::Notify("Windows a refusé ce réglage.".to_owned()));
            }
        }
        if button(ui, "Raccourcis clavier", Tone::Quiet).clicked() {
            cx.open(Dialog::Shortcuts);
        }

        heading(ui, "À propos");
        let player = match cx.state.player.status {
            PlayerStatus::Ready => "prêt",
            PlayerStatus::Loading => "en chargement",
            PlayerStatus::Lost => "en reconnexion",
            PlayerStatus::Failed(_) => "en échec",
        };
        ui.label(format!("Unisson {}. Lecteur Spotify : {player}.", env!("CARGO_PKG_VERSION")));
        crate::update::settings(ui, cx);
        hint(ui, "Projet indépendant, sans lien avec Spotify AB. Paroles de LRCLIB.");

        ui.add_space(16.0);
        if button(ui, if self.advanced { "Masquer les réglages avancés" } else { "Réglages avancés" }, Tone::Quiet).clicked() {
            self.advanced = !self.advanced;
        }
        if self.advanced {
            self.advanced(ui, cx);
        }
    }

    fn advanced(&mut self, ui: &mut Ui, cx: &Cx) {
        ui.add_space(8.0);
        if cx.state.session.ready_made {
            wrapped_hint(ui, "Tout est déjà rempli. Ne change ces champs que si tu héberges ta propre version.");
            ui.add_space(6.0);
        }
        self.client_id.ui(ui, cx, "Changer");
        ui.add_space(10.0);
        let codes = cx.codes();
        if checkbox(ui, codes, "Amis et jams par code, entre utilisateurs d'Unisson") {
            cx.prefer(|preferences| preferences.codes = !codes);
        }
        if !codes {
            return;
        }
        ui.add_space(10.0);
        ui.label(RichText::new("Serveur d'amis").font(strong(14.0)));
        bar(ui, |ui| {
            let (_, entered) = text_field(ui, &mut self.server, "Serveur d'amis", "https://amis.exemple.fr", FIELD);
            if button(ui, "Enregistrer", Tone::Main).clicked() || entered {
                cx.send(Command::SetServer(self.server.clone()));
            }
        });
        wrapped_hint(
            ui,
            "À la première connexion, le serveur vérifie ton compte auprès de Spotify avec ton jeton, puis l'oublie. N'indique qu'un serveur de confiance.",
        );
    }

    fn account(ui: &mut Ui, cx: &mut Cx) {
        let social = &cx.state.social;
        if checkbox(ui, social.sharing, "Montrer à mes amis ce que j'écoute") {
            cx.social(ClientMessage::SetSharing { enabled: !social.sharing });
        }
        bar(ui, |ui| {
            ui.label("Ton code d'ami :");
            if code(ui, &social.friend_code, "Copier ton code d'ami").clicked() {
                cx.copy(ui.ctx(), &social.friend_code, "Ton code est copié. Envoie-le à un ami.");
            }
            if button(ui, "Changer de code", Tone::Quiet).clicked() {
                cx.social(ClientMessage::RenewFriendCode);
            }
        });
        wrapped_hint(ui, "Changer de code n'enlève aucun ami. L'ancien ne marche plus.");
        ui.add_space(8.0);
        if button(ui, "Supprimer mon compte d'amis", Tone::Danger).clicked() {
            cx.open(Dialog::Confirm {
                title: "Supprimer ton compte d'amis ?".to_owned(),
                text: "Tes amis, tes messages et ton activité sont effacés du serveur, pour toi et pour tes amis. Ton compte Spotify n'est pas touché.",
                action: "Supprimer",
                command: Command::Social(ClientMessage::DeleteAccount),
            });
        }
    }
}
