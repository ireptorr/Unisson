//! Podcasts, livres audio et épisodes.

use std::time::Duration;

use eframe::egui::{Align2, CursorIcon, Id, Popup, Rect, Role, Sense, Ui, WidgetInfo, pos2, vec2};
use unisson_core::model::{Card, Episode, Kind, Page, Show as Data};
use unisson_core::{Command, Remote};

use super::Chunks;
use super::collections::{Saved, more_menu};
use crate::cards::page_head;
use crate::cx::Cx;
use crate::format::{count, long_duration};
use crate::icons;
use crate::pictures::Size;
use crate::side::{about, date, facts};
use crate::theme::{LINE, RAISED, SOFT, TEXT, body, music, quick, strong};
use crate::tracks::track_menu;
use crate::widgets::{self, IconButton, Tone, button, empty, heading, loaded, menu, menu_item, page_title};

const ROW: f32 = 112.0;
/// Au-delà, le texte de présentation se déplie à la demande.
const SHORT_ABOUT: usize = 320;

pub struct Show {
    id: String,
    kind: Kind,
    data: Remote<Data>,
    episodes: Chunks<Episode>,
    saved: Saved,
    unfolded: bool,
    only: Only,
    oldest: bool,
}

/// Épisodes à montrer.
#[derive(Clone, Copy, PartialEq)]
enum Only {
    All,
    Unplayed,
    Started,
}

