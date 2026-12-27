//! La vue web invisible qui porte le lecteur officiel de Spotify.
//!
//! Spotify ne fournit son lecteur que sous forme de page web protégée : c'est la seule
//! chose que cette vue affiche, et personne ne la voit.

#[cfg(windows)]
mod view {
    use eframe::CreationContext;
    use unisson_core::Core;
    use wry::dpi::{LogicalPosition, LogicalSize};
    use wry::{Rect, WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows};

    /// Les fonctions retirées par wry par défaut, puis de quoi jouer fenêtre réduite.
    const ARGUMENTS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection \
        --autoplay-policy=no-user-gesture-required --disable-background-timer-throttling \
        --disable-renderer-backgrounding --disable-backgrounding-occluded-windows";

    pub struct PlayerView {
        _view: WebView,
        _context: WebContext,
    }

    impl PlayerView {
        pub fn open(window: &CreationContext, core: &Core, data: &std::path::Path) -> anyhow::Result<Self> {
            let mut context = WebContext::new(Some(data.join(unisson_core::PLAYER_DATA)));
            let preferences = &core.state().session.preferences;
            let mut arguments = ARGUMENTS.to_owned();
            if let Some(proxy) = preferences.proxy.as_deref().and_then(unisson_core::clean_proxy) {
                arguments.push_str(&format!(" --proxy-server={proxy}"));
            }
            if !preferences.hardware {
                arguments.push_str(" --disable-gpu");
            }
            let origin = core.player_page().to_owned();
            let view = WebViewBuilder::new_with_web_context(&mut context)
                .with_additional_browser_args(arguments)
                // La clé n'est donnée qu'à notre page, jamais au cadre de Spotify.
                .with_initialization_script_for_main_only(format!("window.unissonKey = '{}';", core.player_key()), true)
                // Le traitement du son va dans tous les cadres, et ne s'active que dans celui du lecteur.
                .with_initialization_script_for_main_only(Core::sound_script(), false)
                .with_url(core.player_page())
                .with_navigation_handler(move |url| url == origin || url.starts_with("https://sdk.scdn.co/"))
                .with_bounds(Rect { position: LogicalPosition::new(0, 0).into(), size: LogicalSize::new(1, 1).into() })
                .with_focused(false)
                .build_as_child(window)?;
            Ok(Self { _view: view, _context: context })
        }
    }
}

#[cfg(not(windows))]
mod view {
    use eframe::CreationContext;
    use unisson_core::Core;

    pub struct PlayerView;

    impl PlayerView {
        /// Ailleurs que sous Windows, la page s'ouvre à la main dans un navigateur : utile pour développer.
        pub fn open(_window: &CreationContext, core: &Core, _data: &std::path::Path) -> anyhow::Result<Self> {
            tracing::warn!("lecteur à ouvrir dans un navigateur : {}#{}", core.player_page(), core.player_key());
            Ok(Self)
        }
    }
}

pub use view::PlayerView;
