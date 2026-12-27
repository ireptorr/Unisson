//! Avis brefs, au bord de la fenêtre.

use eframe::egui::{Align2, Area, Context, CursorIcon, Id, Order, Role, Sense, StrokeKind, WidgetInfo, vec2};

use crate::cx::{Ask, Cx};
use crate::theme::{LINE, RAISED, TEXT, body, mix};
use crate::widgets::rows;

const ENTRY: f32 = 0.16;
/// Air au-dessus et au-dessous du texte.
const AIR: f32 = 11.0;

/// Juste au-dessus de la barre du bas, dont `bar` est la hauteur. Sans elle, en haut : le bas
/// de la fenêtre porte alors les commandes.
pub fn show(ctx: &Context, cx: &mut Cx, bar: Option<f32>) {
    let state = std::sync::Arc::clone(&cx.state);
    let mut edge = bar.unwrap_or(0.0) + 14.0;
    let (anchor, away) = if bar.is_some() { (Align2::CENTER_BOTTOM, -1.0) } else { (Align2::CENTER_TOP, 1.0) };
    let width = (ctx.content_rect().width() - 80.0).min(480.0);
    for notice in state.notices.iter().rev() {
        let id = Id::unique(("avis", notice.id));
        let shown = (notice.at.elapsed().as_secs_f32() / ENTRY).min(1.0);
        if shown < 1.0 {
            ctx.request_repaint();
        }
        let mut height = 0.0;
        let area = Area::new(id).order(Order::Foreground).anchor(anchor, vec2(0.0, away * (edge - 8.0 * (1.0 - shown))));
        area.show(ctx, |ui| {
            ui.set_opacity(shown);
            // Une phrase longue passe sur deux lignes : coupée, elle ne dirait plus rien.
            let galley = rows(ui, &notice.text, body(14.5), TEXT, width, 3);
            height = galley.size().y + 2.0 * AIR;
            let sense = if notice.friend.is_some() { Sense::click() } else { Sense::hover() };
            let (rect, response) = ui.allocate_exact_size(vec2(galley.size().x + 40.0, height), sense);
            response
                .widget_info(|| WidgetInfo::labeled(if notice.friend.is_some() { Role::Button } else { Role::Status }, true, &notice.text));
            let fill = if notice.friend.is_some() && response.hovered() { mix(RAISED, LINE, 0.8) } else { RAISED };
            ui.painter().add(ui.visuals().popup_shadow.as_shape(rect, 21));
            ui.painter().rect(rect, 21, fill, (1.0, LINE), StrokeKind::Inside);
            ui.painter().galley(rect.center() - galley.size() / 2.0, galley, TEXT);
            if let Some(friend) = &notice.friend
                && response.on_hover_cursor(CursorIcon::PointingHand).clicked()
            {
                cx.asks.push(Ask::Thread(Some(friend.clone())));
            }
        });
        edge += height + 8.0;
    }
}
