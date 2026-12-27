//! Les concerts : près d'une ville, par date et par genre, puis la page de chacun avec ses billets.

use chrono::{Datelike, Days, NaiveDate};
use eframe::egui::{Align2, Color32, CursorIcon, Direction, Id, OpenUrl, Rect, Response, Role, Sense, Shape, Ui, WidgetInfo, pos2, vec2};
use unisson_core::{
    Command, Concert as Data, ConcertFilter, ConcertGroup, ConcertPage, ConcertPlace, Concerts as Found, Offer, Place, Remote,
    SpotifyJamStep,
};

use super::Route;
use super::home::connect_for;
use crate::cards::{big_name, cards, rail};
use crate::cx::Cx;
use crate::dialogs::Dialog;
use crate::format::{big, event_date, event_day, event_time, short_month, today};
use crate::icons;
use crate::pictures::Size;
use crate::side::facts;
use crate::theme::{DANGER, RAISED, SOFT, TEXT, body, music, quick, strong, title};
use crate::widgets::{self, Tone, button, button_enabled, chip, choice, empty, heading, loaded, page_title, paint_line, pill, text_field};

const ROW: f32 = 76.0;
/// Genres montrés avant « Plus de genres », les plus proches des goûts du compte d'abord.
const GENRES: usize = 10;
/// Dates d'un artiste montrées d'abord.
const DATES: usize = 5;
const RADIUS: [(u32, &str); 5] = [(25, "25 km"), (50, "50 km"), (100, "100 km"), (200, "200 km"), (500, "500 km")];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum When {
    #[default]
    Any,
    Today,
    Weekend,
    Week,
    Month,
    Quarter,
}

const WHENS: [(When, &str); 6] = [
    (When::Any, "Toutes les dates"),
    (When::Today, "Aujourd'hui"),
    (When::Weekend, "Ce week-end"),
    (When::Week, "7 prochains jours"),
    (When::Month, "30 prochains jours"),
    (When::Quarter, "3 prochains mois"),
];

impl When {
    fn dates(self, today: NaiveDate) -> Option<(String, String)> {
        let (first, last) = match self {
            Self::Any => return None,
            Self::Today => (0, 0),
            // Du vendredi au dimanche, ou ce qu'il en reste.
            Self::Weekend => {
                let day = u64::from(today.weekday().num_days_from_monday());
                (4_u64.saturating_sub(day), 6 - day)
            }
            Self::Week => (0, 7),
            Self::Month => (0, 30),
            Self::Quarter => (0, 91),
        };
        let day = |after| (today + Days::new(after)).to_string();
        Some((day(first), day(last)))
    }
}

/// Vrai quand la connexion des Jams permet de lire les pages de Spotify.
pub fn connected(cx: &Cx) -> bool {
    matches!(cx.state.spotify_jam.step, SpotifyJamStep::Ready | SpotifyJamStep::Busy)
}

fn invite(ui: &mut Ui, cx: &mut Cx) {
    connect_for(ui, cx, icons::TICKET, "Vois les concerts près de chez toi", "Spotify ne les donne qu'à la connexion des Jams.");
}

pub struct Concerts {
    spot: Option<Remote<ConcertPlace>>,
    chosen: Option<Place>,
    when: When,
    genres: Vec<String>,
    every_genre: bool,
    asked: Option<Asked>,
}

/// Une recherche en cours, puis les suites demandées en défilant.
struct Asked {
    filter: ConcertFilter,
    found: Remote<Found>,
    count: Remote<u64>,
    /// Ce que les suites ont ajouté.
    rest: Vec<Data>,
    next: Option<String>,
    more: Option<Remote<Found>>,
    started: bool,
}

impl Asked {
    fn new(cx: &Cx, filter: ConcertFilter) -> Self {
        let (one, other) = (filter.clone(), filter.clone());
        Self {
            filter,
            found: cx.core.discover(|discover| async move { discover.concerts(one, None).await }),
            count: cx.core.discover(|discover| async move { discover.count_concerts(other).await }),
            rest: Vec::new(),
            next: None,
            more: None,
            started: false,
        }
    }

