//! Ce qu'Unisson demande directement à Windows, et que ses bibliothèques ne font pas.
//!
//! - [`taskbar`] : titre précédent, pause et titre suivant dans l'aperçu de la barre des tâches ;
//! - [`tray`] : l'icône près de l'horloge ;
//! - [`frame`] : la barre de titre dessinée par l'interface ;
//! - [`autostart`] : lancement avec la session.
//!
//! Seul le calcul des [`zones`] existe sur les autres systèmes.

#[cfg(windows)]
pub mod autostart;
#[cfg(windows)]
pub mod frame;
#[cfg(any(windows, test))]
mod glyph;
#[cfg(windows)]
pub mod taskbar;
#[cfg(windows)]
pub mod tray;
pub mod zones;
