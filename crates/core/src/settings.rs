use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use anyhow::Context as _;
use serde::{Deserialize, Serialize};
use url::Url;

use crate::concerts::Place;
use crate::spotify::model::Track;

const FILE: &str = "settings.json";
const CLIENT_ID_CHARS: usize = 32;
/// Fournis à la compilation pour distribuer un exécutable prêt à l'emploi à ses amis.
const BUILT_IN_CLIENT_ID: Option<&str> = option_env!("UNISSON_CLIENT_ID");
const BUILT_IN_SERVER: Option<&str> = option_env!("UNISSON_SERVER");

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Values {
    pub client_id: Option<String>,
    pub server: Option<String>,
    /// Compte d'amis supprimé : il ne se recrée que si l'utilisateur le demande.
    pub friends_off: bool,
    pub volume: Option<f32>,
    /// Accord donné aux Jams de Spotify, après l'avertissement.
    pub spotify_jams: bool,
    /// Playlists, albums et artistes lancés, le dernier d'abord.
    pub recent: Vec<String>,
    /// Où la musique s'est arrêtée, pour reprendre au prochain lancement.
    pub last: Option<Last>,
    pub preferences: Preferences,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Last {
    pub track: Track,
    pub context: Option<String>,
    pub position_ms: u64,
}

/// Choix de l'utilisateur, tenus par l'interface.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub narrow_library: bool,
    /// Largeur choisie à la souris pour chaque colonne ; `None` suit la fenêtre.
    pub library_width: Option<f32>,
    pub panel_width: Option<f32>,
    pub library_view: LibraryView,
    pub library_sort: LibrarySort,
    /// Adresses gardées en haut de la bibliothèque.
    pub pins: Vec<String>,
    pub folders: Vec<Folder>,
    /// Dossiers de l'appli Spotify dépliés ici.
    pub open_folders: Vec<String>,
    /// Une ligne par titre, sans pochette.
    pub compact_tracks: bool,

    /// La fenêtre prend la couleur de la pochette en cours.
    pub ambience: bool,
    pub accent: Accent,
    /// 1 pour la taille normale.
    pub zoom: f32,
    pub reduced_motion: bool,
    pub start_page: StartPage,
    pub start_minimized: bool,
    /// Fermer la fenêtre la réduit et laisse jouer la musique.
    pub close_minimizes: bool,
    /// Temps restant à la place de la durée.
    pub remaining_time: bool,
    /// Lancer un titre ouvre son panneau à droite.
    pub panel_on_play: bool,
    /// Vidéo en boucle à la place de la pochette, quand l'artiste en a mis une.
    pub canvas: bool,
    /// Le DJ parle entre les titres.
    pub dj_voice: bool,

    /// Des titres du même genre prennent la suite quand la musique se termine.
    pub autoplay: bool,
    /// Le bouton aléatoire propose aussi d'ajouter des suggestions.
    pub smart_shuffle: bool,
    pub hide_explicit: bool,
    pub sound: Sound,
    /// Suggestions tirées des bases ouvertes MusicBrainz, ListenBrainz et Wikipédia.
    pub discover: bool,
    /// Garder sur cet ordinateur ce qui a été écouté.
    pub keep_listens: bool,

    /// Montrer le titre en cours sur le profil Discord.
    pub discord: bool,
    /// Ni historique, ni Discord, ni amis par code. S'éteint au prochain lancement, comme chez Spotify.
    #[serde(skip)]
    pub private: bool,

    pub local: LocalFiles,
    /// Titres et artistes à ne plus jouer.
    pub hidden: Vec<Hidden>,
    /// Prévenir quand un artiste suivi sort quelque chose.
    pub announce_releases: bool,
    /// Sorties déjà signalées, et le jour où on les a cherchées.
    pub known_releases: Vec<String>,
    pub releases_day: String,
    /// Sorties que la cloche signale encore.
    pub new_releases: usize,
    /// Adresse d'un serveur mandataire, appliquée au lancement.
    pub proxy: Option<String>,
    /// Laisser la carte graphique dessiner. S'applique au lancement.
    pub hardware: bool,

    pub searches: Vec<String>,
    /// Où chercher des concerts ; `None` suit la ville du compte Spotify.
    pub concert_place: Option<Place>,
    /// En kilomètres.
    pub concert_radius: u32,
    /// Amis et jams propres à Unisson, par codes, à travers son serveur. Sans eux, l'application ne le contacte pas.
    pub codes: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            narrow_library: false,
            library_width: None,
            panel_width: None,
            library_view: LibraryView::default(),
            library_sort: LibrarySort::default(),
            pins: Vec::new(),
            folders: Vec::new(),
            open_folders: Vec::new(),
            compact_tracks: false,
            ambience: true,
            accent: Accent::default(),
            zoom: 1.0,
            reduced_motion: false,
            start_page: StartPage::default(),
            start_minimized: false,
            close_minimizes: false,
            remaining_time: false,
            panel_on_play: false,
            canvas: true,
            dj_voice: true,
            autoplay: true,
            smart_shuffle: true,
            hide_explicit: false,
            sound: Sound::default(),
            discover: true,
            keep_listens: true,
            discord: true,
            private: false,
            local: LocalFiles::default(),
            hidden: Vec::new(),
            announce_releases: true,
            known_releases: Vec::new(),
            releases_day: String::new(),
            new_releases: 0,
            proxy: None,
            hardware: true,
            searches: Vec::new(),
            concert_place: None,
            concert_radius: 100,
            codes: false,
        }
    }
}

