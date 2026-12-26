//! Interface d'Unisson, dessinée en Rust par la carte graphique.
//!
//! egui redessine la fenêtre à partir de l'état du cœur ([`unisson_core::State`]) dès que
//! quelque chose bouge, et dort le reste du temps. Aucune attente réseau ici : tout passe
//! par [`unisson_core::Core`].

mod app;
mod cx;
mod deck;
mod dialogs;
mod format;
mod icons;
mod pages;
mod people;
mod pictures;
pub mod player_view;
mod theme;
mod thread;
mod toasts;
mod tracks;
mod widgets;

pub use app::App;