    /// Demande la suite quand la fin de la liste approche.
    fn follow(&mut self, ui: &mut Ui, cx: &Cx, first: &Found) {
        if !std::mem::replace(&mut self.started, true) {
            self.next.clone_from(&first.next);
        }
        match self.more.as_ref().map(Remote::get) {
            Some(Some(Ok(more))) => {
                let known = |concert: &Data| first.all.iter().chain(&self.rest).any(|known| known.id == concert.id);
                let new: Vec<Data> = more.all.iter().filter(|concert| !known(concert)).cloned().collect();
                // Une page qui n'apprend rien : la liste tournerait en rond.
                self.next = more.next.clone().filter(|_| !new.is_empty());
                self.rest.extend(new);
                self.more = None;
            }
            Some(Some(Err(failure))) => {
                if widgets::failed(ui, &failure) {
                    self.more = None;
                }
            }
            Some(None) => widgets::skeleton(ui, 2),
            None => {
                if let Some(next) = self.next.clone().filter(|_| ui.cursor().top() < ui.clip_rect().bottom() + 500.0) {
                    let filter = self.filter.clone();
                    self.more = Some(cx.core.discover(|discover| async move { discover.concerts(filter, Some(next)).await }));
                }
            }
        }
    }
}

impl Concerts {
    pub fn new(cx: &Cx) -> Self {
        Self {
            spot: None,
            chosen: cx.state.session.preferences.concert_place.clone(),
            when: When::default(),
            genres: Vec::new(),
            every_genre: false,
            asked: None,
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        page_title(ui, "Concerts");
        if !connected(cx) {
            ui.add_space(8.0);
            return invite(ui, cx);
        }
        let wanted = cx.state.session.preferences.concert_place.clone();
        if self.chosen != wanted {
            *self = Self { when: self.when, ..Self::new(cx) };
        }
        let spot = self.spot.get_or_insert_with(|| cx.core.discover(|discover| async move { discover.concert_place(wanted).await }));
        let spot = match spot.get() {
            None => return widgets::skeleton(ui, 8),
            Some(Err(failure)) => {
                if widgets::failed(ui, &failure) {
                    self.spot = None;
                }
                return;
            }
            Some(Ok(spot)) => spot,
        };
        self.filters(ui, cx, &spot);
        let Some(place) = spot.place.clone() else {
            return empty(ui, "Dis-moi où chercher", "Ton compte Spotify n'a pas de ville. Choisis-en une pour voir les concerts.");
        };
        let radius = cx.state.session.preferences.concert_radius;
        let filter = ConcertFilter { place: Some(place), radius, dates: self.when.dates(today()), genres: self.genres.clone() };
        if self.asked.as_ref().is_none_or(|asked| asked.filter != filter) {
            self.asked = Some(Asked::new(cx, filter));
        }
        let Some(asked) = &mut self.asked else { return };
        let remote = asked.found.clone();
        let retry = loaded(ui, &remote, |ui, found| {
            if found.groups.is_empty() && found.all.is_empty() {
                return empty(ui, "Aucun concert ici", "Élargis la distance, les dates ou les genres.");
            }
            for group in &found.groups {
                heading(ui, &group_name(group));
                shelf(ui, cx, &group.key, &group.concerts);
            }
            if !found.all.is_empty() {
                let count = asked.count.get().and_then(Result::ok).map(|count| format!(" · {}", big(*count))).unwrap_or_default();
                heading(ui, &format!("Tous les concerts{count}"));
                rows(ui, cx, "tous", &found.all);
                rows(ui, cx, "suite", &asked.rest);
            }
            asked.follow(ui, cx, found);
        });
        if retry {
            self.asked = None;
        }
    }

    fn filters(&mut self, ui: &mut Ui, cx: &mut Cx, spot: &ConcertPlace) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
            let name = spot.place.as_ref().map_or("Choisir une ville", |place| place.name.as_str());
            let response = pill(ui, icons::MAP_PIN, name);
            response.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("Ville : {name}")));
            if response.clicked() {
                cx.open(Dialog::ConcertPlace(PlaceSearch::default()));
            }
            ui.add_space(4.0);
            ui.vertical(|ui| {
                ui.add_space(3.0);
                ui.horizontal(|ui| {
                    let radius = cx.state.session.preferences.concert_radius;
                    if let Some(radius) = choice(ui, "Distance", radius, &RADIUS) {
                        cx.prefer(|preferences| preferences.concert_radius = radius);
                    }
                    if let Some(when) = choice(ui, "Dates", self.when, &WHENS) {
                        self.when = when;
                    }
                });
            });
        });
        if spot.genres.is_empty() {
            return;
        }
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
            if chip(ui, "Tous les genres", self.genres.is_empty()).clicked() {
                self.genres.clear();
            }
            let shown = if self.every_genre { spot.genres.len() } else { GENRES };
            for genre in spot.genres.iter().take(shown) {
                let on = self.genres.contains(&genre.uri);
                if chip(ui, &capital(&genre.name), on).clicked() {
                    if on {
                        self.genres.retain(|uri| *uri != genre.uri);
                    } else {
                        self.genres.push(genre.uri.clone());
                    }
                }
            }
            if spot.genres.len() > GENRES && chip(ui, if self.every_genre { "Moins" } else { "Plus de genres" }, false).clicked() {
                self.every_genre = !self.every_genre;
            }
        });
    }
}

