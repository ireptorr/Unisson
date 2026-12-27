//! Barre du bas : le titre en cours, les commandes et les panneaux.

use eframe::egui::{Popup, Rect, Role, Sense, Ui, WidgetInfo, pos2, vec2};
use unisson_core::{Command, PlayerStatus};

use crate::cx::{Ask, Cx, Mode};
use crate::devices;
use crate::icons;
use crate::pages::Route;
use crate::pictures::Size;
use crate::side::Side;
use crate::theme::{SOFT, TEXT, body, music, strong};
use crate::tracks::{artist_routes, track_menu};
use crate::transport::{self, Progress, Volume};
use crate::widgets::{self, IconButton, Tone, button, menu, paint_line};

pub const HEIGHT: f32 = 92.0;
const PAD: f32 = 18.0;
const ART: f32 = 60.0;

#[derive(Default)]
pub struct Bar {
    progress: Progress,
    pub volume: Volume,
}

impl Bar {
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx, lyrics: bool) {
        let area = ui.max_rect();
        let side = (area.width() * 0.3).clamp(250.0, 380.0);
        playing(ui, cx, Rect::from_min_max(area.min, pos2(area.left() + side, area.bottom())));

        let middle = area.with_min_x(area.left() + side).with_max_x(area.right() - side);
        let width = middle.width().min(640.0) - 110.0;
        transport::controls(ui, cx, pos2(middle.center().x, area.top() + 34.0), 230.0, 20.0);
        let line = Rect::from_center_size(pos2(middle.center().x, area.top() + 73.0), vec2(width, 18.0));
        self.progress.show(ui, cx, line, false);

        self.right(ui, cx, area.with_min_x(area.right() - side), lyrics);
    }

    fn right(&mut self, ui: &Ui, cx: &mut Cx, area: Rect, lyrics: bool) {
        let id = ui.scope_id();
        let y = area.center().y;
        let mut x = area.right() - PAD - 12.0;
        let mut place = || {
            let center = pos2(x, y);
            x -= 34.0;
            center
        };
        if IconButton::new(icons::MAXIMIZE, "Plein écran").size(16.0).show(ui, place(), id.with("plein")).clicked() {
            cx.asks.push(Ask::Mode(Mode::FullScreen));
        }
        if IconButton::new(icons::MINI, "Mini-lecteur").size(16.0).show(ui, place(), id.with("mini")).clicked() {
            cx.asks.push(Ask::Mode(Mode::Mini));
        }
        let volume = (area.width() - 34.0 * 6.0 - PAD - 32.0).clamp(80.0, 140.0);
        x += 12.0;
        self.volume.show(ui, cx, Rect::from_min_max(pos2(x - volume, y - 14.0), pos2(x, y + 14.0)));
        x -= volume + 24.0;
        let mut place = || {
            let center = pos2(x, y);
            x -= 34.0;
            center
        };
        devices::button(ui, cx, place(), id.with("appareils"));
        let queue = cx.side == Some(Side::Queue);
        if IconButton::new(icons::LIST_MUSIC, "À suivre").lit(queue, music()).show(ui, place(), id.with("file")).clicked() {
            cx.asks.push(Ask::Side(Side::Queue));
        }
        if IconButton::new(icons::MIC_VOCAL, "Paroles").lit(lyrics, music()).show(ui, place(), id.with("paroles")).clicked() {
            // Un second clic ramène à la page d'où l'on vient, comme dans Spotify.
            cx.asks.push(if lyrics { Ask::Back } else { Ask::Go(Route::Lyrics) });
        }
    }
}

