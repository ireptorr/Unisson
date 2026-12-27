//! Les Blends : la liste, une invitation à créer ou à ouvrir, et la page de chacun.

use eframe::egui::{Label, RichText, Ui, vec2};
use unisson_core::model::{Card, Kind};
use unisson_core::{Blend as Data, BlendInvite, BlendPerson, BlendStep, BlendStory, Remote};

use super::Route;
use super::concerts::connected;
use super::home::connect_for;
use crate::cards::{cards_to, page_head};
use crate::cx::Cx;
use crate::format::count;
use crate::icons;
use crate::pages::collections::{more_menu, play_buttons};
use crate::pictures::Size;
use crate::side::facts;
use crate::theme::{RAISED, SOFT, body, strong, title};
use crate::tracks::list;
use crate::widgets::{self, Tone, bar, button, button_enabled, empty, heading, loaded, page_title, soft, text_field};

const PORTRAIT: f32 = 44.0;

fn invite_to_connect(ui: &mut Ui, cx: &mut Cx) {
    connect_for(ui, cx, icons::BLEND, "Mélange tes goûts avec ceux de tes amis", "Spotify ne donne les Blends qu'à la connexion des Jams.");
}

pub struct Blends {
    list: Option<Remote<Vec<Card>>>,
    created: Option<Remote<String>>,
    text: String,
    invite: Option<Remote<BlendInvite>>,
    joining: Option<Remote<String>>,
}

impl Blends {
    pub fn new(_: &Cx) -> Self {
        Self { list: None, created: None, text: String::new(), invite: None, joining: None }
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        page_title(ui, "Blend");
        soft(ui, "Une playlist qui mélange tes goûts avec ceux d'un ami, et change chaque jour.");
        ui.add_space(14.0);
        if !connected(cx) {
            return invite_to_connect(ui, cx);
        }
        if let Some(Ok(id)) = self.joining.as_ref().and_then(Remote::get) {
            *self = Self::new(cx);
            return cx.go(Route::Blend(id.to_string()));
        }
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let width = (ui.available_width() - 14.0) / 2.0;
            tile(ui, width, "Inviter un ami", |ui| self.create(ui, cx));
            ui.add_space(14.0);
            tile(ui, width, "Rejoindre un Blend", |ui| self.join(ui, cx));
        });
        if let Some(invite) = self.invite.clone() {
            self.invitation(ui, cx, &invite);
        }
        heading(ui, "Tes Blends");
        let blends = self.list.get_or_insert_with(|| cx.core.discover(|discover| async move { discover.blends().await }));
        let retry = loaded(ui, blends, |ui, blends| {
            if blends.is_empty() {
                return empty(ui, "Pas encore de Blend", "Envoie une invitation : la playlist apparaît ici quand ton ami l'accepte.");
            }
            cards_to(ui, cx, "blends", blends, false, |card| Route::Blend(card.id.clone()));
        });
        if retry {
            self.list = None;
        }
    }

    fn create(&mut self, ui: &mut Ui, cx: &mut Cx) {
        match self.created.as_ref().map(Remote::get) {
            Some(Some(Ok(link))) => {
                soft(ui, "Envoie ce lien à ton ami. Le Blend apparaît quand il l'accepte.");
                ui.add_space(8.0);
                if button(ui, "Copier le lien d'invitation", Tone::Main).clicked() {
                    cx.copy(ui.ctx(), &link, "Lien copié. Envoie-le à ton ami.");
                }
            }
            Some(Some(Err(failure))) => {
                if widgets::failed(ui, &failure) {
                    self.created = None;
                }
            }
            step => {
                soft(ui, "Crée un lien sur ton compte Spotify, à envoyer à qui tu veux.");
                ui.add_space(8.0);
                let waiting = step.is_some();
                if button_enabled(ui, if waiting { "Création…" } else { "Créer une invitation" }, Tone::Main, !waiting).clicked() {
                    self.created = Some(cx.core.discover(|discover| async move { discover.create_blend().await }));
                }
            }
        }
    }

    fn join(&mut self, ui: &mut Ui, cx: &mut Cx) {
        soft(ui, "Colle le lien qu'on t'a envoyé pour voir l'invitation.");
        ui.add_space(8.0);
        bar(ui, |ui| {
            let width = (ui.available_width() - 80.0).min(300.0);
            let (_, entered) = text_field(ui, &mut self.text, "Lien du Blend", "https://open.spotify.com/blend/…", width);
            let ready = !self.text.trim().is_empty();
            if (button_enabled(ui, "Voir", Tone::Quiet, ready).clicked() || entered) && ready {
                let text = self.text.clone();
                self.joining = None;
                self.invite = Some(cx.core.discover(|discover| async move { discover.blend_invite(&text).await }));
            }
        });
    }

    fn invitation(&mut self, ui: &mut Ui, cx: &mut Cx, invite: &Remote<BlendInvite>) {
        ui.add_space(16.0);
        eframe::egui::Frame::NONE.fill(RAISED).corner_radius(14).inner_margin(20).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let Some(invite) = invite.get() else { return widgets::skeleton(ui, 1) };
            let Ok(invite) = invite else {
                return soft(ui, "Ce lien ne mène à aucun Blend. Vérifie qu'il est complet.");
            };
            people(ui, cx, &invite.people);
            ui.add_space(10.0);
            ui.label(RichText::new(if invite.title.is_empty() { "Invitation à un Blend" } else { &invite.title }).font(title(20.0)));
            if !invite.text.is_empty() {
                soft(ui, &invite.text);
            }
            ui.add_space(12.0);
            match invite.step {
                BlendStep::Open => {
                    let step = self.joining.as_ref().map(Remote::get);
                    if let Some(Some(Err(failure))) = &step {
                        soft(ui, &failure.to_string());
                    }
                    let waiting = matches!(step, Some(None));
                    if button_enabled(ui, if waiting { "On te fait entrer…" } else { "Rejoindre" }, Tone::Main, !waiting).clicked() {
                        let id = invite.id.clone();
                        self.joining = Some(cx.core.discover(|discover| async move { discover.join_blend(&id).await }));
                    }
                }
                BlendStep::Joined => {
                    soft(ui, "Tu en fais déjà partie.");
                    if let Some(id) = &invite.playlist
                        && button(ui, "Ouvrir le Blend", Tone::Main).clicked()
                    {
                        cx.go(Route::Blend(id.clone()));
                    }
                }
                BlendStep::Mine => soft(ui, "C'est ta propre invitation : envoie-la à quelqu'un d'autre."),
                BlendStep::Full => soft(ui, "Ce Blend est complet."),
                BlendStep::Gone => soft(ui, "Cette invitation n'est plus valable."),
            }
        });
    }
}

