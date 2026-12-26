//! Ce que l'utilisateur voit des nouvelles versions : un bouton quand l'une est prête, et une ligne dans les réglages.

use eframe::egui::{Align, Layout, Rect, Ui, UiBuilder, pos2, vec2};
use unisson_core::{Command, Update};

use crate::cx::{Ask, Cx};
use crate::widgets::{Tone, bar, button, hint};

const BUTTON: f32 = 116.0;

/// Le bouton de la barre du haut, à gauche de `right`. Rend la place qu'il prend.
pub fn restart_button(ui: &mut Ui, cx: &mut Cx, right: f32, y: f32) -> f32 {
    let Update::Ready(version) = cx.core.update() else { return 0.0 };
    let rect = Rect::from_min_max(pos2(right - BUTTON, y - 18.0), pos2(right, y + 18.0));
    let mut place = ui.new_child(UiBuilder::new().max_rect(rect).layout(Layout::right_to_left(Align::Center)));
    let restart = button(&mut place, "Redémarrer", Tone::Main);
    if restart.on_hover_text(format!("Unisson {version} est installé. Redémarre pour en profiter.")).clicked() {
        cx.asks.push(Ask::Restart);
    }
    BUTTON + 8.0
}

/// Annonce une seule fois la version prête. `told` retient laquelle.
pub fn announce(cx: &Cx, told: &mut Option<String>) {
    if let Update::Ready(version) = cx.core.update()
        && told.as_ref() != Some(&version)
    {
        cx.send(Command::Notify(format!("Unisson {version} est installé. Il s'ouvrira au prochain lancement.")));
        *told = Some(version);
    }
}

pub fn settings(ui: &mut Ui, cx: &mut Cx) {
    let step = cx.core.update();
    let text = match &step {
        Update::Off => return,
        Update::Looking => "Recherche d'une nouvelle version…".to_owned(),
        Update::Latest => "Tu as la dernière version. Les suivantes s'installeront toutes seules.".to_owned(),
        Update::Downloading(version) => format!("Téléchargement d'Unisson {version}…"),
        Update::Ready(version) => format!("Unisson {version} est installé. Il s'ouvrira au prochain lancement."),
        Update::Failed => "La mise à jour n'a pas abouti. Unisson réessaiera tout seul.".to_owned(),
    };
    hint(ui, &text);
    bar(ui, |ui| match step {
        Update::Ready(_) => {
            if button(ui, "Redémarrer maintenant", Tone::Main).clicked() {
                cx.asks.push(Ask::Restart);
            }
        }
        Update::Latest | Update::Failed => {
            if button(ui, "Chercher une mise à jour", Tone::Quiet).clicked() {
                cx.core.look_for_update();
            }
        }
        Update::Off | Update::Looking | Update::Downloading(_) => {
            ui.allocate_space(vec2(0.0, 0.0));
        }
    });
}