impl Preferences {
    pub fn hides(&self, uri: &str) -> bool {
        self.hidden.iter().any(|hidden| hidden.uri == uri)
    }

    /// Le cache s'il était montré, le remontre sinon.
    pub fn toggle_hidden(&mut self, uri: &str, name: &str) {
        if self.hides(uri) {
            self.hidden.retain(|hidden| hidden.uri != uri);
        } else {
            self.hidden.push(Hidden { uri: uri.to_owned(), name: name.to_owned() });
        }
    }
}

/// Titre ou artiste que l'utilisateur ne veut plus entendre.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hidden {
    pub uri: String,
    pub name: String,
}

/// Dossiers où chercher de la musique sur cet ordinateur.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LocalFiles {
    /// Rien n'est lu tant que l'utilisateur ne l'a pas demandé.
    pub on: bool,
    pub music: bool,
    pub downloads: bool,
    pub folders: Vec<PathBuf>,
}

impl Default for LocalFiles {
    fn default() -> Self {
        Self { on: false, music: true, downloads: true, folders: Vec::new() }
    }
}

impl LocalFiles {
    pub fn sources(&self) -> Vec<PathBuf> {
        if !self.on {
            return Vec::new();
        }
        let usual = [self.music.then(dirs::audio_dir), self.downloads.then(dirs::download_dir)];
        usual.into_iter().flatten().flatten().chain(self.folders.iter().cloned()).collect()
    }
}

/// Nombre de bandes de l'égaliseur, celles de Spotify : 60, 150 et 400 Hz, 1, 2,4 et 15 kHz.
pub const BANDS: usize = 6;

/// Réglages du son. Ceux d'origine laissent le lecteur de Spotify exactement tel quel.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sound {
    pub quality: Quality,
    /// En secondes ; 0 pour aucun.
    pub crossfade: u8,
    pub gapless: bool,
    pub equalizer: bool,
    /// Gain de chaque bande, en décibels.
    pub gains: [f32; BANDS],
    pub normalize: bool,
    pub level: Level,
    pub mono: bool,
    pub podcast_speed: f32,
}

