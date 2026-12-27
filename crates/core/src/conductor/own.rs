//! Les fichiers de cet ordinateur, et les listes qu'Unisson déroule lui-même.
//!
//! Spotify ne sait pas lire un fichier local à la place de l'utilisateur. Dès qu'une liste en contient, Unisson la
//! déroule : ses titres entrent un peu à l'avance dans sa file, un fichier joue dans la page du lecteur et un titre
//! de Spotify chez Spotify. La lecture aléatoire intelligente passe par le même chemin.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use super::{Conductor, Input, PageOrder, QUEUE_SETTLE, RESTART_AFTER, whole_list};
use crate::files::FILES;
use crate::spotify::model::{Track, is_local};
use crate::spotify::{Control, Play, RepeatMode};

/// Titres d'avance dans la file, et combien y entrent à la fois.
const AHEAD: usize = 10;
const REFILL: usize = 40;
/// Une suggestion tous les tant de titres, en lecture aléatoire intelligente. Comme chez Spotify.
const IDEA_EVERY: usize = 3;
/// Fichiers illisibles à la suite avant d'abandonner.
const BROKEN: usize = 5;

/// Une liste déroulée par Unisson.
pub(super) struct Own {
    /// Dans l'ordre d'écoute.
    tracks: Vec<Track>,
    /// Dans l'ordre de la page.
    ordered: Vec<Track>,
    context: Option<String>,
    at: usize,
    /// Rang du prochain à mettre dans la file.
    next: usize,
    shuffle: bool,
    repeat: RepeatMode,
}

impl Conductor {
    /// Vrai quand ce qui joue ici est un fichier de l'ordinateur.
    pub(super) fn file(&self) -> bool {
        self.resume.is_none() && self.state.devices.remote.is_none() && self.state.player.track.as_ref().is_some_and(Track::is_local)
    }

    pub(super) fn scan_files(&mut self) {
        if std::mem::replace(&mut self.state.scanning, true) {
            self.scan_again = true;
            return;
        }
        let (files, wanted) = (Arc::clone(&self.files), self.state.session.preferences.local.clone());
        let inputs = self.inputs.clone();
        tokio::task::spawn_blocking(move || {
            let changed = files.scan(&wanted);
            let _ = inputs.send(Input::Files(changed));
        });
    }

    pub(super) fn files_read(&mut self, changed: bool) {
        self.state.scanning = false;
        if changed {
            self.state.files += 1;
            // Une playlist peut en contenir.
            self.state.contents += 1;
        }
        if std::mem::take(&mut self.scan_again) {
            self.scan_files();
        }
    }

    /// Les titres d'une liste lancée par son seul nom, quand c'est celle des fichiers : Spotify ne la connaît pas.
    pub(super) fn known_list(&self, tracks: Arc<[Track]>, context: Option<&str>) -> Arc<[Track]> {
        if tracks.is_empty() && context == Some(FILES) { self.files.all() } else { tracks }
    }

    /// Oublie la liste d'Unisson, et ce que Spotify gardait en réserve derrière un fichier.
    pub(super) fn forget_own(&mut self) {
        self.own = None;
        self.state.driven = false;
        self.aside = false;
        self.mixing = false;
        self.state.smart = None;
    }

    /// Fait taire le fichier en cours avant de rendre la main à Spotify.
    pub(super) fn stop_file(&mut self) {
        self.file_waiting = None;
        if self.file() {
            self.leaving = true;
            self.order(PageOrder::FileStop);
        }
    }

    pub(super) fn may_play_files(&mut self) -> bool {
        let jam = self.state.social.jam.is_some() || self.state.spotify_jam.room.is_some();
        if jam {
            self.notify("Un jam ne lit pas les fichiers de ton ordinateur.");
        }
        !jam
    }

    /// Lit une liste où se trouvent des fichiers de l'ordinateur.
    pub(super) fn play_own(&mut self, ordered: Vec<Track>, start: Option<usize>, context: Option<String>, shuffle: bool) {
        if ordered.is_empty() || !self.may_play_files() {
            return;
        }
        if self.control(Control::Pause) {
            self.leave_remote();
        }
        let repeat = self.state.player.repeat;
        self.start_afresh(context.as_deref());
        let mut own = Own { tracks: ordered.clone(), ordered, context, at: start.unwrap_or(0), next: 0, shuffle, repeat };
        if shuffle {
            let first = start.unwrap_or_else(|| crate::random::below(own.tracks.len()));
            own.mix(first);
        }
        let at = own.at;
        self.own = Some(own);
        self.play_own_at(at);
    }

    fn play_own_at(&mut self, at: usize) {
        let Some(own) = &mut self.own else { return };
        let Some(track) = own.tracks.get(at).cloned() else { return };
        own.at = at;
        self.renew();
        self.play_one(track);
    }