fn capital(name: &str) -> String {
    let mut letters = name.chars();
    letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
}

/// Spotify nomme ses rangées par une clé en anglais.
fn group_name(group: &ConcertGroup) -> String {
    match group.key.as_str() {
        "concerts-near-you" => "Près de chez toi".to_owned(),
        "recommended-events" => "Choisis pour toi".to_owned(),
        "popular-events" => "Les plus attendus".to_owned(),
        key => key
            .strip_suffix(" events near you")
            .map_or_else(|| "À découvrir".to_owned(), |genre| format!("{} près de chez toi", capital(genre))),
    }
}

/// « Le Trianon · Paris ».
fn where_at(concert: &Data) -> String {
    facts(&[concert.venue.clone(), concert.city.clone()])
}

fn date_of(concert: &Data) -> String {
    event_day(&concert.start).map(|date| event_date(date, today())).unwrap_or_default()
}

fn openable(ui: &Ui, rect: Rect, id: Id, concert: &Data) -> Response {
    let open = ui.interact(rect, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    open.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("Concert : {}, {}", concert.title, where_at(concert))));
    open
}

/// Petite case de calendrier.
fn calendar(ui: &Ui, rect: Rect, concert: &Data) {
    let Some(date) = event_day(&concert.start) else { return };
    ui.painter().rect_filled(rect, 8, RAISED);
    ui.painter().text(rect.center() - vec2(0.0, 11.0), Align2::CENTER_CENTER, short_month(date), strong(12.0), music());
    ui.painter().text(rect.center() + vec2(0.0, 8.0), Align2::CENTER_CENTER, date.day(), title(20.0), TEXT);
}

fn shelf(ui: &mut Ui, cx: &mut Cx, salt: &str, concerts: &[Data]) {
    let id = ui.scope_id().with((salt, "concert"));
    rail(ui, salt, concerts.len(), 80.0, |ui, index, rect| {
        let concert = &concerts[index];
        let id = id.with(index);
        let open = openable(ui, rect, id, concert);
        let hover = ui.ctx().animate_bool_with_time(id.with("survol"), open.hovered(), quick());
        if hover > 0.0 {
            ui.painter().rect_filled(rect.expand(10.0), 12, Color32::from_white_alpha(widgets::round(16.0 * hover)));
        }
        let art = rect.with_max_y(rect.top() + rect.width());
        widgets::cover(ui, cx, art, concert.image.as_deref(), Size::Medium, 8.0);
        calendar(ui, Rect::from_min_size(art.min + vec2(8.0, 8.0), vec2(46.0, 50.0)), concert);
        widgets::focus_ring(ui, &open, rect.expand(6.0), 12);
        let line = |y: f32| pos2(art.left(), art.bottom() + y);
        paint_line(ui, line(20.0), &concert.title, strong(15.0), TEXT, rect.width());
        let time = facts(&[date_of(concert), event_time(&concert.start).to_owned()]);
        paint_line(ui, line(41.0), &time, body(13.5), SOFT, rect.width());
        paint_line(ui, line(60.0), &where_at(concert), body(13.5), SOFT, rect.width());
        if open.clicked() {
            cx.go(Route::Concert(concert.id.clone()));
        }
    });
}

