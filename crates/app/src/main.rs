// Pas de console derrière la fenêtre, sauf pendant le développement.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::fs::File;
use std::path::Path;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use eframe::egui::{self, IconData, ViewportBuilder};
use eframe::{egui_wgpu, wgpu};
use tracing_subscriber::EnvFilter;
use unisson_app::player_view::PlayerView;
use unisson_app::taskbar::Taskbar;
use unisson_app::tray::Tray;
use unisson_app::{App, LEAST_WINDOW, USUAL_WINDOW};
use unisson_core::{AFTER_UPDATE, Command, Config, Core, Wake, focus_running};

struct Window {
    app: App,
    // Lâchée avec la fenêtre : le lecteur s'arrête en même temps.
    _player: Option<PlayerView>,
}

impl eframe::App for Window {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.app.ui(ui, frame);
    }

    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        self.app.clear_color(visuals)
    }

    fn persist_egui_memory(&self) -> bool {
        self.app.persist_egui_memory()
    }
}

fn icon() -> IconData {
    let image = image::load_from_memory(include_bytes!("../assets/icon.png")).expect("icône livrée avec le programme").into_rgba8();
    IconData { width: image.width(), height: image.height(), rgba: image.into_raw() }
}

/// Sans console, une erreur au démarrage serait invisible : elle s'affiche dans une boîte.
fn main() {
    if let Err(error) = run() {
        tracing::error!("{error:#}");
        #[cfg(windows)]
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title("Unisson n'a pas pu démarrer")
            .set_description(format!("{error:#}\n\nLe détail est dans %LOCALAPPDATA%\\Unisson\\unisson.log."))
            .show();
        std::process::exit(1);
    }
}

/// Le journal va dans un fichier quand il n'y a pas de console, et repart de zéro à chaque lancement.
/// Celui d'avant reste à côté : ce qui a mal tourné s'est souvent passé avant de rouvrir.
fn start_log(data: &Path) {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("warn,unisson_core=info,unisson_app=info"));
    let log = tracing_subscriber::fmt().with_env_filter(filter);
    let file = if cfg!(all(windows, not(debug_assertions))) {
        let log = data.join("unisson.log");
        let _ = std::fs::rename(&log, data.join("unisson.precedent.log"));
        std::fs::create_dir_all(data).and_then(|()| File::create(log)).ok()
    } else {
        None
    };
    match file {
        Some(file) => log.with_ansi(false).with_writer(file).init(),
        None => log.with_writer(std::io::stderr).init(),
    }
}

/// Après une mise à jour, laisse à la version précédente le temps de rendre le port local.
fn start_core(config: &Config, wake: Wake) -> anyhow::Result<Core> {
    let updated = std::env::args().any(|argument| argument == AFTER_UPDATE);
    let end = Instant::now() + if updated { Duration::from_secs(10) } else { Duration::ZERO };
    loop {
        match Core::start(config.clone(), Arc::clone(&wake)) {
            Err(_) if Instant::now() < end => std::thread::sleep(Duration::from_millis(150)),
            outcome => return outcome,
        }
    }
}

/// Sans accélération, le processeur dessine : plus lent, mais il se passe d'un pilote graphique capricieux.
fn graphics(hardware: bool) -> egui_wgpu::WgpuConfiguration {
    let mut options = egui_wgpu::WgpuConfiguration::default();
    if !hardware && let egui_wgpu::WgpuSetup::CreateNew(setup) = &mut options.wgpu_setup {
        setup.native_adapter_selector = Some(Arc::new(|adapters, _| {
            let software = |adapter: &&wgpu::Adapter| adapter.get_info().device_type == wgpu::DeviceType::Cpu;
            adapters.iter().find(software).or(adapters.first()).cloned().ok_or_else(|| "aucun moyen de dessiner".to_owned())
        }));
    }
    options
}

