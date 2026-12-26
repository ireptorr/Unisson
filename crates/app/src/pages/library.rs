use eframe::egui::{self, CursorIcon, Role, Sense, Stroke, Ui, WidgetInfo, vec2};
use unisson_core::model::Kind;

use crate::cards::cards;
use crate::cx::{Ask, Cx};
use crate::theme::{LINE, music, SOFT, TEXT, mix, strong};
use crate::widgets::{empty, failed, page_title, skeleton};

const TABS: [(Kind, &str, &str); 5] = [
    (Kind::Playlist, "Playlists", "Tes playlists apparaîtront ici."),
    (Kind::Album, "Albums", "Les albums que tu enregistres arrivent ici."),
    (Kind::Artist, "Artistes", "Les artistes que tu suis arrivent ici."),
    (Kind::Show, "Podcasts", "Les podcasts que tu suis arrivent ici."),
    (Kind::Book, "Livres audio", "Les livres audio que tu gardes arrivent ici."),
];

/// La bibliothèque en grand. Les données sont celles de la colonne de gauche.
#[derive(Default)]
pub struct Library {
    tab: usize,
}

impl Library {
    pub fn on(kind: Kind) -> Self {
        Self { tab: TABS.iter().position(|(known, ..)| *known == kind).unwrap_or(0) }
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        page_title(ui, "Ta bibliothèque");
        tabs(ui, &mut self.tab, &TABS.map(|(_, label, _)| label));
        ui.add_space(14.0);
        let (kind, label, nothing) = TABS[self.tab];
        let shelf = cx.shelf;
        let list = shelf.of(kind);
        if list.items.is_empty() {
            if let Some(failure) = &list.failure {
                if failed(ui, failure) {
                    cx.asks.push(Ask::RetryShelf);
                }
            } else if list.ready() {
                empty(ui, "Rien ici pour l'instant", nothing);
            } else {
                skeleton(ui, 8);
            }
            return;
        }
        cards(ui, cx, label, &list.items, false);
    }
}

/// Onglets soulignés d'un trait qui s'ouvre depuis le centre.
pub fn tabs(ui: &mut Ui, current: &mut usize, labels: &[&str]) {
    let row = ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 22.0;
        for (index, label) in labels.iter().enumerate() {
            let on = *current == index;
            let galley = ui.painter().layout_no_wrap((*label).to_owned(), strong(14.5), TEXT);
            let (rect, response) = ui.allocate_exact_size(vec2(galley.size().x, 38.0), Sense::click());
            response.widget_info(|| WidgetInfo::selected(Role::Button, true, on, *label));
            let lit = ui.ctx().animate_bool_with_time(response.id.with("actif"), on || response.hovered() || response.has_focus(), 0.12);
            let line = ui.ctx().animate_bool_with_time(response.id.with("trait"), on, 0.18);
            ui.painter().galley_with_override_text_color(rect.center() - galley.size() / 2.0, galley, mix(SOFT, TEXT, lit));
            if line > 0.0 {
                let half = rect.width() / 2.0 * line;
                ui.painter().hline(rect.center().x - half..=rect.center().x + half, rect.bottom(), Stroke::new(2.5, music()));
            }
            if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                *current = index;
            }
        }
    });
    let full = ui.max_rect().x_range();
    ui.painter().hline(full, row.response.rect.bottom() + 1.0, egui::Stroke::new(1.0, LINE));
}
