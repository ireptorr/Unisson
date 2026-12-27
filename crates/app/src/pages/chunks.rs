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
    /// Compare deux éléments, quand une relecture peut s'arrêter dès qu'elle retrouve ce qui est montré.
    same: Option<fn(&T, &T) -> bool>,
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
            same: None,
            everything: false,
        }
    }
}

/// Combien d'éléments montrés le début relu remplace, si la suite des deux listes est la même.
fn meeting<T>(fresh: &[T], total: usize, shown: &[T], known: usize, same: fn(&T, &T) -> bool) -> Option<usize> {
    let kept = (fresh.len() + known).checked_sub(total)?;
    let (last, before) = (fresh.last()?, kept.checked_sub(1)?);
    shown.get(before).is_some_and(|item| same(item, last)).then_some(kept)
}

impl<T: Clone> Chunks<T> {
    /// Charge tout sans attendre le défilement.
    pub fn everything() -> Self {
        Self { everything: true, ..Self::default() }
    }

    /// Une liste que l'on a déjà en entier.
    pub fn ready_with(items: &[T]) -> Self {
        Self { items: items.to_vec(), total: items.len(), ready: true, next: None, ..Self::default() }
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
        self.same = None;
        self.reread();
    }

    /// Relit seulement le haut de la liste, où tout ce qui est nouveau arrive, tant que le reste concorde.
    pub fn reload_top(&mut self, same: fn(&T, &T) -> bool) {
        self.same = Some(same);
        self.reread();
    }

    fn reread(&mut self) {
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
                let known = std::mem::replace(&mut self.total, page.total as usize);
                self.next = page.next;
                match &mut self.fresh {
                    Some(fresh) => {
                        fresh.extend(page.items.iter().cloned());
                        if let Some(kept) = self.same.and_then(|same| meeting(fresh, self.total, &self.items, known, same)) {
                            // La suite est déjà là : elle ne fait que glisser.
                            self.items.splice(..kept, std::mem::take(fresh));
                            self.next = (self.items.len() < self.total).then(|| u32::try_from(self.items.len()).unwrap_or(u32::MAX));
                            self.fresh = None;
                            self.revision += 1;
                            return;
                        }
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

#[cfg(test)]
mod tests {
    use super::meeting;

    #[test]
    fn retrouve_la_suite_apres_une_relecture() {
        let same = |a: &u32, b: &u32| a == b;
        let shown: Vec<u32> = (0..100).collect();
        // Rien n'a changé, un titre de plus en haut, puis deux de moins.
        assert_eq!(meeting(&shown[..50], 137, &shown, 137, same), Some(50));
        let more: Vec<u32> = [900].into_iter().chain(0..49).collect();
        assert_eq!(meeting(&more, 138, &shown, 137, same), Some(49));
        let less: Vec<u32> = (2..52).collect();
        assert_eq!(meeting(&less, 135, &shown, 137, same), Some(52));
        // Un titre retiré plus bas : il faut tout relire.
        assert_eq!(meeting(&shown[..50], 136, &shown, 137, same), None);
        assert_eq!(meeting(&[], 0, &shown, 137, same), None);
    }
}