fn rows(ui: &mut Ui, cx: &mut Cx, salt: &str, concerts: &[Data]) {
    let id = ui.scope_id().with(salt);
    widgets::visible_rows(ui, concerts.len(), ROW, |ui, index, rect| {
        let concert = &concerts[index];
        let id = id.with(index);
        let open = openable(ui, rect, id, concert);
        if open.hovered() {
            ui.painter().rect_filled(rect, 10, Color32::from_white_alpha(14));
        }
        widgets::focus_ring(ui, &open, rect, 10);
        let y = rect.center().y;
        calendar(ui, Rect::from_center_size(pos2(rect.left() + 38.0, y), vec2(52.0, 56.0)), concert);
        let art = Rect::from_center_size(pos2(rect.left() + 104.0, y), vec2(56.0, 56.0));
        widgets::cover(ui, cx, art, concert.image.as_deref(), Size::Small, 8.0);
        let left = art.right() + 16.0;
        let width = rect.right() - left - 44.0;
        paint_line(ui, pos2(left, y - 11.0), &concert.title, strong(15.0), TEXT, width);
        let time = event_time(&concert.start).to_owned();
        let festival = if concert.festival { "Festival" } else { "" };
        let detail = facts(&[festival.to_owned(), date_of(concert), time, where_at(concert)]);
        paint_line(ui, pos2(left, y + 12.0), &detail, body(13.5), SOFT, width);
        widgets::paint_icon(ui, pos2(rect.right() - 22.0, y), icons::CHEVRON_RIGHT, 18.0, SOFT);
        if open.clicked() {
            cx.go(Route::Concert(concert.id.clone()));
        }
    });
}

/// « En concert », sur la page d'un artiste.
pub fn tour(ui: &mut Ui, cx: &mut Cx, concerts: &[Data], all: &mut bool) {
    if concerts.is_empty() {
        return;
    }
    heading(ui, "En concert");
    let shown = if *all { concerts.len() } else { concerts.len().min(DATES) };
    rows(ui, cx, "tournée", &concerts[..shown]);
    if concerts.len() > DATES {
        ui.add_space(6.0);
        let more = format!("Voir les {} dates", concerts.len());
        if button(ui, if *all { "Voir moins de dates" } else { &more }, Tone::Quiet).clicked() {
            *all = !*all;
        }
    }
}

// --- Un concert ------------------------------------------------------------------

pub struct Concert {
    id: String,
    data: Remote<ConcertPage>,
    interest: Interest,
}

/// « Ça m'intéresse » : ce qui est vrai depuis l'ouverture de la page, et la demande en cours.
#[derive(Default)]
struct Interest {
    now: Option<bool>,
    asking: Option<Remote<bool>>,
}

impl Interest {
    fn ui(&mut self, ui: &mut Ui, cx: &mut Cx, page: &ConcertPage) {
        match self.asking.as_ref().and_then(Remote::get) {
            Some(Ok(saved)) => {
                self.now = Some(*saved);
                self.asking = None;
            }
            Some(Err(failure)) => {
                cx.send(Command::Notify(format!("Spotify n'a pas pris ton choix : {failure}")));
                self.asking = None;
            }
            None => {}
        }
        let saved = self.now.unwrap_or(page.saved);
        let (text, tone) = if saved { ("Ça ne m'intéresse plus", Tone::Quiet) } else { ("Ça m'intéresse", Tone::Main) };
        if button_enabled(ui, text, tone, self.asking.is_none()).clicked() {
            let id = page.concert.id.clone();
            self.asking = Some(cx.core.discover(|discover| async move { discover.mark_concert(&id, !saved).await }));
        }
    }
}

