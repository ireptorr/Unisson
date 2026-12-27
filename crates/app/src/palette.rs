//! Recherche rapide : une page, une action ou un élément de la bibliothèque, sans la souris.

use eframe::egui::{Align2, Key, Modifiers, Rect, Role, ScrollArea, Sense, Ui, WidgetInfo, pos2, vec2};
use unisson_core::Command;
use unisson_core::model::{Card, Kind};

use crate::cards::{card_route, picture, play_card};
use crate::cx::{Ask, Cx, Mode};
use crate::dialogs::Dialog;
use crate::format::plain;
use crate::icons;
use crate::pages::Route;
use crate::pictures::Size;
use crate::side::Side;
use crate::sidebar::kind_name;
use crate::theme::{RAISED, SOFT, TEXT, body, strong};
use crate::widgets;

const ROW: f32 = 48.0;
const MOST: usize = 40;

#[derive(Default)]
pub struct Palette {
    text: String,
    chosen: usize,
}

enum Entry {
    Page(char, &'static str, Route),
    Act(char, &'static str, Act),
    Card(Card),
    Search(String),
}

#[derive(Clone, Copy)]
enum Act {
    Toggle,
    Next,
    Previous,
    Shuffle,
    Repeat,
    Like,
    Queue,
    Playing,
    People,
    Mini,
    Full,
    NewPlaylist,
    NewFolder,
    Shortcuts,
    Radio,
    Private,
}

fn actions() -> Vec<Entry> {
    let pages = [
        (icons::HOUSE, "Accueil", Route::Home),
        (icons::COMPASS, "Explorer", Route::Search),
        (icons::LIBRARY, "Ta bibliothèque", Route::Library),
        (icons::HEART, "Titres likés", Route::Liked),
        (icons::HARD_DRIVE, "Fichiers locaux", Route::Files),
        (icons::WAND_SPARKLES, "Conçu pour toi", Route::Mixes),
        (icons::TRENDING_UP, "Tendances", Route::Charts),
        (icons::BELL, "Nouveautés de tes artistes", Route::Releases),
        (icons::AUDIO_LINES, "DJ", Route::Dj),
        (icons::BLEND, "Blend", Route::Blends),
        (icons::TICKET, "Concerts", Route::Concerts),
        (icons::FLAME, "Tes plus écoutés", Route::Tops),
        (icons::HISTORY, "Écoutés récemment", Route::Recents),
        (icons::CHART_COLUMN, "Tes statistiques", Route::Stats),
        (icons::PODCAST, "Épisodes gardés", Route::Episodes),
        (icons::MIC_VOCAL, "Paroles", Route::Lyrics),
        (icons::HEADPHONES, "Jam", Route::Jam),
        (icons::USER_ROUND, "Profil", Route::Profile),
        (icons::SETTINGS, "Réglages", Route::Settings),
    ];
    let acts = [
        (icons::PLAY_FILLED, "Lecture ou pause", Act::Toggle),
        (icons::SKIP_FORWARD_FILLED, "Titre suivant", Act::Next),
        (icons::SKIP_BACK_FILLED, "Titre précédent", Act::Previous),
        (icons::SHUFFLE, "Lecture aléatoire", Act::Shuffle),
        (icons::REPEAT, "Répéter", Act::Repeat),
        (icons::HEART, "Liker le titre en cours", Act::Like),
        (icons::RADIO, "Radio du titre en cours", Act::Radio),
        (icons::LIST_MUSIC, "File d'attente", Act::Queue),
        (icons::DISC_3, "Lecture en cours", Act::Playing),
        (icons::USERS_ROUND, "Amis", Act::People),
        (icons::EYE_OFF, "Session privée", Act::Private),
        (icons::MINI, "Mini-lecteur", Act::Mini),
        (icons::MAXIMIZE, "Plein écran", Act::Full),
        (icons::PLUS, "Nouvelle playlist", Act::NewPlaylist),
        (icons::FOLDER_PLUS, "Nouveau dossier", Act::NewFolder),
        (icons::KEYBOARD, "Raccourcis clavier", Act::Shortcuts),
    ];
    let pages = pages.into_iter().map(|(icon, name, route)| Entry::Page(icon, name, route));
    pages.chain(acts.into_iter().map(|(icon, name, act)| Entry::Act(icon, name, act))).collect()
}

impl Entry {
    fn name(&self) -> &str {
        match self {
            Self::Page(_, name, _) | Self::Act(_, name, _) => name,
            Self::Card(card) => &card.name,
            Self::Search(text) => text,
        }
    }
}

/// Du plus proche au plus lointain : le début du nom, le début d'un mot, puis n'importe où.
fn rank(name: &str, words: &str) -> Option<u8> {
    let name = plain(name);
    if name.starts_with(words) {
        Some(0)
    } else if name.split(|letter: char| !letter.is_alphanumeric()).any(|word| word.starts_with(words)) {
        Some(1)
    } else {
        name.contains(words).then_some(2)
    }
}

fn found(cx: &Cx, text: &str) -> Vec<Entry> {
    let words = plain(text.trim());
    let shelf = cx.shelf;
    let cards = [Kind::Playlist, Kind::Artist, Kind::Album, Kind::Show, Kind::Book].into_iter().flat_map(|kind| &shelf.of(kind).items);
    if words.is_empty() {
        let recent = cx.state.recent.iter().filter_map(|uri| shelf.find(uri)).take(5).cloned().map(Entry::Card);
        return recent.chain(actions()).collect();
    }
    let mut ranked: Vec<(u8, Entry)> = actions().into_iter().filter_map(|entry| Some((rank(entry.name(), &words)?, entry))).collect();
    ranked.extend(cards.filter_map(|card| Some((rank(&card.name, &words)?, Entry::Card(card.clone())))));
    ranked.sort_by_key(|(rank, _)| *rank);
    ranked.truncate(MOST);
    ranked.into_iter().map(|(_, entry)| entry).chain(Some(Entry::Search(text.trim().to_owned()))).collect()
}

impl Palette {
    /// Vrai quand un choix a été fait.
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) -> bool {
        let (up, down, play) = ui.input_mut(|input| {
            (
                input.consume_key(Modifiers::NONE, Key::ArrowUp),
                input.consume_key(Modifiers::NONE, Key::ArrowDown),
                input.modifiers.command && input.key_pressed(Key::Enter),
            )
        });
        let before = self.text.clone();
        let width = ui.available_width();
        let (field, entered) =
            widgets::text_field(ui, &mut self.text, "Aller à", "Une page, une action, un élément de ta bibliothèque", width);
        if !field.has_focus() && !entered {
            field.request_focus();
        }
        if before != self.text {
            self.chosen = 0;
        }
        let entries = found(cx, &self.text);
        self.chosen = (self.chosen + usize::from(down)).saturating_sub(usize::from(up)).min(entries.len().saturating_sub(1));
        ui.add_space(8.0);
        let id = ui.scope_id().with("choix");
        let mut picked = (entered || play).then_some(self.chosen);
        ScrollArea::vertical().max_height(ROW * 8.0).min_scrolled_height(ROW * 8.0).auto_shrink([false, true]).show(ui, |ui| {
            let top = ui.cursor().top();
            #[allow(clippy::cast_precision_loss)]
            if up || down {
                let line = Rect::from_min_size(pos2(ui.cursor().left(), top + ROW * self.chosen as f32), vec2(10.0, ROW));
                ui.scroll_to_rect(line, None);
            }
            widgets::visible_rows(ui, entries.len(), ROW, |ui, index, rect| {
                let response = ui.interact(rect, id.with(index), Sense::click());
                if response.hovered() && ui.input(|input| input.pointer.is_moving()) {
                    self.chosen = index;
                }
                if index == self.chosen {
                    ui.painter().rect_filled(rect, 8, RAISED);
                }
                let entry = &entries[index];
                let center = pos2(rect.left() + 26.0, rect.center().y);
                let (icon, name, kind) = match entry {
                    Entry::Page(icon, name, _) => (*icon, (*name).to_owned(), "Page"),
                    Entry::Act(icon, name, _) => (*icon, (*name).to_owned(), "Action"),
                    Entry::Search(text) => (icons::SEARCH, format!("Chercher « {text} » sur Spotify"), ""),
                    Entry::Card(card) => (' ', card.name.clone(), kind_name(card.kind)),
                };
                if let Entry::Card(card) = entry {
                    picture(ui, cx, Rect::from_center_size(center, vec2(36.0, 36.0)), card, Size::Small, 6.0);
                } else {
                    widgets::paint_icon(ui, center, icon, 18.0, SOFT);
                }
                response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
                widgets::paint_line(ui, pos2(rect.left() + 58.0, center.y), &name, strong(14.5), TEXT, rect.width() - 160.0);
                let right = pos2(rect.right() - 14.0, center.y);
                ui.painter().text(right, Align2::RIGHT_CENTER, kind, body(13.0), SOFT);
                if response.clicked() {
                    picked = Some(index);
                }
            });
        });
        ui.add_space(6.0);
        widgets::hint(ui, "Entrée ouvre, Ctrl + Entrée lance la lecture.");
        let Some(entry) = picked.and_then(|index| entries.into_iter().nth(index)) else { return false };
        run(cx, entry, play);
        true
    }
}

fn run(cx: &mut Cx, entry: Entry, play: bool) {
    let act = match entry {
        Entry::Page(_, _, route) => return cx.go(route),
        Entry::Search(text) => return cx.asks.push(Ask::Search(text)),
        Entry::Card(card) if play => return play_card(cx, &card),
        Entry::Card(card) => return cx.go(card_route(&card)),
        Entry::Act(_, _, act) => act,
    };
    let state = std::sync::Arc::clone(&cx.state);
    let track = state.player.track.as_ref();
    match act {
        Act::Toggle => cx.send(Command::Toggle),
        Act::Next => cx.send(Command::Next),
        Act::Previous => cx.send(Command::Previous),
        Act::Shuffle => cx.send(Command::Shuffle),
        Act::Repeat => cx.send(Command::Repeat),
        Act::Like => {
            if let Some(track) = track.filter(|track| !track.is_local()) {
                cx.send(Command::Save { uri: track.uri.clone(), name: track.name.clone(), saved: state.player.saved != Some(true) });
            }
        }
        Act::Radio => {
            if let Some(track) = track.filter(|track| !track.is_episode() && !track.is_local()) {
                cx.send(Command::Radio(crate::tracks::radio_of(track)));
            }
        }
        Act::Private => cx.prefer(|preferences| preferences.private = !preferences.private),
        Act::Queue => cx.asks.push(Ask::Side(Side::Queue)),
        Act::Playing => cx.asks.push(Ask::Side(Side::Playing)),
        Act::People => cx.asks.push(Ask::Side(Side::People)),
        Act::Mini => cx.asks.push(Ask::Mode(Mode::Mini)),
        Act::Full => cx.asks.push(Ask::Mode(Mode::FullScreen)),
        Act::NewPlaylist => cx.open(Dialog::NewPlaylist(String::new())),
        Act::NewFolder => cx.open(Dialog::NewFolder { name: String::new(), item: None }),
        Act::Shortcuts => cx.open(Dialog::Shortcuts),
    }
}

#[cfg(test)]
mod tests {
    use super::rank;

    #[test]
    fn le_debut_du_nom_passe_devant() {
        assert_eq!(rank("Rock du soir", "rock"), Some(0));
        assert_eq!(rank("Vieux rock", "rock"), Some(1));
        assert_eq!(rank("Punkrocker", "rock"), Some(2));
        assert_eq!(rank("Réglages", "regl"), Some(0));
        assert_eq!(rank("Jazz", "rock"), None);
    }
}
