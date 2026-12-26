use eframe::egui::{self, CursorIcon, Role, Sense, Stroke, Ui, WidgetInfo, vec2};
use unisson_core::Command;
use unisson_core::model::{Card, Track};

use super::Chunks;
use crate::cx::Cx;
use crate::format::count;
use crate::theme::{LINE, MUSIC, SOFT, TEXT, mix, strong};
use crate::tracks::{cards, list};
use crate::widgets::{Tone, bar, button, empty, page_title};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Tab {
    #[default]
    Playlists,
    Liked,
    Albums,
    Artists,
}

const TABS: [(Tab, &str); 4] =
    [(Tab::Playlists, "Playlists"), (Tab::Liked, "Titres likés"), (Tab::Albums, "Albums"), (Tab::Artists, "Artistes")];

#[derive(Default)]
pub struct Library {
    tab: Tab,
    playlists: Chunks<Card>,
    liked: Chunks<Track>,
    albums: Chunks<Card>,
    artists: Chunks<Card>,
}

impl Library {
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        page_title(ui, "Bibliothèque");
        self.tabs(ui);
        ui.add_space(14.0);
        let core = cx.core;
        match self.tab {
            Tab::Playlists => grid(ui, cx, "playlists", &mut self.playlists, "Tes playlists apparaîtront ici.", |at| {
                core.fetch(move |api| async move { api.playlists(at).await })
            }),
            Tab::Albums => grid(ui, cx, "albums", &mut self.albums, "Les albums que tu enregistres arrivent ici.", |at| {
                core.fetch(move |api| async move { api.albums(at).await })
            }),
            Tab::Artists => grid(ui, cx, "artistes", &mut self.artists, "Les artistes que tu suis arrivent ici.", |_| {
                core.fetch(|api| async move { api.artists().await })
            }),
            Tab::Liked => {
                let load = |at| core.fetch(move |api| async move { api.liked(at).await });
                if !self.liked.show(ui, load) {
                    return;
                }
                if self.liked.items.is_empty() {
                    return empty(ui, "Rien ici pour l'instant", "Le cœur, à côté du titre en lecture, les garde ici.");
                }
                bar(ui, |ui| {
                    if button(ui, "Lire", Tone::Main).clicked() {
                        cx.send(Command::PlayAll { tracks: self.liked.items.as_slice().into(), context: None });
                    }
                    ui.label(egui::RichText::new(count(self.liked.total, "titre")).color(SOFT));
                });
                ui.add_space(6.0);
                list(ui, cx, "likes", &self.liked.items, None, false);
                self.liked.more(ui, load);
            }
        }
    }

    fn tabs(&mut self, ui: &mut Ui) {
        let row = ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 22.0;
            for (tab, label) in TABS {
                let current = self.tab == tab;
                let galley = ui.painter().layout_no_wrap(label.to_owned(), strong(14.5), TEXT);
                let (rect, response) = ui.allocate_exact_size(vec2(galley.size().x, 38.0), Sense::click());
                response.widget_info(|| WidgetInfo::selected(Role::Button, true, current, label));
                let lit =
                    ui.ctx().animate_bool_with_time(response.id.with("actif"), current || response.hovered() || response.has_focus(), 0.12);
                let line = ui.ctx().animate_bool_with_time(response.id.with("trait"), current, 0.18);
                ui.painter().galley_with_override_text_color(rect.center() - galley.size() / 2.0, galley, mix(SOFT, TEXT, lit));
                if line > 0.0 {
                    let half = rect.width() / 2.0 * line;
                    ui.painter().hline(rect.center().x - half..=rect.center().x + half, rect.bottom(), Stroke::new(2.5, MUSIC));
                }
                if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    self.tab = tab;
                }
            }
        });
        let full = ui.max_rect().x_range();
        ui.painter().hline(full, row.response.rect.bottom() + 1.0, Stroke::new(1.0, LINE));
    }
}

fn grid(
    ui: &mut Ui,
    cx: &mut Cx,
    salt: &str,
    chunks: &mut Chunks<Card>,
    nothing: &str,
    load: impl Fn(u32) -> unisson_core::Remote<unisson_core::model::Page<Card>>,
) {
    if !chunks.show(ui, &load) {
        return;
    }
    if chunks.items.is_empty() {
        return empty(ui, "Rien ici pour l'instant", nothing);
    }
    cards(ui, cx, salt, &chunks.items, false);
    chunks.more(ui, &load);
}