    /// Remet dans la file la suite de la liste, telle qu'elle est maintenant.
    fn renew(&mut self) {
        self.plan.drop_automatic();
        if let Some(own) = &mut self.own {
            own.next = own.at + 1;
        }
        self.refill();
    }

    pub(super) fn refill(&mut self) {
        let Some(own) = &mut self.own else { return };
        if self.plan.waiting() >= AHEAD {
            return;
        }
        if own.next >= own.tracks.len() && own.repeat == RepeatMode::Context {
            own.next = 0;
        }
        let batch: Vec<Track> = own.tracks.iter().skip(own.next).take(REFILL).cloned().collect();
        own.next += batch.len();
        self.plan.automatic(batch);
    }

    /// Lit ce titre maintenant, où qu'il soit, sans toucher au reste.
    pub(super) fn play_one(&mut self, track: Track) {
        if track.is_local() {
            self.aside |= !self.file() && !self.idle() && self.own.is_none();
            self.play_file(track, Duration::ZERO);
        } else {
            self.launch(Play { uris: vec![track.uri], ..Play::default() });
        }
    }

    pub(super) fn play_file(&mut self, track: Track, position: Duration) {
        self.resume = None;
        self.skip_first = false;
        self.waiting_play = None;
        self.leaving = false;
        self.state.player.starting = true;
        let order = PageOrder::File {
            uri: track.uri.clone(),
            position: u64::try_from(position.as_millis()).unwrap_or(0),
            name: track.name.clone(),
            artist: track.artist_names(),
        };
        if self.page.is_some() {
            self.order(order)
        } else {
            self.file_waiting = Some(order)
        }
        self.change_player(|player| player.open_file(track, position));
        self.show_own();
    }

    /// Ce que le lecteur ignore d'une liste déroulée par Unisson.
    pub(super) fn show_own(&mut self) {
        let Some(own) = &self.own else { return };
        self.state.driven = true;
        let player = &mut self.state.player;
        player.context.clone_from(&own.context);
        (player.shuffle, player.repeat) = (own.shuffle, own.repeat);
    }

    /// Le titre en cours a changé : où en est-on dans la liste ?
    pub(super) fn follow_own(&mut self) {
        let Some(own) = &mut self.own else { return };
        let count = own.tracks.len();
        if let Some(at) = (0..count).map(|step| (own.at + step) % count).find(|at| self.state.player.is_current(&own.tracks[*at].uri)) {
            own.at = at;
        }
        self.refill();
    }

    pub(super) fn file_moved(&mut self, uri: &str, paused: bool, position: f64, duration: f64, ended: bool) {
        if !self.file() || self.leaving || !self.state.player.is_current(uri) {
            return;
        }
        if position > 0.0 {
            self.broken = 0;
        }
        self.change_player(|player| player.file_at(paused, position, duration));
        if ended {
            self.after_file(false);
        }
    }

    pub(super) fn file_failed(&mut self, uri: &str) {
        if !self.file() || !self.state.player.is_current(uri) {
            return;
        }
        self.broken += 1;
        self.notify("Ce fichier ne peut pas être lu. Il a peut-être été déplacé.");
        if self.broken < BROKEN {
            self.after_file(true);
        } else {
            self.rest_after_file();
        }
    }

    /// Un autre appareil a repris la musique de Spotify pendant un fichier.
    pub(super) fn file_dropped(&mut self) {
        self.leaving = true;
        self.forget_own();
        self.plan.drop_automatic();
    }

    /// Le fichier est fini, ou l'utilisateur passe au suivant.
    pub(super) fn after_file(&mut self, asked: bool) {
        if !asked
            && self.state.player.repeat == RepeatMode::Track
            && let Some(track) = self.state.player.track.clone()
        {
            return self.play_file(track, Duration::ZERO);
        }
        self.refill();
        if self.plan.promised() || self.plan.is_empty() && self.aside && !self.ending {
            // Spotify attend, en pause sur le titre d'avant : son suivant est le bon.
            self.plan.skipped();
            self.stop_file();
            self.state.player.starting = true;
            return self.order(PageOrder::Next);
        }
        match self.plan.take() {
            Some(track) => self.step_to(track),
            None => self.rest_after_file(),
        }
    }

    fn rest_after_file(&mut self) {
        self.order(PageOrder::Pause);
        self.order(PageOrder::Seek { position: 0 });
        self.state.player.starting = false;
        self.change_player(|player| {
            player.paused = true;
            player.jump(Duration::ZERO);
        });
    }