impl Show {
    pub fn new(cx: &Cx, id: &str, book: bool) -> Self {
        let kind = if book { Kind::Book } else { Kind::Show };
        let wanted = id.to_owned();
        Self {
            id: id.to_owned(),
            kind,
            data: cx.core.fetch(move |api| async move { api.show(&wanted, kind).await }),
            episodes: Chunks::default(),
            // Pour la bibliothèque, un livre audio est rangé avec les podcasts.
            saved: Saved::new(cx, format!("spotify:{}:{id}", if book { "audiobook" } else { "show" })),
            unfolded: false,
            only: Only::All,
            oldest: false,
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let Self { data, episodes: list, saved, unfolded, kind, only, oldest, .. } = self;
        let book = *kind == Kind::Book;
        let retry = loaded(ui, data, |ui, show| {
            let card = &show.card;
            let number = count(show.episodes as usize, if book { "chapitre" } else { "épisode" });
            let meta = facts(&[card.detail.clone(), number]);
            page_head(
                ui,
                cx,
                card,
                if book { "Livre audio" } else { "Podcast" },
                |ui, _| widgets::soft(ui, &meta),
                |ui, cx| {
                    // Reprendre là où l'on s'est arrêté, sinon commencer au plus récent ou au premier chapitre.
                    let next = list.items.iter().find(|episode| !episode.finished && episode.position_ms > 0).or(list.items.first());
                    if let Some(next) = next
                        && button(ui, if next.position_ms > 0 { "Reprendre" } else { "Lire" }, Tone::Main).clicked()
                    {
                        play(cx, next, Some(&card.uri));
                    }
                    if book {
                        saved.keep(ui, cx, card)
                    } else {
                        saved.follow(ui, cx, card)
                    }
                    more_menu(ui, cx, card, |_, _| {});
                },
            );
            ui.add_space(14.0);
            let long = show.about.chars().count() > SHORT_ABOUT;
            if long && !*unfolded {
                about(ui, &format!("{}…", show.about.chars().take(SHORT_ABOUT).collect::<String>().trim_end()));
            } else {
                about(ui, &show.about);
            }
            if long && button(ui, if *unfolded { "Voir moins" } else { "Voir plus" }, Tone::Quiet).clicked() {
                *unfolded = !*unfolded;
            }
            heading(ui, if book { "Chapitres" } else { "Épisodes" });
            let core = cx.core;
            let load = |at| {
                let card = card.clone();
                core.fetch(move |api| async move { api.episodes(&card, at).await })
            };
            if list.show(ui, load) {
                if !book {
                    sorting(ui, only, oldest);
                }
                if *only != Only::All || *oldest {
                    // Trier demande de tout avoir : le reste ne se charge que dans ce cas.
                    list.load_everything();
                }
                let wanted = |episode: &&Episode| match only {
                    Only::All => true,
                    Only::Unplayed => !episode.finished,
                    Only::Started => !episode.finished && episode.position_ms > 0,
                };
                let mut shown: Vec<Episode> = list.items.iter().filter(wanted).cloned().collect();
                if *oldest {
                    shown.reverse();
                }
                if shown.is_empty() && list.complete() && *only != Only::All {
                    empty(ui, "Aucun épisode ici", "Regarde dans « Tous ».");
                }
                episodes(ui, cx, "épisodes", &shown, Some(card));
                list.more(ui, load);
            }
        });
        if retry {
            *self = Self::new(cx, &self.id, book);
        }
    }
}

fn sorting(ui: &mut Ui, only: &mut Only, oldest: &mut bool) {
    ui.horizontal(|ui| {
        for (choice, text) in [(Only::All, "Tous"), (Only::Unplayed, "Non écoutés"), (Only::Started, "En cours")] {
            if widgets::chip(ui, text, *only == choice).clicked() {
                *only = choice;
            }
        }
        ui.add_space(10.0);
        if widgets::chip(ui, "Du plus ancien au plus récent", *oldest).clicked() {
            *oldest = !*oldest;
        }
    });
    ui.add_space(8.0);
}

pub fn play(cx: &Cx, episode: &Episode, context: Option<&str>) {
    let track = &episode.track;
    // Un épisode seul se lit dans son podcast : la suite s'enchaîne.
    let show = track.album.as_ref().and_then(|show| show.id.as_ref()).map(|id| format!("spotify:show:{id}"));
    let position = Duration::from_millis(if episode.finished { 0 } else { episode.position_ms });
    if let Some(context) = context.map(str::to_owned).or(show) {
        cx.send(Command::PlayFrom { track: track.clone(), context, position });
    } else {
        cx.send(Command::Play { tracks: [track.clone()].into(), start: 0, context: None });
    }
}

/// `show` : leur podcast, dont le nom et l'image sont alors déjà à l'écran.
pub fn episodes(ui: &mut Ui, cx: &mut Cx, salt: &str, list: &[Episode], show: Option<&Card>) {
    let id = ui.scope_id().with(salt);
    widgets::visible_rows(ui, list.len(), ROW, |ui, index, rect| {
        row(ui, cx, rect, id.with(index), &list[index], show);
    });
}

fn row(ui: &mut Ui, cx: &mut Cx, rect: Rect, id: Id, episode: &Episode, show: Option<&Card>) {
    let track = &episode.track;
    let current = cx.state.player.is_current(&track.uri);
    let playing = current && !cx.state.player.paused;
    let frame = rect.shrink2(vec2(0.0, 3.0));
    let area = ui.interact(frame, id, Sense::CLICK);
    let hover = ui.ctx().animate_bool_with_time(id.with("survol"), area.contains_pointer(), quick());
    if hover > 0.0 {
        ui.painter().rect_filled(frame, 12, RAISED.gamma_multiply(0.75 * hover));
    }
    if !track.playable {
        ui.set_opacity(0.45);
    }
    let art = Rect::from_center_size(pos2(frame.left() + 52.0, frame.center().y), vec2(84.0, 84.0));
    let start = ui.interact(art, id.with("lire"), if track.playable { Sense::click() } else { Sense::hover() });
    start.widget_info(|| WidgetInfo::labeled(Role::Button, track.playable, format!("Lire {}", track.name)));
    widgets::cover(ui, cx, art, track.image.as_deref(), Size::Medium, 8.0);
    if track.playable && (area.contains_pointer() || start.has_focus() || playing) {
        ui.painter().rect_filled(art, 8, eframe::egui::Color32::from_black_alpha(130));
        widgets::paint_icon(ui, art.center(), if playing { icons::PAUSE_FILLED } else { icons::PLAY_FILLED }, 24.0, TEXT);
    }
    widgets::focus_ring(ui, &start, art, 8);

    let left = art.right() + 18.0;
    let width = frame.right() - left - 52.0;
    widgets::paint_line(ui, pos2(left, frame.top() + 18.0), &track.name, strong(15.0), if current { music() } else { TEXT }, width);
    if let Some(page) = track.uri.strip_prefix("spotify:episode:") {
        let open = Rect::from_min_size(pos2(left, frame.top() + 8.0), vec2(width, 58.0));
        let open = ui.interact(open, id.with("page"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        open.widget_info(|| WidgetInfo::labeled(Role::Link, true, format!("Voir {}", track.name)));
        if open.clicked() {
            cx.go(super::Route::Episode(page.to_owned()));
        }
    }
    let words = widgets::rows(ui, &episode.about, body(13.0), SOFT, width, 2);
    ui.painter().galley(pos2(left, frame.top() + 31.0), words, SOFT);

    let total = Duration::from_millis(track.duration_ms);
    let here = if current { cx.state.player.position } else { Duration::from_millis(episode.position_ms) };
    let started = !episode.finished && here > Duration::from_secs(5);
    let length = if episode.finished {
        "Terminé".to_owned()
    } else if started {
        format!("encore {}", long_duration(total.saturating_sub(here)))
    } else {
        long_duration(total)
    };
    let source = if show.is_none() { track.artist_names() } else { String::new() };
    let line = facts(&[source, date(&episode.date), length]);
    let y = frame.bottom() - 17.0;
    let used = widgets::paint_line(ui, pos2(left, y), &line, body(13.0), SOFT, width - 130.0);
    if started && !total.is_zero() {
        let bar = Rect::from_center_size(pos2(left + used + 66.0, y), vec2(100.0, 4.0));
        ui.painter().rect_filled(bar, 2, LINE);
        let share = (here.as_secs_f32() / total.as_secs_f32()).clamp(0.0, 1.0);
        ui.painter().rect_filled(bar.with_max_x(bar.left() + bar.width() * share), 2, music());
    } else if episode.finished {
        ui.painter().text(pos2(left + used + 14.0, y), Align2::CENTER_CENTER, icons::CIRCLE_CHECK, crate::theme::icon(14.0), music());
    }
    ui.set_opacity(1.0);

    let more = IconButton::new(icons::ELLIPSIS, &format!("Options pour {}", track.name)).show(
        ui,
        pos2(frame.right() - 24.0, frame.center().y),
        id.with("options"),
    );
    let mut content = |ui: &mut Ui| {
        if episode.position_ms > 0 && menu_item(ui, icons::SKIP_BACK_FILLED, "Reprendre du début", false) {
            play(cx, &Episode { position_ms: 0, ..episode.clone() }, show.map(|show| show.uri.as_str()));
        }
        track_menu(ui, cx, track);
    };
    menu(Popup::menu(&more), &mut content);
    menu(Popup::context_menu(&area), &mut content);
    if start.on_hover_cursor(CursorIcon::PointingHand).clicked() || (track.playable && area.double_clicked()) {
        if current {
            cx.send(Command::Toggle);
        } else {
            play(cx, episode, show.map(|show| show.uri.as_str()));
        }
    }
}

/// Épisodes gardés, tous podcasts confondus.
#[derive(Default)]
pub struct Episodes {
    list: Chunks<Episode>,
    seen: Option<u64>,
}

impl Episodes {
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        page_title(ui, "Épisodes gardés");
        if self.seen.replace(cx.state.library).is_some_and(|seen| seen != cx.state.library) {
            self.list.reload();
        }
        let core = cx.core;
        let load = |at| -> Remote<Page<Episode>> { core.fetch(move |api| async move { api.saved_episodes(at).await }) };
        if !self.list.show(ui, load) {
            return;
        }
        if self.list.items.is_empty() {
            return empty(ui, "Aucun épisode gardé", "Dans le menu d'un épisode, choisis « Garder l'épisode » pour l'écouter plus tard.");
        }
        episodes(ui, cx, "gardés", &self.list.items, None);
        self.list.more(ui, load);
    }
}
