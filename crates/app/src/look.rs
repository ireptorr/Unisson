//! L'ambiance : la fenêtre prend la teinte de la pochette en cours.

use eframe::egui::{Color32, Direction, Mesh, Pos2, Rect, Shape, Ui, pos2, vec2};

use crate::theme::{GROUND, PANEL, mix};

pub const RADIUS: f32 = 12.0;

#[derive(Clone, Copy)]
pub struct Look {
    top: Color32,
    area: Rect,
    /// Fond des colonnes, à peine teinté.
    pub panel: Color32,
}

impl Look {
    pub fn new(area: Rect, tone: Option<Color32>) -> Self {
        let tint = |base, amount| tone.map_or(base, |tone| mix(base, tone, amount));
        Self { top: tint(GROUND, 0.34), area, panel: tint(PANEL, 0.05) }
    }

    /// Hauteur où la teinte s'est éteinte.
    fn end(&self) -> f32 {
        self.area.top() + self.area.height() * 0.62
    }

    /// Couleur du fond à cette hauteur.
    pub fn at(&self, y: f32) -> Color32 {
        mix(self.top, GROUND, (y - self.area.top()) / (self.end() - self.area.top()).max(1.0))
    }

    pub fn paint(&self, ui: &Ui) {
        ui.painter().rect_filled(self.area, 0, GROUND);
        if self.top != GROUND {
            ui.painter().add(Shape::gradient_rect(self.area.with_max_y(self.end()), Direction::TopDown, [self.top, GROUND]));
        }
    }

    /// Arrondit les coins de ce qui vient d'être dessiné dans `rect`, en y reposant le fond.
    pub fn round(&self, ui: &Ui, rect: Rect) {
        let mut mesh = Mesh::default();
        for (corner, x, y) in [
            (rect.left_top(), 1.0, 1.0),
            (rect.right_top(), -1.0, 1.0),
            (rect.left_bottom(), 1.0, -1.0),
            (rect.right_bottom(), -1.0, -1.0),
        ] {
            self.corner(&mut mesh, corner, x, y);
        }
        ui.painter().add(Shape::mesh(mesh));
    }

    fn corner(&self, mesh: &mut Mesh, corner: Pos2, x: f32, y: f32) {
        const STEPS: u8 = 10;
        // Un bord d'un demi-pixel de chaque côté adoucit l'arc.
        let soft = 0.6;
        let center = corner + vec2(x * RADIUS, y * RADIUS);
        let first = u32::try_from(mesh.vertices.len()).unwrap_or(0);
        mesh.colored_vertex(corner, self.at(corner.y));
        for step in 0..=STEPS {
            let angle = std::f32::consts::FRAC_PI_2 * f32::from(step) / f32::from(STEPS);
            let point = |radius: f32| pos2(center.x - x * radius * angle.cos(), center.y - y * radius * angle.sin());
            let (outer, inner) = (point(RADIUS + soft), point(RADIUS - soft));
            // L'arc extérieur ne doit pas sortir du coin.
            let outer = if x > 0.0 { pos2(outer.x.max(corner.x), outer.y) } else { pos2(outer.x.min(corner.x), outer.y) };
            let outer = if y > 0.0 { pos2(outer.x, outer.y.max(corner.y)) } else { pos2(outer.x, outer.y.min(corner.y)) };
            mesh.colored_vertex(outer, self.at(outer.y));
            mesh.colored_vertex(inner, Color32::TRANSPARENT);
        }
        for step in 0..u32::from(STEPS) {
            let (outer, inner) = (first + 1 + 2 * step, first + 2 + 2 * step);
            mesh.add_triangle(first, outer, outer + 2);
            mesh.add_triangle(outer, inner, outer + 2);
            mesh.add_triangle(inner, inner + 2, outer + 2);
        }
    }
}