#[cfg(windows)]
fn frame(creation: &eframe::CreationContext, app: App) -> App {
    let [red, green, blue, _] = unisson_app::GROUND.to_array();
    match unisson_windows::frame::Frame::install(creation, [red, green, blue]) {
        Ok(frame) => app.framed(move |zones| frame.update(zones)),
        Err(error) => {
            tracing::warn!(%error, "la fenêtre garde la barre de titre de Windows");
            creation.egui_ctx.send_viewport_cmd(egui::ViewportCommand::Decorations(true));
            app
        }
    }
}

#[cfg(not(windows))]
fn frame(_creation: &eframe::CreationContext, app: App) -> App {
    app
}

/// Fermée réduite, la fenêtre a pu retenir une taille minuscule. Si elle se rouvre agrandie, rien ne
/// se voit d'abord, mais elle tombe à cette taille dès qu'on la déplace.
fn usable_size(window: ViewportBuilder) -> ViewportBuilder {
    let least = egui::Vec2::from(LEAST_WINDOW);
    if window.inner_size.is_some_and(|size| size.x < least.x || size.y < least.y) { window.with_inner_size(USUAL_WINDOW) } else { window }
}

fn run() -> anyhow::Result<()> {
    let config = Config::from_env()?;
    // Le cœur démarre avant la fenêtre : il la réveillera dès qu'elle existera.
    let window = Arc::new(OnceLock::<egui::Context>::new());
    let taskbar = Arc::new(OnceLock::<Taskbar>::new());
    let tray = Arc::new(OnceLock::<Tray>::new());
    let wake = {
        let (window, taskbar, tray) = (Arc::clone(&window), Arc::clone(&taskbar), Arc::clone(&tray));
        Arc::new(move || {
            if let Some(ctx) = window.get() {
                ctx.request_repaint();
            }
            if let Some(taskbar) = taskbar.get() {
                taskbar.refresh();
            }
            if let Some(tray) = tray.get() {
                tray.refresh();
            }
        })
    };
    let (port, data) = (config.port, config.data.clone());
    let core = match start_core(&config, wake) {
        Ok(core) => core,
        // Le port est pris : sans doute par Unisson lui-même, déjà ouvert.
        Err(_) if focus_running(port) => return Ok(()),
        Err(error) => return Err(error),
    };
    start_log(&data);

    let preferences = core.state().session.preferences.clone();
    let options = eframe::NativeOptions {
        wgpu_options: graphics(preferences.hardware),
        viewport: ViewportBuilder::default()
            .with_title("Unisson")
            .with_app_id("unisson")
            .with_inner_size(USUAL_WINDOW)
            .with_min_inner_size(LEAST_WINDOW)
            .with_icon(icon())
            // Sous Windows, Unisson dessine lui-même sa barre de titre.
            .with_decorations(!cfg!(windows)),
        persistence_path: Some(data.join("fenetre.ron")),
        window_builder: Some(Box::new(usable_size)),
        ..Default::default()
    };
    let open = move |creation: &eframe::CreationContext| {
        let _ = window.set(creation.egui_ctx.clone());
        let player = PlayerView::open(creation, &core, &data);
        if let Err(error) = &player {
            tracing::error!(%error, "vue du lecteur indisponible");
            core.send(Command::PlayerUnavailable);
        }
        match Taskbar::open(creation, core.remote_control()) {
            Ok(buttons) => drop(taskbar.set(buttons)),
            Err(error) => tracing::warn!(%error, "pas de boutons dans la barre des tâches"),
        }
        let icon = Tray::open(creation, core.remote_control());
        let mut app = frame(creation, App::new(&creation.egui_ctx, core));
        match icon {
            Ok((icon, hide)) => {
                let _ = tray.set(icon);
                app.hide_with(hide);
            }
            Err(error) => tracing::warn!(%error, "pas d'icône près de l'horloge"),
        }
        Ok(Box::new(Window { app, _player: player.ok() }) as Box<dyn eframe::App>)
    };
    eframe::run_native("Unisson", options, Box::new(open))
        .map_err(|error| anyhow::anyhow!("la fenêtre ne s'ouvre pas, sans doute à cause du pilote de la carte graphique ({error})"))
}
