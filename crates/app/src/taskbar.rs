//! Les boutons de lecture dans l'aperçu de la barre des tâches de Windows.

#[cfg(windows)]
mod buttons {
    use eframe::CreationContext;
    use unisson_core::{Command, RemoteControl};
    use unisson_windows::taskbar::{Buttons, Press, Shown};

    pub struct Taskbar(Buttons);

    impl Taskbar {
        pub fn open(window: &CreationContext, core: RemoteControl) -> anyhow::Result<Self> {
            let player = core.clone();
            let look = move || {
                let state = player.state();
                Shown { ready: state.player.track.is_some(), playing: !state.player.paused }
            };
            let press = move |press| {
                core.send(match press {
                    Press::Previous => Command::Previous,
                    Press::Toggle => Command::Toggle,
                    Press::Next => Command::Next,
                });
            };
            Ok(Self(Buttons::install(window, look, press)?))
        }

        pub fn refresh(&self) {
            self.0.refresh();
        }
    }
}

#[cfg(not(windows))]
mod buttons {
    use eframe::CreationContext;
    use unisson_core::RemoteControl;

    pub struct Taskbar;

    impl Taskbar {
        pub fn open(_window: &CreationContext, _core: RemoteControl) -> anyhow::Result<Self> {
            Ok(Self)
        }

        pub fn refresh(&self) {}
    }
}

pub use buttons::Taskbar;
