//! Ce que l'utilisateur écoute, calculé sur son ordinateur à partir de l'historique d'Unisson.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use chrono::{DateTime, Datelike, Days, Local, NaiveDate, Timelike};
use eframe::egui::{Align2, Rect, Role, Sense, Ui, WidgetInfo, pos2, vec2};
use unisson_core::Listen;
use unisson_core::model::{Card, Kind, Named, Track};

use super::Route;
use super::home::intro;
use crate::cards::picture;
use crate::cx::Cx;
use crate::format::{count, long_duration, today};
use crate::pictures::Size;
use crate::theme::{GROUND, LINE, SOFT, TEXT, body, mix, music, strong, title};
use crate::tracks::{List, Origin};
use crate::widgets::{self, bar, chip, empty, heading, page_title};

const TOP: usize = 10;
/// Durée couverte, en jours. `None` : depuis le début.
const PERIODS: [(Option<u64>, &str); 4] = [(Some(7), "7 jours"), (Some(30), "30 jours"), (Some(365), "1 an"), (None, "Depuis le début")];

#[derive(Default)]
struct Figures {
    total: Duration,
    listens: usize,
    tracks: usize,
    artists: usize,
    /// Jours de suite avec de la musique, jusqu'à aujourd'hui ou hier.
    streak: usize,
    hours: [Duration; 24],
    days: [Duration; 7],
    top_artists: Vec<(Card, Duration)>,
    top_tracks: Vec<Track>,
    notes: Vec<String>,
}

fn figures(listens: &[Listen], since: Option<NaiveDate>, today: NaiveDate) -> Figures {
    let mut found = Figures::default();
    let mut tracks: HashMap<&str, (usize, &Listen)> = HashMap::new();
    let mut artists: HashMap<&str, (Duration, &Named, Option<&String>)> = HashMap::new();
    let mut dates = HashSet::new();
    for listen in listens {
        let Some(at) = i64::try_from(listen.at).ok().and_then(DateTime::from_timestamp_millis) else { continue };
        let at = at.with_timezone(&Local);
        if since.is_some_and(|since| at.date_naive() < since) {
            continue;
        }
        let heard = Duration::from_millis(listen.heard_ms);
        found.total += heard;
        found.listens += 1;
        found.hours[at.hour() as usize % 24] += heard;
        found.days[at.weekday().num_days_from_monday() as usize] += heard;
        dates.insert(at.date_naive());
        tracks.entry(&listen.uri).or_insert((0, listen)).0 += 1;
        for artist in &listen.artists {
            artists.entry(&artist.name).or_insert((Duration::ZERO, artist, listen.image.as_ref())).0 += heard;
        }
    }
    (found.tracks, found.artists) = (tracks.len(), artists.len());
    let first = if dates.contains(&today) { 0 } else { 1 };
    found.streak = (first..).map_while(|back| today.checked_sub_days(Days::new(back)).filter(|date| dates.contains(date))).count();

    let mut artists: Vec<_> = artists.into_values().collect();
    artists.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
    found.top_artists = artists
        .into_iter()
        .take(TOP)
        .map(|(heard, artist, image)| {
            let id = artist.id.clone().unwrap_or_default();
            let card = Card {
                kind: Kind::Artist,
                uri: format!("spotify:artist:{id}"),
                id,
                name: artist.name.clone(),
                detail: String::new(),
                image: image.cloned(),
                date: String::new(),
            };
            (card, heard)
        })
        .collect();
    let mut tracks: Vec<_> = tracks.into_values().collect();
    tracks.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
    for (times, listen) in tracks.into_iter().take(TOP) {
        found.top_tracks.push(listen.track());
        found.notes.push(count(times, "écoute"));
    }
    found
}

#[derive(Default)]
pub struct Stats {
    period: usize,
    made: Option<(usize, u64, NaiveDate)>,
    figures: Figures,
}

