use eframe::egui::{self, Label, Rect, RichText, ScrollArea, Stroke, Ui, pos2, vec2};
use unisson_core::Command;

use super::settings::ClientId;
use crate::cx::Cx;
use crate::theme::{PEOPLE, RAISED, SOFT, body, music, strong, title};
use crate::widgets::{Tone, button, hint, prose};

const WIDTH: f32 = 560.0;

#[derive(Default)]
pub struct Welcome {
    client_id: Option<ClientId>,
    changing: bool,
}

/// Le signe d'Unisson : deux voix qui se rejoignent en une.
fn mark(ui: &mut Ui) {
    let (_, rect) = ui.allocate_space(vec2(60.0, 60.0));
    ui.painter().rect_filled(rect, 14, RAISED);
    let unit = rect.width() / 64.0;
    let at = |x: f32, y: f32| pos2(rect.left() + x * unit, rect.top() + y * unit);
    let mut points = vec![at(19.0, 16.0)];
    points.extend((0..=24u8).map(|step| {
        let angle = std::f32::consts::PI * (1.0 - f32::from(step) / 24.0);
        at(32.0 + 13.0 * angle.cos(), 33.0 + 13.0 * angle.sin())
    }));
    points.push(at(45.0, 16.0));
    let ends = [points[0], at(45.0, 16.0)];
    ui.painter().line(points, Stroke::new(7.0 * unit, music()));
    ui.painter().line_segment([at(32.0, 46.0), at(32.0, 53.0)], Stroke::new(7.0 * unit, PEOPLE));
    for (center, color) in [(ends[0], music()), (ends[1], music()), (at(32.0, 46.0), PEOPLE), (at(32.0, 53.0), PEOPLE)] {
        ui.painter().circle_filled(center, 3.5 * unit, color);
    }
}

fn text(ui: &mut Ui, words: &str) {
    ui.add(Label::new(prose(words).color(SOFT)).wrap());
}

impl Welcome {
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let area = ui.max_rect();
        let width = WIDTH.min(area.width() - 60.0);
        let column = Rect::from_center_size(area.center(), vec2(width, area.height()));
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(column).id_salt("accueil"));
        ScrollArea::vertical().auto_shrink(false).show(&mut ui, |ui| {
            ui.add_space((area.height() * 0.5 - 250.0).max(30.0));
            mark(ui);
            ui.add_space(14.0);
            ui.label(RichText::new("Écoutez ensemble.").font(title(44.0)));
            ui.add(
                Label::new(
                    RichText::new(
                        "Unisson lit ta musique Spotify, montre ce que tes amis écoutent et vous met au même moment du même titre.",
                    )
                    .font(body(17.0))
                    .line_height(Some(25.0))
                    .color(SOFT),
                )
                .wrap(),
            );
            ui.add_space(18.0);
            if cx.state.session.client_id.is_some() {
                self.login(ui, cx);
            } else {
                self.setup(ui, cx);
            }
            ui.add_space(30.0);
        });
    }

    fn field(&mut self, ui: &mut Ui, cx: &Cx, action: &str) {
        self.client_id.get_or_insert_with(|| ClientId::new(cx)).ui(ui, cx, action);
    }

    fn login(&mut self, ui: &mut Ui, cx: &mut Cx) {
        if button(ui, "Se connecter avec Spotify", Tone::Main).clicked() {
            cx.send(Command::Login);
        }
        if let Some(page) = cx.state.session.login_page.clone() {
            hint(ui, "Termine la connexion dans ton navigateur. Cette fenêtre suivra toute seule.");
            if button(ui, "Rien ne s'ouvre ? Copier le lien", Tone::Quiet).clicked() {
                cx.copy(ui.ctx(), &page, "Lien copié. Colle-le dans ton navigateur.");
            }
        } else {
            hint(ui, "Un compte Premium est nécessaire pour la lecture.");
        }
        ui.add_space(20.0);
        if cx.state.session.ready_made {
            // Rien à configurer : le Client ID reste modifiable dans les réglages avancés.
        } else if self.changing {
            self.field(ui, cx, "Changer");
        } else if button(ui, "Changer de Client ID", Tone::Quiet).clicked() {
            self.changing = true;
        }
    }

    fn setup(&mut self, ui: &mut Ui, cx: &mut Cx) {
        const STEPS: [&str; 3] = [
            "Ouvre le tableau de bord Spotify et crée une application, avec «\u{a0}Web API\u{a0}» et «\u{a0}Web Playback SDK\u{a0}» cochés.",
            "Donne-lui l'adresse de retour indiquée sous le champ.",
            "Copie son Client ID ici. C'est à faire une seule fois, et chacun crée le sien\u{a0}: Spotify limite les demandes de chaque compte.",
        ];
        for (index, step) in STEPS.into_iter().enumerate() {
            ui.horizontal_top(|ui| {
                let (_, rect) = ui.allocate_space(vec2(14.0, 20.0));
                ui.painter().text(rect.left_center(), egui::Align2::LEFT_CENTER, index + 1, strong(15.0), music());
                text(ui, step);
            });
        }
        ui.add_space(6.0);
        if button(ui, "Ouvrir le tableau de bord", Tone::Quiet).clicked() {
            cx.send(Command::OpenDashboard);
        }
        ui.add_space(14.0);
        self.field(ui, cx, "Continuer");
    }
}