    /// Passe à ce titre sans perdre la liste que Spotify tient en réserve.
    fn step_to(&mut self, track: Track) {
        let waiting = self.file() && self.aside;
        let Some(device) = self.device.clone().filter(|_| waiting && !track.is_local()) else { return self.play_one(track) };
        self.stop_file();
        self.state.player.starting = true;
        let (api, inputs) = (Arc::clone(&self.api), self.inputs.clone());
        self.spawn(async move {
            if api.enqueue(&device, &track.uri).await.is_err() {
                // Spotify a oublié ce lecteur pendant le fichier : on repart de ce titre.
                let _ = inputs.send(Input::PlayOne(track));
                return Ok(None);
            }
            tokio::time::sleep(QUEUE_SETTLE).await;
            Ok(Some(Input::Skip))
        });
    }

    /// Un titre choisi dans la file, quand un fichier est concerné. Faux si Spotify s'en charge seul.
    pub(super) fn jump_across(&mut self, id: u64) -> bool {
        if !self.file() && !self.plan.find(id).is_some_and(|item| item.track.is_local()) {
            return false;
        }
        if let Some(mut items) = self.plan.jump(id)
            && let Some(wanted) = items.pop()
        {
            // Ceux que Spotify a déjà reçus joueront à son retour.
            items.retain(|item| item.sent);
            self.plan.restore(items);
            self.step_to(wanted.track);
        }
        true
    }

    /// Le prochain de la file est un fichier : il ne se confie pas à Spotify.
    pub(super) fn file_next(&self) -> bool {
        self.plan.head().is_some_and(|item| item.track.is_local())
    }

    pub(super) fn play_file_next(&mut self) {
        if let Some(track) = self.plan.take() {
            self.play_one(track);
        }
    }

    /// « Précédent ». Faux si Spotify s'en charge.
    pub(super) fn back_own(&mut self) -> bool {
        if self.own.is_none() && !self.file() || !self.here() || self.idle() {
            return false;
        }
        let late = self.state.player.position_at(std::time::Instant::now()) > RESTART_AFTER;
        let before = self.own.as_ref().and_then(|own| match own.at.checked_sub(1) {
            None if own.repeat == RepeatMode::Context => Some(own.tracks.len() - 1),
            before => before,
        });
        match before.filter(|_| !late) {
            Some(at) => self.play_own_at(at),
            None => self.seek(Duration::ZERO),
        }
        true
    }

    /// Reprend un fichier là où il en était au dernier arrêt, avec la suite de sa page.
    pub(super) fn resume_file(&mut self, track: Track, context: Option<String>, position_ms: u64) {
        if !self.may_play_files() {
            return;
        }
        self.start_afresh(None);
        if context.as_deref() == Some(FILES) {
            let ordered = self.files.all().to_vec();
            if let Some(at) = ordered.iter().position(|known| known.uri == track.uri) {
                let (shuffle, repeat) = (false, RepeatMode::Off);
                self.own = Some(Own { tracks: ordered.clone(), ordered, context, at, next: at + 1, shuffle, repeat });
                self.refill();
            }
        }
        self.play_file(track, Duration::from_millis(position_ms));
    }

    fn shuffle_own(&mut self) {
        let Some(own) = &mut self.own else { return };
        if own.shuffle {
            let now = own.tracks[own.at].uri.clone();
            own.tracks.clone_from(&own.ordered);
            own.at = own.tracks.iter().position(|track| track.uri == now).unwrap_or(0);
            own.shuffle = false;
        } else {
            own.mix(own.at);
        }
        self.renew();
        self.show_own();
    }

    /// Faux si c'est à Spotify de répéter.
    pub(super) fn repeat_own(&mut self) -> bool {
        let Some(own) = &mut self.own else { return false };
        own.repeat = own.repeat.next();
        let mode = own.repeat;
        self.renew();
        self.show_own();
        // Un titre de Spotify répété se répète chez lui ; la liste, elle, est à nous.
        if !self.file()
            && let Some(device) = self.device.clone()
        {
            let api = Arc::clone(&self.api);
            let mode = if mode == RepeatMode::Track { mode } else { RepeatMode::Off };
            self.spawn(async move { api.repeat(&device, mode).await.map(|()| None) });
        }
        true
    }

    // --- Lecture aléatoire intelligente --------------------------------------------

    /// Bouton aléatoire : éteint, dans le désordre, puis avec des suggestions quand la liste s'y prête.
    pub(super) fn next_shuffle(&mut self) {
        let smart = self.state.smart.is_some() || std::mem::take(&mut self.mixing);
        if smart {
            self.leave_smart();
            return self.shuffle(false);
        }
        if self.own.is_some() {
            self.shuffle_own();
        } else if !self.state.player.shuffle {
            self.shuffle(true);
        } else if !self.go_smart() {
            self.shuffle(false);
        }
    }