impl Stats {
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        page_title(ui, "Tes statistiques");
        intro(ui, "Calculées sur ton ordinateur, à partir de ce que tu écoutes dans Unisson. Rien ne part ailleurs.");
        bar(ui, |ui| {
            for (index, (_, label)) in PERIODS.iter().enumerate() {
                if chip(ui, label, self.period == index).clicked() {
                    self.period = index;
                }
            }
        });
        let today = today();
        let of = (self.period, cx.state.listened, today);
        if self.made != Some(of) {
            self.made = Some(of);
            let since = PERIODS[self.period].0.and_then(|days| today.checked_sub_days(Days::new(days - 1)));
            self.figures = figures(&cx.core.listens(), since, today);
        }
        let figures = &self.figures;
        if figures.listens == 0 {
            let text = if cx.state.session.preferences.keep_listens {
                "Écoute quelques titres dans Unisson : tes chiffres se rempliront tout seuls."
            } else {
                "L'historique est coupé. Tu peux le rallumer dans les réglages."
            };
            empty(ui, "Pas encore de chiffres", text);
            return;
        }
        ui.add_space(10.0);
        tiles(
            ui,
            cx,
            &[
                (long_duration(figures.total), "d'écoute"),
                (figures.listens.to_string(), "titres lancés"),
                (figures.tracks.to_string(), "titres différents"),
                (figures.artists.to_string(), "artistes"),
                (count(figures.streak, "jour"), "de suite en musique"),
            ],
        );
        heading(ui, "À quelle heure tu écoutes");
        let hours: Vec<String> = (0..24).map(|hour| format!("{hour} h")).collect();
        columns(ui, cx, "heures", &figures.hours, &hours, 3);
        heading(ui, "Quels jours");
        let days = ["lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi", "dimanche"].map(str::to_owned);
        columns(ui, cx, "jours", &figures.days, &days, 1);

        heading(ui, "Tes artistes");
        artists(ui, cx, &figures.top_artists);
        heading(ui, "Tes titres");
        let list = List {
            salt: "titres",
            tracks: &figures.top_tracks,
            context: None,
            numbered: true,
            origin: Origin::Elsewhere,
            sortable: false,
            revision: cx.state.listened,
            notes: Some(&figures.notes),
        };
        list.show(ui, cx);
    }
}

fn tiles(ui: &mut Ui, cx: &Cx, all: &[(String, &str)]) {
    const GAP: f32 = 12.0;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let front = ((ui.available_width() / 170.0) as usize).clamp(2, all.len());
    #[allow(clippy::cast_precision_loss)]
    let width = (ui.available_width() + GAP) / front as f32 - GAP;
    widgets::visible_rows(ui, all.len().div_ceil(front), 92.0 + GAP, |ui, line, rect| {
        for (column, (value, text)) in all.iter().skip(line * front).take(front).enumerate() {
            #[allow(clippy::cast_precision_loss)]
            let left = rect.left() + (width + GAP) * column as f32;
            let tile = Rect::from_min_size(pos2(left, rect.top()), vec2(width, 92.0));
            ui.painter().rect_filled(tile, 14, mix(cx.look.panel, GROUND, 0.55));
            widgets::paint_line(ui, pos2(left + 18.0, tile.top() + 36.0), value, title(24.0), TEXT, width - 28.0);
            widgets::paint_line(ui, pos2(left + 18.0, tile.top() + 65.0), text, body(13.5), SOFT, width - 28.0);
        }
    });
}

/// Barres verticales, une teinte, l'étiquette de la plus haute, le détail au survol.
fn columns(ui: &mut Ui, cx: &Cx, salt: &str, values: &[Duration], names: &[String], every: usize) {
    const HEIGHT: f32 = 118.0;
    let (_, rect) = ui.allocate_space(vec2(ui.available_width().min(820.0), HEIGHT + 24.0));
    let most = values.iter().max().copied().unwrap_or_default().as_secs_f32().max(1.0);
    #[allow(clippy::cast_precision_loss)]
    let step = rect.width() / values.len() as f32;
    let base = rect.top() + HEIGHT;
    let id = ui.scope_id().with(salt);
    ui.painter().hline(rect.x_range(), base, eframe::egui::Stroke::new(1.0, LINE));
    for (index, value) in values.iter().enumerate() {
        #[allow(clippy::cast_precision_loss)]
        let left = rect.left() + step * index as f32;
        let cell = Rect::from_min_max(pos2(left, rect.top()), pos2(left + step, rect.bottom()));
        let response = ui.interact(cell, id.with(index), Sense::hover());
        let spoken = format!("{} : {}", names[index], long_duration(*value));
        response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &spoken));
        let height = value.as_secs_f32() / most * (HEIGHT - 22.0);
        if height > 0.0 {
            let column = Rect::from_min_max(pos2(left + 2.0, base - height.max(3.0)), pos2(left + step - 2.0, base));
            let radius = eframe::egui::CornerRadius { nw: 4, ne: 4, sw: 0, se: 0 };
            let color = if response.hovered() { mix(music(), TEXT, 0.4) } else { mix(cx.look.panel, music(), 0.8) };
            ui.painter().rect_filled(column.with_max_x(column.right().min(column.left() + 64.0)), radius, color);
        }
        if index % every == 0 {
            ui.painter().text(pos2(left + 2.0, base + 14.0), Align2::LEFT_CENTER, &names[index], body(12.5), SOFT);
        }
        if value.as_secs_f32() >= most {
            ui.painter().text(pos2(left + 2.0, base - height - 10.0), Align2::LEFT_CENTER, long_duration(*value), strong(12.5), TEXT);
        }
        response.on_hover_text(spoken);
    }
}

