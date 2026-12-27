//! À quoi sert chaque endroit d'une fenêtre qui dessine elle-même sa barre de titre.

/// Rectangle en pixels de l'écran, compté depuis le coin de la fenêtre. Le bord droit et le bas n'en font pas partie.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Area {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Area {
    fn contains(self, x: i32, y: i32) -> bool {
        (self.left..self.right).contains(&x) && (self.top..self.bottom).contains(&y)
    }
}

/// Ce que l'interface vient de dessiner.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Zones {
    /// Hauteur, depuis le haut, où l'on attrape la fenêtre.
    pub handle: i32,
    /// Ce qui se clique dans cette hauteur, et ne déplace donc pas la fenêtre.
    pub solid: Vec<Area>,
    /// Le bouton qui agrandit : Windows 11 y propose ses dispositions.
    pub maximize: Option<Area>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hit {
    /// À l'interface.
    Inside,
    /// Déplace la fenêtre.
    Handle,
    Maximize,
    /// Change la taille : de quel côté, en largeur puis en hauteur (-1, 0 ou 1).
    Edge(i8, i8),
}

impl Zones {
    /// `border` : épaisseur des bords qui se tirent, zéro si la fenêtre ne change pas de taille.
    pub fn hit(&self, (x, y): (i32, i32), (width, height): (i32, i32), border: i32) -> Hit {
        let side = |at: i32, size: i32, reach: i32| {
            if at < reach {
                -1
            } else if at >= size - reach {
                1
            } else {
                0
            }
        };
        if border > 0 {
            let edge = (side(x, width, border), side(y, height, border));
            if edge != (0, 0) {
                // Près d'un coin, on tire les deux côtés à la fois.
                return Hit::Edge(side(x, width, 2 * border), side(y, height, 2 * border));
            }
        }
        if self.maximize.is_some_and(|area| area.contains(x, y)) {
            Hit::Maximize
        } else if y < self.handle && !self.solid.iter().any(|area| area.contains(x, y)) {
            Hit::Handle
        } else {
            Hit::Inside
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (i32, i32) = (1000, 700);

    fn zones() -> Zones {
        let button = Area { left: 900, top: 0, right: 940, bottom: 60 };
        Zones { handle: 64, solid: vec![Area { left: 300, top: 10, right: 700, bottom: 54 }, button], maximize: Some(button) }
    }

    #[test]
    fn le_haut_deplace_la_fenetre_sauf_sur_ce_qui_se_clique() {
        let hit = |x, y| zones().hit((x, y), SIZE, 8);
        assert_eq!(hit(200, 30), Hit::Handle);
        assert_eq!(hit(500, 30), Hit::Inside);
        assert_eq!(hit(500, 58), Hit::Handle, "sous la recherche");
        assert_eq!(hit(920, 30), Hit::Maximize);
        assert_eq!(hit(200, 64), Hit::Inside);
    }

    #[test]
    fn les_bords_changent_la_taille() {
        let hit = |x, y| zones().hit((x, y), SIZE, 8);
        assert_eq!(hit(500, 0), Hit::Edge(0, -1));
        assert_eq!(hit(0, 350), Hit::Edge(-1, 0));
        assert_eq!(hit(999, 699), Hit::Edge(1, 1));
        assert_eq!(hit(12, 2), Hit::Edge(-1, -1), "près du coin");
        assert_eq!(hit(920, 3), Hit::Edge(0, -1), "avant le bouton");
    }

    #[test]
    fn agrandie_la_fenetre_n_a_plus_de_bords() {
        assert_eq!(zones().hit((920, 0), SIZE, 0), Hit::Maximize);
        assert_eq!(zones().hit((0, 0), SIZE, 0), Hit::Handle);
        assert_eq!(Zones::default().hit((0, 0), SIZE, 0), Hit::Inside);
    }
}
