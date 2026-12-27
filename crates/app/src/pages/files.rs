//! La musique rangée sur cet ordinateur, et les dossiers où Unisson la cherche.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use eframe::egui::{Rect, Ui};
use unisson_core::model::{Card, Kind, Page, Track};
use unisson_core::{Command, FILES, LocalFiles, Remote};

use super::Chunks;
use super::collections::play_buttons;
use super::settings::Lines;
use crate::cards::page_head;
use crate::cx::Cx;
use crate::format::{count, long_duration};
use crate::icons;
use crate::side::facts;
use crate::theme::{ON_MUSIC, SOFT, music};
use crate::tracks::{Origin, Table};
use crate::widgets::{self, Tone, button, empty, menu_item, paint_icon, round_button, soft};

pub struct Files {
    tracks: Chunks<Track>,
    table: Table,
    seen: u64,
    picker: FolderPicker,
}

/// Vignette de « Fichiers locaux », comme celle des titres likés.
pub fn files_art(ui: &Ui, art: Rect, radius: f32, icon: f32) {
    ui.painter().rect_filled(art, radius, music());
    paint_icon(ui, art.center(), icons::HARD_DRIVE, icon, ON_MUSIC);
}

impl Files {
    pub fn new(cx: &Cx) -> Self {
        Self {
            tracks: Chunks::ready_with(&cx.core.local_files()),
            table: Table::default(),
            seen: cx.state.files,
            picker: FolderPicker::default(),
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        if std::mem::replace(&mut self.seen, cx.state.files) != cx.state.files {
            self.tracks = Chunks::ready_with(&cx.core.local_files());
        }
        let head = Card {
            kind: Kind::Playlist,
            id: String::new(),
            uri: FILES.to_owned(),
            name: "Fichiers locaux".to_owned(),
            detail: String::new(),
            image: None,
            date: String::new(),
        };
        let local = cx.state.session.preferences.local.clone();
        let tracks = &self.tracks.items;
        let total = Duration::from_millis(tracks.iter().map(|track| track.duration_ms).sum());
        let numbers = if tracks.is_empty() { Vec::new() } else { vec![count(tracks.len(), "titre"), long_duration(total)] };
        let table = &mut self.table;
        page_head(
            ui,
            cx,
            &head,
            "Sur cet ordinateur",
            |ui, _| soft(ui, &facts(&numbers)),
            |ui, cx| {
                if !local.on || tracks.is_empty() {
                    return;
                }
                play_buttons(ui, cx, tracks, Some(FILES));
                let more = round_button(ui, icons::ELLIPSIS, "Options des fichiers locaux", false, SOFT);
                widgets::menu(eframe::egui::Popup::menu(&more), |ui| {
                    if menu_item(ui, icons::FOLDER_OPEN, "Relire les dossiers", false) {
                        cx.send(Command::ScanFiles);
                    }
                    if menu_item(ui, icons::SETTINGS, "Choisir les dossiers", false) {
                        cx.go(super::Route::Settings);
                    }
                });
                ui.with_layout(eframe::egui::Layout::right_to_left(eframe::egui::Align::Center), |ui| table.tools(ui, cx));
            },
        );
        ui.add_space(10.0);
        if let Some(folder) = self.picker.poll(ui) {
            add_folder(cx, folder);
        }
        if !local.on {
            empty(
                ui,
                "Écoute aussi la musique de ton ordinateur",
                "Unisson lit les MP3, M4A, FLAC, OGG, Opus et WAV de tes dossiers Musique et Téléchargements. Rien n'est envoyé sur Internet.",
            );
            ui.add_space(8.0);
            ui.vertical_centered(|ui| {
                if button(ui, "Montrer ma musique", Tone::Main).clicked() {
                    cx.prefer(|preferences| preferences.local.on = true);
                }
            });
            return;
        }
        if self.tracks.items.is_empty() {
            if cx.state.scanning {
                return widgets::skeleton(ui, 8);
            }
            empty(ui, "Aucune musique trouvée", "Ajoute le dossier où tu la ranges, ou dépose-le sur cette fenêtre.");
            ui.add_space(8.0);
            ui.vertical_centered(|ui| self.picker.button(ui, Tone::Main));
            return;
        }
        // Tout est déjà là : il n'y a jamais de suite à demander.
        let core = cx.core;
        let load = |_| -> Remote<Page<Track>> { core.fetch(|_| async { Ok(Page { items: Vec::new(), total: 0, next: None }) }) };
        self.table.show(ui, cx, &mut self.tracks, Some(FILES), Origin::Elsewhere, load);
    }
}

fn add_folder(cx: &Cx, folder: PathBuf) {
    cx.prefer(|preferences| {
        preferences.local.on = true;
        if !preferences.local.folders.contains(&folder) {
            preferences.local.folders.push(folder);
        }
    });
}

/// Choix d'un dossier : dans la boîte de Windows, ou déposé sur la fenêtre.
#[derive(Default)]
pub struct FolderPicker(Option<Receiver<PathBuf>>);

impl FolderPicker {
    pub fn button(&mut self, ui: &mut Ui, tone: Tone) {
        #[cfg(windows)]
        if button(ui, "Ajouter un dossier", tone).clicked() {
            self.open(ui.ctx().clone(), || rfd::FileDialog::new().pick_folder());
        }
        #[cfg(not(windows))]
        let _ = (ui, tone, Self::open);
    }