fn playing(ui: &mut Ui, cx: &mut Cx, area: Rect) {
    let state = std::sync::Arc::clone(&cx.state);
    let id = ui.scope_id();
    let y = area.center().y;
    let art = Rect::from_center_size(pos2(area.left() + PAD + ART / 2.0, y), vec2(ART, ART));
    let Some(track) = &state.player.track else {
        widgets::cover(ui, cx, art, None, Size::Small, 8.0);
        return status(ui, cx, area.with_min_x(art.right() + 14.0));
    };
    let open = ui.interact(art, id.with("pochette"), Sense::click()).on_hover_cursor(eframe::egui::CursorIcon::PointingHand);
    open.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Lecture en cours"));
    widgets::cover(ui, cx, art, track.image.as_deref(), Size::Small, 8.0);
    widgets::focus_ring(ui, &open, art, 8);
    if open.on_hover_text("Lecture en cours").clicked() {
        cx.asks.push(Ask::Side(Side::Playing));
    }
    if !matches!(state.player.status, PlayerStatus::Ready) && state.devices.remote.is_none() {
        return status(ui, cx, area.with_min_x(art.right() + 14.0));
    }
    let left = art.right() + 14.0;
    let width = area.right() - left - 84.0;
    let note = if state.social.detached {
        Some("En pause pour toi seulement".to_owned())
    } else {
        state.devices.remote.as_ref().map(|device| format!("Sur {}", device.name))
    };
    let lift = if note.is_some() { 9.0 } else { 0.0 };
    let name = paint_line(ui, pos2(left, y - 10.0 - lift), &track.name, strong(14.5), TEXT, width);
    let page = match track.uri.split(':').collect::<Vec<_>>()[..] {
        ["spotify", "track", page] => Some(Route::Song(page.to_owned())),
        ["spotify", "episode", page] => Some(Route::Episode(page.to_owned())),
        _ => None,
    };
    if let Some(page) = page {
        let line = Rect::from_min_size(pos2(left, y - 20.0 - lift), vec2(name, 20.0));
        let open = ui.interact(line, id.with("titre"), Sense::click()).on_hover_cursor(eframe::egui::CursorIcon::PointingHand);
        open.widget_info(|| WidgetInfo::labeled(Role::Link, true, format!("Voir {}", track.name)));
        if open.hovered() {
            ui.painter().hline(line.x_range(), line.bottom() - 1.0, eframe::egui::Stroke::new(1.0, TEXT));
        }
        if open.clicked() {
            cx.go(page);
        }
    }
    let artists = artist_routes(&track.artists, track.is_episode());
    let by = widgets::links(ui, cx, pos2(left, y + 10.0 - lift), width, 13.0, id.with("artistes"), &artists);
    if let Some(note) = note {
        paint_line(ui, pos2(left, y + 20.0), &note, body(12.5), music(), width);
    }
    let x = left + name.max(by).max(110.0).min(width) + 22.0;
    transport::heart(ui, cx, pos2(x, y), id.with("coeur"));
    let more = IconButton::new(icons::ELLIPSIS, "Options du titre").show(ui, pos2(x + 34.0, y), id.with("options"));
    menu(Popup::menu(&more), |ui| track_menu(ui, cx, track));
}

/// Rien ne joue, ou le lecteur a un problème : le dire à la place du titre.
fn status(ui: &mut Ui, cx: &Cx, area: Rect) {
    let mut ui = ui.new_child(eframe::egui::UiBuilder::new().max_rect(area.shrink2(vec2(0.0, 12.0))));
    let text = match &cx.state.player.status {
        PlayerStatus::Lost => "Le lecteur a perdu Spotify, il se reconnecte.",
        PlayerStatus::Failed(problem) => problem,
        PlayerStatus::Loading if cx.state.player.track.is_none() => "Le lecteur se prépare.",
        PlayerStatus::Loading | PlayerStatus::Ready => "Choisis un titre pour commencer.",
    };
    let failed = matches!(cx.state.player.status, PlayerStatus::Failed(_));
    ui.spacing_mut().item_spacing.y = 4.0;
    if !failed {
        ui.add_space(24.0);
    }
    ui.add(eframe::egui::Label::new(eframe::egui::RichText::new(text).font(body(13.0)).color(SOFT)).wrap());
    if failed && button(&mut ui, "Réessayer", Tone::Quiet).clicked() {
        cx.send(Command::RetryPlayer);
    }
}