impl Concert {
    pub fn new(cx: &Cx, id: &str) -> Self {
        let wanted = id.to_owned();
        Self {
            id: id.to_owned(),
            data: cx.core.discover(|discover| async move { discover.concert(&wanted).await }),
            interest: Interest::default(),
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        if !connected(cx) {
            return invite(ui, cx);
        }
        let retry = loaded(ui, &self.data, |ui, page| show(ui, cx, page, &mut self.interest));
        if retry {
            *self = Self::new(cx, &self.id);
        }
    }
}

fn show(ui: &mut Ui, cx: &mut Cx, page: &ConcertPage, interest: &mut Interest) {
    let concert = &page.concert;
    let (_, rect) = ui.allocate_space(vec2(ui.available_width(), 300.0));
    let clip = ui.clip_rect();
    let photo = Rect::from_min_max(pos2(clip.left(), rect.top() - 12.0), pos2(clip.right(), rect.bottom()));
    widgets::banner(ui, cx, photo, concert.image.as_deref(), 0.0);
    let panel = cx.look.panel;
    let shade = photo.with_min_y(photo.top() + photo.height() * 0.2);
    ui.painter().add(Shape::gradient_rect(shade, Direction::TopDown, [panel.gamma_multiply(0.0), panel]));
    let name = big_name(ui, &concert.title, rect.width());
    ui.painter().galley(pos2(rect.left(), rect.bottom() - name.size().y - 6.0), name, TEXT);
    let kind = if concert.festival { "Festival" } else { "Concert" };
    ui.add_space(4.0);
    widgets::soft(ui, &facts(&[kind.to_owned(), page.genres.iter().take(3).map(|genre| capital(genre)).collect::<Vec<_>>().join(", ")]));
    ui.add_space(12.0);
    if page.cancelled || page.postponed {
        let text = if page.cancelled { "Ce concert est annulé." } else { "Ce concert est reporté." };
        ui.label(eframe::egui::RichText::new(text).font(strong(15.0)).color(DANGER));
        ui.add_space(8.0);
    }
    interest.ui(ui, cx, page);
    ui.add_space(14.0);

    let time = event_time(&concert.start);
    let doors = page.doors.as_deref().map(event_time).filter(|doors| !doors.is_empty() && *doors != time);
    let hours =
        [Some(time).filter(|time| !time.is_empty()).map(str::to_owned), doors.map(|doors| format!("ouverture des portes à {doors}"))];
    fact(ui, icons::CALENDAR, &date_of(concert), &hours.into_iter().flatten().collect::<Vec<_>>().join(", "));
    let hall = if concert.venue.is_empty() { &concert.city } else { &concert.venue };
    let town = if concert.venue.is_empty() {
        page.region.clone()
    } else {
        [concert.city.clone(), page.region.clone()].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(", ")
    };
    fact(ui, icons::MAP_PIN, hall, &town);
    if let Some((latitude, longitude)) = page.spot {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.add_space(52.0);
            if button(ui, "Voir sur une carte", Tone::Quiet).clicked() {
                let address = format!("https://www.openstreetmap.org/?mlat={latitude}&mlon={longitude}#map=16/{latitude}/{longitude}");
                ui.ctx().open_url(OpenUrl::new_tab(address));
            }
        });
    }

    heading(ui, "Billets");
    if page.offers.is_empty() {
        widgets::soft(ui, "Aucune billetterie annoncée pour l'instant.");
    }
    for (index, offer) in page.offers.iter().enumerate() {
        ticket(ui, index, offer);
    }
    if !page.artists.is_empty() {
        heading(ui, if page.artists.len() > 1 { "À l'affiche" } else { "Artiste" });
        cards(ui, cx, "affiche", &page.artists, true);
    }
    if !page.related.is_empty() {
        heading(ui, "Ça pourrait te plaire aussi");
        shelf(ui, cx, "proches", &page.related);
    }
}

fn fact(ui: &mut Ui, icon: char, first: &str, second: &str) {
    let (_, rect) = ui.allocate_space(vec2(ui.available_width(), 52.0));
    let y = rect.center().y;
    widgets::paint_icon(ui, pos2(rect.left() + 20.0, y), icon, 22.0, music());
    let left = rect.left() + 52.0;
    let shift = if second.is_empty() { 0.0 } else { 10.0 };
    paint_line(ui, pos2(left, y - shift), first, strong(16.0), TEXT, rect.right() - left);
    paint_line(ui, pos2(left, y + 12.0), second, body(14.0), SOFT, rect.right() - left);
}

