//! La barre de titre d'Unisson, fondue dans le haut de la fenêtre : ses trois boutons, et ce qui la déplace.

use eframe::egui::{
    Area, Color32, Context, Id, Order, Popup, Pos2, Rect, Role, Sense, Shape, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2,
};
use eframe::egui::{ViewportCommand, emath::GuiRounding};
use unisson_windows::zones;

use crate::cx::Mode;
use crate::theme::{DANGER, ON_MUSIC, PEOPLE, SOFT, TEXT, mix, music, quick};
use crate::widgets;

/// Haut de la fenêtre qui la déplace, dans chaque façon d'occuper l'écran.
const HANDLE: f32 = 64.0;
pub const MINI_HANDLE: f32 = 34.0;
/// Place prise à droite par les boutons de la grande fenêtre.
pub const WIDTH: f32 = 3.0 * USUAL.cell + USUAL.margin + 2.0;

/// Transmet à Windows ce qui se trouve sous la souris.
pub type Tell = Box<dyn Fn(zones::Zones)>;

struct Form {
    cell: f32,
    height: f32,
    /// Distance au bord droit.
    margin: f32,
    /// Moitié du dessin d'un bouton.
    glyph: f32,
}

const USUAL: Form = Form { cell: 36.0, height: 36.0, margin: 14.0, glyph: 5.0 };
const SMALL: Form = Form { cell: 28.0, height: 24.0, margin: 8.0, glyph: 4.0 };

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Act {
    Minimize,
    Maximize,
    Close,
}

/// Dessine les boutons par-dessus tout le reste, même une boîte, puis décrit la barre à Windows.
pub fn show(ctx: &Context, mode: Mode, tell: &Tell) {
    let window = ctx.content_rect();
    let (form, handle, acts): (_, _, &[Act]) = match mode {
        Mode::Window => (USUAL, HANDLE, &[Act::Minimize, Act::Maximize, Act::Close]),
        Mode::Mini => (SMALL, MINI_HANDLE, &[Act::Minimize, Act::Close]),
        Mode::FullScreen => return tell(zones::Zones::default()),
    };
    let width = acts.iter().map(|_| form.cell).sum::<f32>();
    let group =
        Rect::from_center_size(pos2(window.right() - form.margin - width / 2.0, window.top() + handle / 2.0), vec2(width, form.height));
    let maximized = ctx.input(|input| input.viewport().maximized == Some(true));
    let mut maximize = None;
    Area::new(Id::unique("barre-de-titre")).order(Order::Tooltip).fixed_pos(group.min).constrain(false).show(ctx, |ui| {
        ui.set_clip_rect(window);
        ui.painter().rect_filled(group, form.height / 2.0, Color32::from_white_alpha(13));
        let mut left = group.left();
        for &act in acts {
            // Cliquable jusqu'au bord de l'écran : fenêtre agrandie, on ferme en visant le coin.
            let right = if act == Act::Close { window.right() } else { left + form.cell };
            let target = Rect::from_min_max(pos2(left, window.top()), pos2(right, group.bottom()));
            let center = pos2(left + form.cell / 2.0, group.center().y);
            if act == Act::Maximize {
                maximize = Some(target);
            }
            if button(ui, act, target, center, &form, maximized) {
                ctx.send_viewport_cmd(match act {
                    Act::Minimize => ViewportCommand::Minimized(true),
                    Act::Maximize => ViewportCommand::Maximized(!maximized),
                    Act::Close => ViewportCommand::Close,
                });
            }
            left += form.cell;
        }
    });
    tell(describe(ctx, window, handle, maximize));
}