    fn shuffle(&mut self, on: bool) {
        let before = self.state.player.shuffle;
        let inputs = self.inputs.clone();
        // Le bouton répond tout de suite ; il revient en arrière si Spotify refuse.
        self.state.player.shuffle = on;
        let asked = self.with_device(move |api, device| async move {
            let done = api.shuffle(&device, on).await;
            let _ = inputs.send(Input::Shuffled(on == done.is_ok()));
            done.map(|()| None)
        });
        if !asked {
            self.state.player.shuffle = before;
        }
    }

    /// Vrai si cette liste s'y prête : une playlist ou les titres likés, joués ici.
    fn smart_source(&self) -> Option<String> {
        if !self.state.session.preferences.smart_shuffle {
            return None;
        }
        let context = self.state.player.context.clone().filter(|_| self.here() && self.own.is_none() && !self.idle())?;
        (context == crate::spotify::LIKED || context.starts_with("spotify:playlist:")).then_some(context)
    }

    /// Demande des suggestions à glisser dans la liste en cours. Faux si elle ne s'y prête pas.
    pub(super) fn go_smart(&mut self) -> bool {
        let Some(context) = self.smart_source() else { return false };
        let (api, discover) = (Arc::clone(&self.api), Arc::clone(&self.discover));
        let current = self.state.player.track.clone();
        self.mixing = true;
        self.notify("Des suggestions se glissent dans ta liste…");
        self.spawn(async move {
            let tracks = whole_list(&api, &discover, &context).await.unwrap_or_default();
            let artist = current.as_ref().and_then(|track| track.artists.first());
            let seed = if context == crate::spotify::LIKED { current.as_ref().map(|track| track.uri.as_str()) } else { Some(&*context) };
            let ideas = discover.radio(seed.unwrap_or(&context), artist).await.unwrap_or_default();
            Ok(Some(Input::Smart { context, tracks, ideas }))
        });
        true
    }

    pub(super) fn smart_found(&mut self, context: String, tracks: Vec<Track>, ideas: Vec<Track>) {
        if !std::mem::take(&mut self.mixing) || self.smart_source().as_ref() != Some(&context) {
            return;
        }
        let known: HashSet<String> = tracks.iter().map(|track| track.uri.clone()).collect();
        let ideas: Vec<Track> = ideas.into_iter().filter(|track| self.allows(track) && !known.contains(&track.uri)).collect();
        let ordered: Vec<Track> = tracks.into_iter().filter(|track| self.allows(track)).collect();
        if ideas.is_empty() || ordered.is_empty() {
            self.notify("Pas de suggestion pour cette liste.");
            return self.shuffle(false);
        }
        let current = self.state.player.track.as_ref().filter(|track| !track.is_episode()).cloned();
        let mut rest: Vec<Track> = ordered.iter().filter(|track| !self.state.player.is_current(&track.uri)).cloned().collect();
        crate::random::shuffle(&mut rest);
        let mut added = HashSet::new();
        let mut ideas = ideas.into_iter();
        let mut mixed: Vec<Track> = current.into_iter().collect();
        for (at, track) in rest.into_iter().enumerate() {
            mixed.push(track);
            if (at + 1) % IDEA_EVERY == 0
                && let Some(idea) = ideas.next()
            {
                added.insert(idea.uri.clone());
                mixed.push(idea);
            }
        }
        // Une liste plus courte qu'un tour garde quand même une suggestion.
        if added.is_empty() {
            let idea = ideas.next();
            added.extend(idea.as_ref().map(|idea| idea.uri.clone()));
            mixed.extend(idea);
        }
        let repeat = self.state.player.repeat;
        self.own = Some(Own { tracks: mixed, ordered, context: Some(context), at: 0, next: 1, shuffle: true, repeat });
        self.state.smart = Some(Arc::new(added));
        self.renew();
        self.show_own();
        self.notify("Lecture aléatoire intelligente : des suggestions se mêlent à ta liste.");
    }

    /// Revient à la liste de Spotify, telle qu'il la déroule.
    fn leave_smart(&mut self) {
        if self.state.smart.is_some() {
            self.forget_own();
            self.plan.drop_automatic();
        }
    }
}

impl Own {
    /// Mélange tout, en gardant ce titre en premier.
    fn mix(&mut self, first: usize) {
        self.tracks.swap(0, first);
        crate::random::shuffle(&mut self.tracks[1..]);
        (self.at, self.shuffle) = (0, true);
    }
}

/// Vrai si Spotify ne pourrait pas lire toute cette liste.
pub(super) fn has_files(tracks: &[Track]) -> bool {
    tracks.iter().any(|track| track.playable && is_local(&track.uri))
}
