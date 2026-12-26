//! Quels titres sont likés : demandé par paquets pour ceux que l'on voit, et retenu.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use eframe::egui::Context;
use unisson_core::{Command, Core, Remote};

/// Le défilement s'arrête avant que l'on demande : chaque paquet est une requête.
const PAUSE: f64 = 0.35;
const BATCH: usize = 40;

#[derive(Default)]
struct Inside {
    known: HashMap<String, bool>,
    wanted: HashSet<String>,
    since: f64,
    asked: Option<(Vec<String>, Remote<Vec<bool>>)>,
}

#[derive(Default)]
pub struct Hearts(RefCell<Inside>);

impl Hearts {
    /// `None` tant qu'on ne sait pas. À n'appeler que pour un titre visible.
    pub fn get(&self, ctx: &Context, uri: &str) -> Option<bool> {
        let mut inside = self.0.borrow_mut();
        if let Some(known) = inside.known.get(uri) {
            return Some(*known);
        }
        if uri.contains(":track:") && inside.wanted.insert(uri.to_owned()) {
            inside.since = ctx.input(|input| input.time);
        }
        None
    }

    /// L'interface montre le choix sans attendre Spotify.
    pub fn learn(&self, command: &Command) {
        let mut inside = self.0.borrow_mut();
        match command {
            Command::Save { uri, saved, .. } => drop(inside.known.insert(uri.clone(), *saved)),
            Command::SaveTracks { uris, saved } => inside.known.extend(uris.iter().map(|uri| (uri.clone(), *saved))),
            _ => {}
        }
    }

    pub fn poll(&self, ctx: &Context, core: &Core) {
        let mut inside = self.0.borrow_mut();
        if let Some((uris, answer)) = &inside.asked {
            let Some(answer) = answer.get() else { return };
            let uris = uris.clone();
            // Après un refus, ces titres restent sans cœur plutôt que d'être redemandés sans fin.
            let saved = answer.map(|saved| saved.as_ref().clone()).unwrap_or_default();
            for (index, uri) in uris.into_iter().enumerate() {
                inside.known.entry(uri).or_insert_with(|| saved.get(index).copied().unwrap_or(false));
            }
            inside.asked = None;
        }
        if inside.wanted.is_empty() {
            return;
        }
        let quiet = ctx.input(|input| input.time) - inside.since;
        if quiet < PAUSE {
            return ctx.request_repaint_after(std::time::Duration::from_secs_f64(PAUSE - quiet));
        }
        let uris: Vec<String> = inside.wanted.iter().take(BATCH).cloned().collect();
        inside.wanted.retain(|uri| !uris.contains(uri));
        let wanted = uris.clone();
        inside.asked = Some((uris, core.fetch(|api| async move { api.saved(&wanted).await })));
    }
}