fn ticket(ui: &mut Ui, index: usize, offer: &Offer) {
    let (_, rect) = ui.allocate_space(vec2(ui.available_width().min(620.0), 60.0));
    let place = rect.with_max_y(rect.bottom() - 6.0);
    ui.painter().rect_filled(place, 12, RAISED);
    let y = place.center().y;
    widgets::paint_icon(ui, pos2(place.left() + 26.0, y), icons::TICKET, 20.0, music());
    let opens = offer.opens.as_deref().and_then(event_day).filter(|date| *date > today());
    let detail = if offer.sold_out {
        "Complet".to_owned()
    } else {
        facts(&[
            offer.price.clone(),
            opens.map(|date| format!("En vente : {}", event_date(date, today()).to_lowercase())).unwrap_or_default(),
        ])
    };
    let width = place.width() - 52.0 - 150.0;
    let shift = if detail.is_empty() { 0.0 } else { 9.0 };
    paint_line(ui, pos2(place.left() + 52.0, y - shift), &offer.seller, strong(15.0), TEXT, width);
    paint_line(ui, pos2(place.left() + 52.0, y + 11.0), &detail, body(13.0), if offer.sold_out { DANGER } else { SOFT }, width);
    let side = Rect::from_min_max(pos2(place.right() - 146.0, place.top()), pos2(place.right() - 12.0, place.bottom()));
    let layout = eframe::egui::Layout::right_to_left(eframe::egui::Align::Center);
    let mut side = ui.new_child(eframe::egui::UiBuilder::new().id_salt(("billets", index)).max_rect(side).layout(layout));
    let label = if offer.sold_out { "Voir le site" } else { "Billets" };
    let response = button(&mut side, label, if offer.sold_out { Tone::Quiet } else { Tone::Main });
    response.widget_info(|| WidgetInfo::labeled(Role::Link, true, format!("Billets sur {}", offer.seller)));
    if response.clicked() {
        ui.ctx().open_url(OpenUrl::new_tab(&offer.url));
    }
}

// --- Choix de la ville -------------------------------------------------------------

#[derive(Default)]
pub struct PlaceSearch {
    text: String,
    asked: Option<(String, Remote<Vec<Place>>)>,
    typed_at: f64,
}

impl PlaceSearch {
    /// Vrai quand une ville est choisie.
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) -> bool {
        /// Le temps de finir un mot.
        const PAUSE: f64 = 0.35;
        let before = self.text.clone();
        let width = ui.available_width();
        let (field, entered) = text_field(ui, &mut self.text, "Ville", "Lyon, Bruxelles, Montréal…", width);
        if self.text.is_empty() && !field.has_focus() {
            field.request_focus();
        }
        let now = ui.input(|input| input.time);
        if before != self.text {
            self.typed_at = now;
        }
        let wanted = self.text.trim().to_owned();
        let known = self.asked.as_ref().is_some_and(|(text, _)| *text == wanted);
        if wanted.chars().count() >= 2 && !known {
            if entered || now - self.typed_at >= PAUSE {
                let text = wanted.clone();
                self.asked = Some((wanted, cx.core.discover(|discover| async move { discover.find_places(&text).await })));
            } else {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(80));
            }
        }
        ui.add_space(8.0);
        let mut chosen = None;
        if let Some((_, places)) = &self.asked {
            let retry = loaded(ui, places, |ui, places| {
                if places.is_empty() {
                    empty(ui, "Aucune ville de ce nom", "Essaie une grande ville voisine.");
                }
                for place in places.iter().take(8) {
                    if widgets::menu_item(ui, icons::MAP_PIN, &place.name, false) {
                        chosen = Some(Some(place.clone()));
                    }
                }
            });
            if retry {
                self.asked = None;
            }
        }
        if cx.state.session.preferences.concert_place.is_some()
            && widgets::menu_item(ui, icons::USER_ROUND, "La ville de mon compte Spotify", false)
        {
            chosen = Some(None);
        }
        ui.add_space(4.0);
        widgets::hint(ui, "Ce choix reste sur cet ordinateur.");
        let done = chosen.is_some();
        if let Some(place) = chosen {
            cx.prefer(|preferences| preferences.concert_place = place);
        }
        done
    }
}