impl Default for Sound {
    fn default() -> Self {
        Self {
            quality: Quality::default(),
            crossfade: 0,
            gapless: false,
            equalizer: false,
            gains: [0.0; BANDS],
            normalize: false,
            level: Level::default(),
            mono: false,
            podcast_speed: 1.0,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Quality {
    #[default]
    Auto,
    Normal,
    VeryHigh,
}

/// Niveau auquel tous les titres sont ramenés, comme dans l'appli Spotify.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Level {
    Loud,
    #[default]
    Normal,
    Quiet,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LibraryView {
    #[default]
    List,
    Compact,
    Grid,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LibrarySort {
    #[default]
    Played,
    Added,
    Name,
    Creator,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Accent {
    #[default]
    Apricot,
    Rose,
    Mint,
    Sky,
    Violet,
    /// Celle de la pochette en cours.
    Cover,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum StartPage {
    #[default]
    Home,
    Library,
    Liked,
}

/// Dossier de la bibliothèque. Il n'existe que dans Unisson : l'API de Spotify ne montre pas les siens.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Folder {
    pub name: String,
    pub items: Vec<String>,
    pub open: bool,
}

pub struct Settings {
    file: PathBuf,
    values: Mutex<Values>,
}

pub fn data_dir() -> anyhow::Result<PathBuf> {
    if let Some(dir) = std::env::var_os("UNISSON_DATA") {
        return Ok(dir.into());
    }
    let from = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
    let base = if cfg!(windows) {
        from("LOCALAPPDATA")
    } else if cfg!(target_os = "macos") {
        from("HOME").map(|home| home.join("Library/Application Support"))
    } else {
        from("XDG_DATA_HOME").or_else(|| from("HOME").map(|home| home.join(".local/share")))
    };
    Ok(base.context("dossier personnel introuvable")?.join("Unisson"))
}

fn built_in(value: Option<&str>) -> Option<String> {
    value.filter(|value| !value.is_empty()).map(str::to_owned)
}

/// L'exécutable apporte tout : il n'y a rien à configurer.
pub fn ready_made() -> bool {
    built_in(BUILT_IN_CLIENT_ID).is_some() && built_in(BUILT_IN_SERVER).is_some()
}

impl Settings {
    pub fn load(dir: &Path) -> Self {
        let file = dir.join(FILE);
        let values: Values = match std::fs::read(&file) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|error| {
                tracing::warn!(%error, "réglages illisibles, valeurs par défaut");
                Values::default()
            }),
            Err(_) => Values::default(),
        };
        Self { file, values: Mutex::new(values) }
    }

    /// Les valeurs en vigueur : ce que l'utilisateur a choisi, sinon ce que l'exécutable apporte.
    /// Celles de l'exécutable ne sont pas enregistrées, pour qu'une mise à jour puisse les changer.
    pub fn get(&self) -> Values {
        let mut values = self.values.lock().unwrap_or_else(PoisonError::into_inner).clone();
        values.client_id = values.client_id.or_else(|| built_in(BUILT_IN_CLIENT_ID));
        values.server = values.server.or_else(|| built_in(BUILT_IN_SERVER)).filter(|_| !values.friends_off);
        values
    }

    pub fn update(&self, change: impl FnOnce(&mut Values)) -> std::io::Result<()> {
        let mut values = self.values.lock().unwrap_or_else(PoisonError::into_inner);
        let mut next = values.clone();
        change(&mut next);
        // Écrit à côté puis renommé : une coupure ne laisse jamais un fichier à moitié écrit.
        let draft = self.file.with_extension("json.new");
        std::fs::write(&draft, serde_json::to_vec_pretty(&next)?)?;
        // Sous Windows, un antivirus tient parfois le fichier un court instant.
        std::fs::rename(&draft, &self.file).or_else(|_| {
            std::thread::sleep(std::time::Duration::from_millis(30));
            std::fs::rename(&draft, &self.file)
        })?;
        *values = next;
        Ok(())
    }
}

pub fn is_client_id(text: &str) -> bool {
    text.len() == CLIENT_ID_CHARS && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// Adresse du serveur social, sans barre finale. Le jeton Spotify y transite :
/// `http` n'est accepté que vers cet ordinateur.
pub fn normalize_server(text: &str) -> Option<String> {
    let text = text.trim();
    let url = Url::parse(text).or_else(|_| Url::parse(&format!("https://{text}"))).ok()?;
    let local = matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"));
    let allowed = url.scheme() == "https" || (url.scheme() == "http" && local);
    (allowed && url.has_host() && url.username().is_empty() && url.password().is_none()).then(|| url.origin().ascii_serialization())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_serveur_doit_etre_chiffre_sauf_en_local() {
        assert_eq!(normalize_server(" https://amis.example.fr/ ").as_deref(), Some("https://amis.example.fr"));
        assert_eq!(normalize_server("amis.example.fr").as_deref(), Some("https://amis.example.fr"));
        assert_eq!(normalize_server("http://127.0.0.1:8975").as_deref(), Some("http://127.0.0.1:8975"));
        for refused in ["http://amis.example.fr", "ftp://a.fr", "https://user:mdp@a.fr", ""] {
            assert_eq!(normalize_server(refused), None, "{refused}");
        }
    }

    #[test]
    fn les_reglages_survivent_au_redemarrage() {
        let dir = std::env::temp_dir().join(format!("unisson-{}", crate::random::secret()));
        std::fs::create_dir_all(&dir).unwrap();
        Settings::load(&dir).update(|values| values.server = Some("https://a.fr".into())).unwrap();
        assert_eq!(Settings::load(&dir).get().server.as_deref(), Some("https://a.fr"));
        Settings::load(&dir).update(|values| values.friends_off = true).unwrap();
        assert_eq!(Settings::load(&dir).get().server, None);
        std::fs::write(dir.join(FILE), "{cassé").unwrap();
        assert_eq!(Settings::load(&dir).get().client_id, BUILT_IN_CLIENT_ID.map(str::to_owned));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