    /// La boîte de Windows attend l'utilisateur : hors du fil de l'interface.
    fn open(&mut self, ctx: eframe::egui::Context, choose: fn() -> Option<PathBuf>) {
        let (sender, receiver) = channel();
        self.0 = Some(receiver);
        std::thread::spawn(move || {
            if let Some(folder) = choose() {
                let _ = sender.send(folder);
            }
            drop(sender);
            ctx.request_repaint();
        });
    }

    pub fn poll(&mut self, ui: &Ui) -> Option<PathBuf> {
        let dropped = ui.input(|input| input.raw.dropped_files.first().map(|file| file.path().to_owned()));
        if let Some(path) = dropped.filter(|path| path.is_dir()) {
            return Some(path);
        }
        let received = self.0.as_ref()?.try_recv();
        if received != Err(TryRecvError::Empty) {
            self.0 = None;
        }
        received.ok()
    }
}

pub fn settings(ui: &mut Ui, cx: &Cx, lines: &Lines, picker: &mut FolderPicker) {
    let now = &cx.state.session.preferences.local;
    let change = |change: &dyn Fn(&mut LocalFiles)| cx.prefer(|preferences| change(&mut preferences.local));
    lines.heading(ui, "Fichiers locaux");
    let found = cx.core.local_files().len();
    let detail = match (now.on, cx.state.scanning) {
        (true, true) => "Lecture des dossiers en cours.".to_owned(),
        (true, false) => format!("{} dans tes dossiers.", count(found, "titre")),
        (false, _) => "La musique de cet ordinateur rejoint ta bibliothèque. Rien n'est envoyé sur Internet.".to_owned(),
    };
    lines.switch(ui, "Afficher les fichiers locaux", &detail, now.on, || change(&|local| local.on = !local.on));
    if let Some(folder) = picker.poll(ui) {
        add_folder(cx, folder);
    }
    if !now.on {
        return;
    }
    lines.switch(ui, "Dossier Musique", "", now.music, || change(&|local| local.music = !local.music));
    lines.switch(ui, "Dossier Téléchargements", "", now.downloads, || change(&|local| local.downloads = !local.downloads));
    for folder in &now.folders {
        let name = folder.file_name().map_or_else(|| folder.display().to_string(), |name| name.to_string_lossy().into_owned());
        if lines.action(ui, &format!("Dossier {name}"), &folder.display().to_string(), "Retirer", Tone::Quiet) {
            change(&|local| local.folders.retain(|known| known != folder));
        }
    }
    lines.line(ui, "Autres dossiers", "Tu peux aussi déposer un dossier sur cette page.", |ui| picker.button(ui, Tone::Quiet));
    if lines.action(ui, "Relire les dossiers", "Unisson le fait aussi à chaque lancement.", "Relire", Tone::Quiet) {
        cx.send(Command::ScanFiles);
    }
}
