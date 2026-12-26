// Pas de console derrière la fenêtre, sauf pendant le développement.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::{Arc, OnceLock};

use eframe::egui::{self, IconData, ViewportBuilder};
use tracing_subscriber::EnvFilter;
use unisson_app::App;
use unisson_app::player_view::PlayerView;
use unisson_core::{Command, Config, Core, focus_running};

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

fn main() -> anyhow::Result<()> {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("warn,unisson_core=info,unisson_app=info"));
    tracing_subscriber::fmt().with_env_filter(filter).with_writer(std::io::stderr).init();

    let config = Config::from_env()?;
    // Le cœur démarre avant la fenêtre : il la réveillera dès qu'elle existera.
    let window = Arc::new(OnceLock::<egui::Context>::new());
    let wake = {
        let window = Arc::clone(&window);
        Arc::new(move || {
            if let Some(ctx) = window.get() {
                ctx.request_repaint();
            }
        })
    };
    let (port, data) = (config.port, config.data.clone());
    let core = match Core::start(config, wake) {
        Ok(core) => core,
        // Le port est pris : sans doute par Unisson lui-même, déjà ouvert.
        Err(_) if focus_running(port) => return Ok(()),
        Err(error) => return Err(error),
    };

    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_title("Unisson")
            .with_app_id("unisson")
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([940.0, 600.0])
            .with_icon(icon()),
        persistence_path: Some(data.join("fenetre.ron")),
        ..Default::default()
    };
    let run = move |creation: &eframe::CreationContext| {
        let _ = window.set(creation.egui_ctx.clone());
        let player = PlayerView::open(creation, &core, &data);
        if let Err(error) = &player {
            tracing::error!(%error, "vue du lecteur indisponible");
            core.send(Command::PlayerUnavailable);
        }
        let app = App::new(&creation.egui_ctx, core);
        Ok(Box::new(Window { app, _player: player.ok() }) as Box<dyn eframe::App>)
    };
    eframe::run_native("Unisson", options, Box::new(run)).map_err(|error| anyhow::anyhow!("fenêtre impossible à ouvrir : {error}"))
}