fn button(ui: &Ui, act: Act, target: Rect, center: Pos2, form: &Form, maximized: bool) -> bool {
    let (label, light) = match act {
        Act::Minimize => ("Réduire la fenêtre", PEOPLE),
        Act::Maximize if maximized => ("Rétablir la fenêtre", music()),
        Act::Maximize => ("Agrandir la fenêtre", music()),
        Act::Close => ("Fermer Unisson", DANGER),
    };
    let id = Id::unique("barre-de-titre").with(act as u8);
    let response = ui.interact(target, id, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
    let hover = ui.ctx().animate_bool_with_time(id.with("survol"), response.hovered(), quick());
    let press = if response.is_pointer_button_down_on() { 0.9 } else { 1.0 };
    let radius = (form.height / 2.0 - 3.0) * press;
    if hover > 0.0 {
        ui.painter().circle_filled(center, radius, light.gamma_multiply(hover));
    }
    // Une fenêtre qui n'est plus au premier plan s'efface un peu.
    let rest = if ui.input(|input| input.focused) { mix(SOFT, TEXT, 0.3) } else { SOFT.gamma_multiply(0.6) };
    glyph(ui, act, center, form.glyph * press, mix(rest, ON_MUSIC, hover), maximized);
    widgets::focus_ring(ui, &response, Rect::from_center_size(center, vec2(2.0 * radius, 2.0 * radius)), 17);
    response.clicked()
}

/// Traits aux bouts ronds, comme les autres pictogrammes d'Unisson.
fn glyph(ui: &Ui, act: Act, center: Pos2, half: f32, color: Color32, maximized: bool) {
    let stroke = Stroke::new(1.7, color);
    let line = |from: Pos2, to: Pos2| {
        ui.painter().line_segment([from, to], stroke);
        for end in [from, to] {
            ui.painter().circle_filled(end, stroke.width / 2.0, color);
        }
    };
    match act {
        Act::Minimize => line(center - vec2(half, 0.0), center + vec2(half, 0.0)),
        Act::Close => {
            line(center - vec2(half, half) * 0.9, center + vec2(half, half) * 0.9);
            line(center + vec2(half, -half) * 0.9, center + vec2(-half, half) * 0.9);
        }
        Act::Maximize if maximized => {
            let front = Rect::from_min_max(center + vec2(-half, -half * 0.4), center + vec2(half * 0.4, half));
            ui.painter().rect_stroke(front.round_to_pixels(ui.pixels_per_point()), 2, stroke, StrokeKind::Middle);
            let back = |x: f32, y: f32| center + vec2(x * half, y * half);
            // La fenêtre de derrière ne montre que deux de ses côtés.
            let points = vec![back(-0.35, -1.0), back(0.7, -1.0), back(0.92, -0.92), back(1.0, -0.7), back(1.0, 0.35)];
            ui.painter().add(Shape::line(points, stroke));
        }
        Act::Maximize => {
            let square = Rect::from_center_size(center, vec2(2.0 * half, 2.0 * half)).round_to_pixels(ui.pixels_per_point());
            ui.painter().rect_stroke(square, 3, stroke, StrokeKind::Middle);
        }
    }
}

/// Tout ce qui se clique dans la barre reste à l'interface ; le reste déplace la fenêtre.
fn describe(ctx: &Context, window: Rect, handle: f32, maximize: Option<Rect>) -> zones::Zones {
    let scale = ctx.pixels_per_point();
    #[allow(clippy::cast_possible_truncation)]
    let pixels = |value: f32| (value * scale).round() as i32;
    let area = |rect: Rect| zones::Area {
        left: pixels(rect.left() - window.left()),
        top: pixels(rect.top() - window.top()),
        right: pixels(rect.right() - window.left()),
        bottom: pixels(rect.bottom() - window.top()),
    };
    let bar = window.with_max_y(window.top() + handle);
    let solid = if Popup::is_any_open(ctx) {
        // Un clic à côté d'un menu le ferme d'abord.
        vec![area(bar)]
    } else {
        ctx.viewport(|viewport| {
            let widgets = viewport.this_pass.widgets.layers().flat_map(|(_, widgets)| widgets);
            // Le voile derrière une boîte couvre tout : la fenêtre se déplace quand même.
            let clicks = widgets.filter(|widget| widget.enabled && widget.sense.senses_click() && !widget.rect.contains_rect(window));
            clicks.map(|widget| widget.interact_rect).filter(|rect| rect.is_positive() && rect.intersects(bar)).map(area).collect()
        })
    };
    zones::Zones { handle: pixels(handle), solid, maximize: maximize.map(area) }
}
