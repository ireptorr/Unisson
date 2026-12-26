//! Avis brefs en bas de la fenêtre.

use eframe::egui::{Align2, Area, Context, CursorIcon, Id, Order, Role, Sense, StrokeKind, WidgetInfo, vec2};

use crate::cx::{Ask, Cx};
use crate::theme::{LINE, RAISED, TEXT, body, mix};
use crate::widgets::line;

const ENTRY: f32 = 0.16;
const HEIGHT: f32 = 42.0;

pub fn show(ctx: &Context, cx: &mut Cx) {
    let state = std::sync::Arc::clone(&cx.state);
    let mut bottom = 22.0;
    for notice in state.notices.iter().rev() {
        let id = Id::unique(("avis", notice.id));
        let shown = (notice.at.elapsed().as_secs_f32() / ENTRY).min(1.0);
        if shown < 1.0 {
            ctx.request_repaint();
        }
        let area = Area::new(id).order(Order::Foreground).anchor(Align2::CENTER_BOTTOM, vec2(0.0, -bottom + 8.0 * (1.0 - shown)));
        area.show(ctx, |ui| {
            ui.set_opacity(shown);
            let galley = line(ui, &notice.text, body(14.5), TEXT, 480.0);
            let sense = if notice.friend.is_some() { Sense::click() } else { Sense::hover() };
            let (rect, response) = ui.allocate_exact_size(vec2(galley.size().x + 40.0, HEIGHT), sense);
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
        bottom += HEIGHT + 8.0;
    }
}
