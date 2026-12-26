//! Liste chargée morceau par morceau, au fil du défilement.

use eframe::egui::Ui;
use unisson_core::model::Page;
use unisson_core::{Failure, Remote};

use crate::widgets;

pub struct Chunks<T> {
    pub items: Vec<T>,
    pub total: usize,
    pub failure: Option<Failure>,
    /// Change dès que `items` change.
    pub revision: u64,
    ready: bool,
    next: Option<u32>,
    pending: Option<Remote<Page<T>>>,
    /// Remplaçants des éléments montrés, en cours d'arrivée : rien ne disparaît pendant une relecture.
    fresh: Option<Vec<T>>,
    everything: bool,
}

impl<T> Default for Chunks<T> {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            total: 0,
            failure: None,
            revision: 0,
            ready: false,
            next: Some(0),
            pending: None,
            fresh: None,
            everything: false,
        }
    }
}

impl<T: Clone> Chunks<T> {
    /// Charge tout sans attendre le défilement.
    pub fn everything() -> Self {
        Self { everything: true, ..Self::default() }
    }

    pub fn load_everything(&mut self) {
        self.everything = true;
    }

    /// Vrai une fois le premier morceau reçu, même vide.
    pub fn ready(&self) -> bool {
        self.ready
    }

    pub fn complete(&self) -> bool {
        self.ready && self.next.is_none()
    }

    /// Relit depuis le début, en gardant ce qui est montré jusqu'à l'arrivée du reste.
    pub fn reload(&mut self) {
        self.pending = None;
        self.failure = None;
        if self.ready {
            self.fresh = Some(Vec::new());
        }
    }

    /// Retire tout de suite ce que Spotify retire de son côté.
    pub fn remove(&mut self, gone: impl Fn(&T) -> bool) {
        let before = self.items.len();
        self.items.retain(|item| !gone(item));
        let removed = before - self.items.len();
        self.total = self.total.saturating_sub(removed);
        self.next = self.next.map(|next| next.saturating_sub(u32::try_from(removed).unwrap_or(0)));
        // Le morceau en route compte encore les anciens.
        self.pending = None;
        self.revision += 1;
    }

    pub fn change(&mut self, change: impl FnOnce(&mut Vec<T>)) {
        change(&mut self.items);
        self.revision += 1;
    }

    /// Range ce qui est arrivé, et demande la suite si elle est attendue.
    pub fn poll(&mut self, load: impl Fn(u32) -> Remote<Page<T>>) {
        match self.pending.as_ref().and_then(Remote::get) {
            Some(Ok(page)) => {
                self.pending = None;
                self.total = page.total as usize;
                self.next = page.next;
                match &mut self.fresh {
                    Some(fresh) => {
                        fresh.extend(page.items.iter().cloned());
                        if let Some(next) = page.next.filter(|_| fresh.len() < self.items.len()) {
                            self.pending = Some(load(next));
                            return;
                        }
                        self.items = std::mem::take(fresh);
                        self.fresh = None;
                    }
                    None => self.items.extend(page.items.iter().cloned()),
                }
                self.ready = true;
                self.revision += 1;
            }
            Some(Err(failure)) => {
                self.pending = None;
                self.fresh = None;
                self.failure = Some(failure);
            }
            None => {}
        }
        if self.pending.is_some() || self.failure.is_some() {
            return;
        }
        if self.fresh.is_some() || !self.ready {
            self.pending = Some(load(0));
        } else if let Some(next) = self.next.filter(|_| self.everything) {
            self.pending = Some(load(next));
        }
    }

    /// Fait avancer la liste, puis dessine l'attente ou l'échec. Vrai si elle peut être montrée.
    pub fn show(&mut self, ui: &mut Ui, load: impl Fn(u32) -> Remote<Page<T>>) -> bool {
        self.poll(load);
        if self.ready {
            return true;
        }
        if let Some(failure) = &self.failure {
            if widgets::failed(ui, failure) {
                self.failure = None;
            }
        } else {
            widgets::skeleton(ui, 8);
        }
        false
    }

    /// À appeler sous la liste : demande la suite quand la fin approche de l'écran.
    pub fn more(&mut self, ui: &mut Ui, load: impl Fn(u32) -> Remote<Page<T>>) {
        const AHEAD: f32 = 900.0;
        let Some(next) = self.next else { return };
        if let Some(failure) = &self.failure {
            if widgets::failed(ui, failure) {
                self.failure = None;
            }
            return;
        }
        if self.pending.is_none() && ui.cursor().top() < ui.clip_rect().bottom() + AHEAD {
            self.pending = Some(load(next));
        }
        widgets::skeleton(ui, 2);
    }
}