fn tile(ui: &mut Ui, width: f32, name: &str, content: impl FnOnce(&mut Ui)) {
    eframe::egui::Frame::NONE.fill(RAISED).corner_radius(14).inner_margin(18).show(ui, |ui| {
        ui.vertical(|ui| {
            ui.set_width(width - 36.0);
            ui.set_min_height(104.0);
            ui.label(RichText::new(name).font(title(17.0)));
            ui.add_space(2.0);
            content(ui);
        });
    });
}

/// Les portraits côte à côte, avec leurs noms.
fn people(ui: &mut Ui, cx: &mut Cx, people: &[BlendPerson]) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(10.0, 10.0);
        for person in people {
            let (_, rect) = ui.allocate_space(vec2(PORTRAIT, PORTRAIT));
            widgets::portrait(ui, cx, rect, person.image.as_deref(), &person.name, Size::Small);
            ui.label(RichText::new(&person.name).font(strong(15.0)));
            ui.add_space(8.0);
        }
    });
}

/// Ce que Spotify dit des goûts du groupe, en petites cartes.
fn told(ui: &mut Ui, stories: &[BlendStory]) {
    if stories.is_empty() {
        return;
    }
    heading(ui, "Ce qui vous rapproche");
    const GAP: f32 = 12.0;
    let columns = if ui.available_width() < 560.0 { 2 } else { 3 };
    #[allow(clippy::cast_precision_loss)]
    let width = (ui.available_width() - GAP * (columns - 1) as f32) / columns as f32;
    for line in stories.chunks(columns) {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            for story in line {
                eframe::egui::Frame::NONE.fill(RAISED).corner_radius(14).inner_margin(16).show(ui, |ui| {
                    ui.vertical(|ui| {
                        ui.set_width(width - 32.0);
                        ui.set_min_height(76.0);
                        ui.add(Label::new(RichText::new(&story.title).font(title(19.0))).wrap());
                        ui.add(Label::new(RichText::new(&story.text).font(body(14.0)).color(SOFT)).wrap());
                    });
                });
            }
        });
        ui.add_space(GAP);
    }
}

pub struct Blend {
    id: String,
    data: Remote<Data>,
}

impl Blend {
    pub fn new(cx: &Cx, id: &str) -> Self {
        let wanted = id.to_owned();
        Self { id: id.to_owned(), data: cx.core.discover(|discover| async move { discover.blend(&wanted).await }) }
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        if !connected(cx) {
            return invite_to_connect(ui, cx);
        }
        let id = &self.id;
        let retry = loaded(ui, &self.data, |ui, blend| {
            let card = Card {
                kind: Kind::Playlist,
                id: id.clone(),
                uri: format!("spotify:playlist:{id}"),
                name: if blend.title.is_empty() { "Blend".to_owned() } else { blend.title.clone() },
                detail: "Blend".to_owned(),
                image: blend.tracks.first().and_then(|track| track.image.clone()),
                date: String::new(),
            };
            let names: Vec<&str> = blend.people.iter().map(|person| person.name.as_str()).collect();
            let meta = facts(&[names.join(", "), count(blend.tracks.len(), "titre")]);
            page_head(
                ui,
                cx,
                &card,
                "Blend",
                |ui, _| soft(ui, &meta),
                |ui, cx| {
                    play_buttons(ui, cx, &blend.tracks, Some(&card.uri));
                    if let Some(link) = &blend.link
                        && button(ui, "Inviter quelqu'un", Tone::Quiet).clicked()
                    {
                        cx.copy(ui.ctx(), link, "Lien d'invitation copié.");
                    }
                    more_menu(ui, cx, &card, |_, _| {});
                },
            );
            told(ui, &blend.stories);
            ui.add_space(14.0);
            if blend.tracks.is_empty() {
                return empty(ui, "Spotify prépare ce Blend", "Les titres arrivent quelques instants après l'acceptation.");
            }
            list(ui, cx, "titres", &blend.tracks, Some(&card.uri), false);
        });
        if retry {
            *self = Self::new(cx, &self.id);
        }
    }
}
