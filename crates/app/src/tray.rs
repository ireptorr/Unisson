//! L'icône près de l'horloge, qui garde Unisson ouvert sans sa fenêtre.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Ce que la fenêtre peut lui demander.
#[derive(Clone)]
pub struct Hide {
    hide: Arc<dyn Fn()>,
    /// « Quitter » a été choisi dans son menu : cette fois, fermer ferme.
    quit: Arc<AtomicBool>,
}

impl Hide {
    pub fn now(&self) {
        (self.hide)();
    }

    pub fn leaving(&self) -> bool {
        self.quit.load(Ordering::Relaxed)
    }
}

#[cfg(windows)]
mod icon {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use eframe::CreationContext;
    use unisson_core::{Command, RemoteControl, State};
    use unisson_windows::tray::{Press, Shown, Tray as Icon};

    use super::Hide;

    pub struct Tray(Icon);

    fn shown(state: &State) -> Shown {
        let playing = !state.player.paused;
        let track = state.player.track.as_ref();
        Shown {
            tip: track.map_or_else(|| "Unisson".to_owned(), |track| format!("{} · {}", track.name, track.artist_names())),
            ready: track.is_some(),
            playing,
            wanted: state.focus_requests,
        }
    }

    impl Tray {
        pub fn open(window: &CreationContext, core: RemoteControl) -> anyhow::Result<(Self, Hide)> {
            let quit = Arc::new(AtomicBool::new(false));
            let (player, leaving, ctx) = (core.clone(), Arc::clone(&quit), window.egui_ctx.clone());
            let press = move |press| {
                match press {
                    Press::Open => {}
                    Press::Quit => leaving.store(true, Ordering::Relaxed),
                    Press::Toggle => core.send(Command::Toggle),
                    Press::Next => core.send(Command::Next),
                    Press::Previous => core.send(Command::Previous),
                }
                ctx.request_repaint();
            };
            let icon = Icon::install(window, move || shown(&player.state()), press)?;
            Ok((Self(icon), Hide { hide: Arc::new(move || icon.hide()), quit }))
        }

        pub fn refresh(&self) {
            self.0.refresh();
        }
    }
}

#[cfg(not(windows))]
mod icon {
    use eframe::CreationContext;
    use unisson_core::RemoteControl;

    use super::Hide;

    pub struct Tray;

    impl Tray {
        /// Ailleurs que sous Windows, fermer réduit la fenêtre, simplement.
        pub fn open(_window: &CreationContext, _core: RemoteControl) -> anyhow::Result<(Self, Hide)> {
            anyhow::bail!("seulement sous Windows")
        }

        pub fn refresh(&self) {}
    }
}

pub use icon::Tray;