/// Artistes avec une barre de la durée d'écoute de chacun.
fn artists(ui: &mut Ui, cx: &mut Cx, list: &[(Card, Duration)]) {
    let most = list.first().map_or(1.0, |(_, heard)| heard.as_secs_f32().max(1.0));
    let id = ui.scope_id().with("artistes");
    widgets::visible_rows(ui, list.len(), 52.0, |ui, index, rect| {
        let (card, heard) = &list[index];
        let y = rect.center().y;
        ui.painter().text(pos2(rect.left() + 26.0, y), Align2::RIGHT_CENTER, index + 1, body(14.0), SOFT);
        picture(ui, cx, Rect::from_center_size(pos2(rect.left() + 58.0, y), vec2(38.0, 38.0)), card, Size::Small, 19.0);
        let left = rect.left() + 90.0;
        let room = (rect.width() * 0.32).max(120.0);
        let route = (!card.id.is_empty()).then(|| Route::Artist(card.id.clone()));
        widgets::links(ui, cx, pos2(left, y), room, 14.5, id.with(index), &[(&card.name, route)]);
        let start = left + room + 14.0;
        let width = (rect.right() - start - 100.0).max(20.0) * heard.as_secs_f32() / most;
        let line = Rect::from_min_size(pos2(start, y - 5.0), vec2(width.max(4.0), 10.0));
        ui.painter().rect_filled(line, 4, mix(cx.look.panel, music(), 0.8));
        ui.painter().text(pos2(line.right() + 10.0, y), Align2::LEFT_CENTER, long_duration(*heard), body(13.0), SOFT);
    });
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;

    fn listen(day: u32, hour: u32, name: &str, artist: &str, minutes: u64) -> Listen {
        let at = Local.with_ymd_and_hms(2026, 3, day, hour, 0, 0).unwrap().timestamp_millis();
        let track = Track {
            uri: format!("spotify:track:{name}"),
            name: name.to_owned(),
            artists: vec![Named { id: Some(artist.to_owned()), name: artist.to_owned() }],
            ..Track::default()
        };
        Listen::new(&track, u64::try_from(at).unwrap(), minutes * 60_000)
    }

    #[test]
    fn compte_les_minutes_les_preferes_et_les_jours_de_suite() {
        let today = NaiveDate::from_ymd_opt(2026, 3, 10).unwrap();
        let listens =
            [listen(1, 9, "vieux", "Zed", 60), listen(8, 9, "a", "Ana", 3), listen(9, 22, "a", "Ana", 3), listen(9, 22, "b", "Bob", 4)];
        let week = figures(&listens, today.checked_sub_days(Days::new(6)), today);
        assert_eq!((week.listens, week.tracks, week.artists, week.streak), (3, 2, 2, 2));
        assert_eq!(week.total, Duration::from_secs(600));
        assert_eq!(week.hours[22], Duration::from_secs(420));
        assert_eq!(week.top_artists[0].0.name, "Ana");
        assert_eq!((week.top_tracks[0].name.as_str(), week.notes[0].as_str()), ("a", "2 écoutes"));
        assert_eq!(figures(&listens, None, today).top_artists[0].0.name, "Zed");
    }
}
