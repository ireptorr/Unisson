//! Ce que chaque morceau d'interface reçoit pour dessiner et pour demander.

use std::sync::Arc;

use unisson_core::model::Track;
use unisson_core::{ChatTarget, Command, Core, Preferences, State};
use unisson_protocol::ClientMessage;

use crate::dialogs::Dialog;
use crate::hearts::Hearts;
use crate::look::Look;
use crate::pages::Route;
use crate::pictures::Pictures;
use crate::shelf::Shelf;
use crate::side::Side;

/// Un changement d'écran. Appliqué après le dessin, jamais pendant.
pub enum Ask {
    Go(Route),
    Back,
    Forward,
    Dialog(Box<Dialog>),
    /// Conversation à montrer, ou retour à la liste d'amis.
    Thread(Option<String>),
    /// La même chose, dans la messagerie de Spotify.
    Chat(Option<ChatTarget>),
    /// Ouvre un panneau de droite, ou le ferme s'il est déjà là.
    Side(Side),
    Mode(Mode),
    /// Page de recherche, avec ce texte.
    Search(String),
    /// Redemande la bibliothèque après un échec.
    RetryShelf,
    /// Relance l'application, sur sa nouvelle version.
    Restart,
}

/// Façon d'occuper l'écran.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Window,
    /// Petite fenêtre qui reste devant les autres.
    Mini,
    FullScreen,
}

pub struct Cx<'a> {
    pub core: &'a Core,
    /// Instantané : le même du début à la fin de l'image.
    pub state: Arc<State>,
    pub pictures: &'a mut Pictures,
    pub shelf: &'a Shelf,
    pub hearts: &'a Hearts,
    /// Panneau de droite ouvert.
    pub side: Option<Side>,
    pub look: Look,
    /// La fenêtre n'a pas de barre de titre à elle : Unisson dessine la sienne.
    pub framed: bool,
    pub asks: Vec<Ask>,
}

/// Titres en cours de déplacement à la souris.
pub struct Dragged {
    pub tracks: Arc<[Track]>,
    pub list: eframe::egui::Id,
    pub rows: Vec<usize>,
}

impl Cx<'_> {
    pub fn send(&self, command: Command) {
        self.hearts.learn(&command);
        self.core.send(command);
    }

    pub fn social(&self, message: ClientMessage) {
        self.core.send(Command::Social(message));
    }

    pub fn go(&mut self, route: Route) {
        self.asks.push(Ask::Go(route));
    }

    pub fn open(&mut self, dialog: Dialog) {
        self.asks.push(Ask::Dialog(Box::new(dialog)));
    }

    /// Vrai si l'utilisateur a voulu les amis et jams par codes d'Unisson.
    pub fn codes(&self) -> bool {
        self.state.session.preferences.codes
    }

    pub fn prefer(&self, change: impl FnOnce(&mut Preferences)) {
        let mut preferences = self.state.session.preferences.clone();
        change(&mut preferences);
        self.send(Command::Prefer(preferences));
    }

    pub fn copy(&self, ctx: &eframe::egui::Context, text: &str, done: &str) {
        ctx.copy_text(text.to_owned());
        self.send(Command::Notify(done.to_owned()));
    }
}
