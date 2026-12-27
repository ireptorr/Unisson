//! Quels titres sont likés : demandé par paquets pour ceux que l'on voit, et retenu.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use eframe::egui::Context;
use unisson_core::{Command, Core, Remote};

/// Le défilement s'arrête avant que l'on demande : chaque paquet est une requête.
const PAUSE: f64 = 0.35;
const BATCH: usize = 40;
/// Attente après un refus de Spotify, avant de redemander.
const REST: f64 = 30.0;

#[derive(Default)]
struct Inside {
    known: HashMap<String, bool>,
    wanted: HashSet<String>,
    since: f64,
    /// Pas de nouvelle question avant cette heure.
    rest_until: f64,
    /// Augmente à chaque cœur changé ici.
    changes: u64,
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

    /// Augmente à chaque cœur changé dans l'interface.
    pub fn changes(&self) -> u64 {
        self.0.borrow().changes
    }

    /// Vrai si l'on sait que ce titre n'est plus liké.
    pub fn gone(&self, uri: &str) -> bool {
        self.0.borrow().known.get(uri) == Some(&false)
    }

    /// L'interface montre le choix sans attendre Spotify.
    pub fn learn(&self, command: &Command) {
        let mut inside = self.0.borrow_mut();
        match command {
            Command::Save { uri, saved, .. } => drop(inside.known.insert(uri.clone(), *saved)),
            Command::SaveTracks { uris, saved } => inside.known.extend(uris.iter().map(|uri| (uri.clone(), *saved))),
            _ => return,
        }
        inside.changes += 1;
    }

    pub fn poll(&self, ctx: &Context, core: &Core) {
        let mut inside = self.0.borrow_mut();
        if let Some((uris, answer)) = &inside.asked {
            let Some(answer) = answer.get() else { return };
            let uris = uris.clone();
            inside.asked = None;
            match answer {
                Ok(saved) => {
                    for (uri, saved) in uris.into_iter().zip(saved.iter()) {
                        inside.known.entry(uri).or_insert(*saved);
                    }
                }
                // Les titres encore visibles seront redemandés, mais pas tout de suite.
                Err(_) => inside.rest_until = ctx.input(|input| input.time) + REST,
            }
        }
        if inside.wanted.is_empty() {
            return;
        }
        let wait = (inside.since + PAUSE).max(inside.rest_until) - ctx.input(|input| input.time);
        if wait > 0.0 {
            return ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait));
        }
        let uris: Vec<String> = inside.wanted.iter().take(BATCH).cloned().collect();
        inside.wanted.retain(|uri| !uris.contains(uri));
        let wanted = uris.clone();
        inside.asked = Some((uris, core.fetch(|api| async move { api.saved(&wanted).await })));
    }
}
