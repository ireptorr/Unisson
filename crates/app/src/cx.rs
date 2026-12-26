//! Ce que chaque morceau d'interface reçoit pour dessiner et pour demander.

use std::sync::Arc;

use unisson_core::{Command, Core, State};
use unisson_protocol::ClientMessage;

use crate::dialogs::Dialog;
use crate::pages::Route;
use crate::pictures::Pictures;

/// Un changement d'écran. Appliqué après le dessin, jamais pendant.
pub enum Ask {
    Go(Route),
    Back,
    Forward,
    Dialog(Box<Dialog>),
    /// Conversation à montrer, ou retour à la liste d'amis.
    Thread(Option<String>),
}

pub struct Cx<'a> {
    pub core: &'a Core,
    /// Instantané : le même du début à la fin de l'image.
    pub state: Arc<State>,
    pub pictures: &'a mut Pictures,
    pub asks: Vec<Ask>,
}

impl Cx<'_> {
    pub fn send(&self, command: Command) {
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

    pub fn copy(&self, ctx: &eframe::egui::Context, text: &str, done: &str) {
        ctx.copy_text(text.to_owned());
        self.send(Command::Notify(done.to_owned()));
    }
}
