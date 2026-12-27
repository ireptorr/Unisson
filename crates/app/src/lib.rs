//! Interface d'Unisson, dessinée en Rust par la carte graphique.
//!
//! egui redessine la fenêtre à partir de l'état du cœur ([`unisson_core::State`]) dès que
//! quelque chose bouge, et dort le reste du temps. Aucune attente réseau ici : tout passe
//! par [`unisson_core::Core`].

mod app;
mod bar;
mod canvas;
mod caption;
mod cards;
mod cover;
mod cx;
mod devices;
mod dialogs;
mod format;
mod hearts;
mod icons;
mod look;
mod news;
mod pages;
mod palette;
mod people;
mod pictures;
pub mod player_view;
mod shelf;
mod side;
mod sidebar;
mod sound;
mod spotify_people;
mod spotify_thread;
mod stage;
pub mod taskbar;
mod theme;
mod thread;
mod toasts;
mod tracks;
mod transport;
pub mod tray;
mod update;
mod widgets;

pub use crate::app::{App, LEAST_WINDOW, USUAL_WINDOW};
pub use crate::theme::GROUND;
