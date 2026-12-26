//! Appareils Spotify Connect : où joue la musique, et comment la déplacer.

use eframe::egui::{Popup, Ui, pos2, vec2};
use unisson_core::Command;

use crate::cx::Cx;
use crate::icons;
use crate::theme::{SOFT, TEXT, body, music, strong};
use crate::widgets::{self, IconButton, menu_item, menu_separator, paint_line};

fn icon(kind: &str) -> char {
    match kind.to_ascii_lowercase().as_str() {
        "smartphone" => icons::SMARTPHONE,
        "tablet" => icons::TABLET,
        "tv" | "castvideo" | "stb" => icons::TV,
        "computer" => icons::LAPTOP,
        "automobile" => icons::CAR,
        _ => icons::SPEAKER,
    }
}

pub fn button(ui: &Ui, cx: &mut Cx, center: eframe::egui::Pos2, id: eframe::egui::Id) {
    let elsewhere = cx.state.devices.remote.is_some();
    let button = IconButton::new(icons::DEVICES, "Appareils").lit(elsewhere, music()).show(ui, center, id);
    if button.clicked() {
        cx.send(Command::RefreshDevices);
    }
    widgets::menu(Popup::menu(&button), |ui| list(ui, cx));
}

fn list(ui: &mut Ui, cx: &mut Cx) {
    let state = std::sync::Arc::clone(&cx.state);
    let devices = &state.devices;
    let (_, rect) = ui.allocate_space(vec2(ui.available_width(), 46.0));
    paint_line(ui, pos2(rect.left() + 12.0, rect.top() + 13.0), "Lecture sur", body(13.0), SOFT, rect.width());
    let now = devices.remote.as_ref().map_or("Cet ordinateur", |device| &device.name);
    paint_line(ui, pos2(rect.left() + 12.0, rect.top() + 32.0), now, strong(14.5), music(), rect.width() - 20.0);
    menu_separator(ui);
    if devices.remote.is_some() && menu_item(ui, icons::LAPTOP, "Cet ordinateur", false) {
        cx.send(Command::UseDevice(None));
    }
    // Notre propre lecteur figure dans la liste de Spotify sous le nom de l'application.
    let others: Vec<_> = devices
        .list
        .iter()
        .filter(|device| device.name != "Unisson" && devices.remote.as_ref().is_none_or(|remote| remote.id != device.id))
        .collect();
    for device in &others {
        if device.restricted {
            let (_, rect) = ui.allocate_space(vec2(ui.available_width(), 34.0));
            paint_line(ui, pos2(rect.left() + 40.0, rect.center().y), &device.name, body(14.0), SOFT, rect.width() - 50.0);
        } else if menu_item(ui, icon(&device.kind), &device.name, false) {
            cx.send(Command::UseDevice(Some((*device).clone())));
        }
    }
    if others.is_empty() {
        let text = if devices.loading { "Recherche…" } else { "Ouvre Spotify sur un autre appareil pour le voir ici." };
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.add_space(12.0);
            ui.add(
                eframe::egui::Label::new(eframe::egui::RichText::new(text).size(13.0).color(if devices.loading { TEXT } else { SOFT }))
                    .wrap(),
            );
        });
        ui.add_space(6.0);
    }
}
