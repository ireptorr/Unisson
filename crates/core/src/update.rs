//! Mises à jour de l'application, indépendantes du serveur d'amis.
//!
//! Une nouvelle version se télécharge en arrière-plan, prouve son origine ([`unisson_release`])
//! et prend la place de l'ancienne sans rien interrompre : Windows laisse renommer un programme
//! en marche. Elle sert dès le lancement suivant.

use std::io::{Cursor, Read as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context as _, bail, ensure};
use tokio::sync::{Notify, watch};
use tokio::time::{sleep, timeout};
use unisson_release::{KEYS_URL, Keys, PACKAGE_BYTES, PACKAGE_PATH, RELEASE_PATH, Release, Version};

use crate::Wake;
use crate::settings::built_in_server;

const FIRST_LOOK: Duration = Duration::from_secs(6);
const NEXT_LOOK: Duration = Duration::from_secs(3 * 60 * 60);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(15 * 60);
/// Argument de la version relancée : l'ancienne tient encore le port local un instant.
pub const AFTER_UPDATE: &str = "--apres-mise-a-jour";
/// Nom du programme dans le fichier publié. Celui d'ici a pu être renommé.
const PROGRAM: &str = "unisson.exe";
const NEW: &str = "nouveau";
const OLD: &str = "ancien";

#[derive(Debug, Clone)]
pub struct Updates {
    pub server: String,
    /// Clés publiques de GitHub.
    pub keys: String,
    /// Programme à remplacer, les autres fichiers sont à côté.
    pub program: PathBuf,
    pub installed: String,
    pub first_look: Duration,
}

impl Updates {
    /// Seulement pour la version Windows distribuée, qui connaît son serveur.
    pub fn from_build() -> Option<Self> {
        if !cfg!(all(windows, not(debug_assertions))) {
            return None;
        }
        Some(Self {
            server: std::env::var("UNISSON_UPDATES").ok().or_else(built_in_server)?,
            keys: std::env::var("UNISSON_UPDATE_KEYS").unwrap_or_else(|_| KEYS_URL.to_owned()),
            program: std::env::current_exe().ok()?,
            installed: env!("CARGO_PKG_VERSION").to_owned(),
            first_look: FIRST_LOOK,
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Update {
    /// Version qui ne se met pas à jour seule.
    #[default]
    Off,
    Looking,
    Latest,
    Downloading(String),
    /// Installée : elle sert dès le prochain lancement.
    Ready(String),
    Failed,
}

pub struct Updater {
    step: watch::Receiver<Update>,
    look: Arc<Notify>,
    program: Option<PathBuf>,
}

impl Updater {
    pub fn step(&self) -> Update {
        self.step.borrow().clone()
    }

    pub fn relaunch(&self) -> bool {
        let Some(program) = &self.program else { return false };
        let started = std::process::Command::new(program).arg(AFTER_UPDATE).spawn();
        started.inspect_err(|error| tracing::error!(%error, "la nouvelle version ne démarre pas")).is_ok()
    }

    pub fn look(&self) {
        self.look.notify_one();
    }

    /// À appeler dans le moteur d'exécution du cœur.
    pub fn start(updates: Option<Updates>, http: reqwest::Client, wake: Wake) -> Self {
        let (steps, step) = watch::channel(if updates.is_some() { Update::Looking } else { Update::Off });
        let look = Arc::new(Notify::new());
        let program = updates.as_ref().map(|updates| updates.program.clone());
        if let Some(updates) = updates {
            let show = move |step: Update| {
                steps.send_replace(step);
                wake();
            };
            tokio::spawn(run(updates, http, show, Arc::clone(&look)));
        }
        Self { step, look, program }
    }
}

async fn run(updates: Updates, http: reqwest::Client, show: impl Fn(Update), look: Arc<Notify>) {
    let program = updates.program.clone();
    let _ = tokio::task::spawn_blocking(move || clean(&program)).await;
    let mut installed = updates.installed.clone();
    sleep(updates.first_look).await;
    loop {
        let before = if installed == updates.installed { Update::Latest } else { Update::Ready(installed.clone()) };
        if before == Update::Latest {
            show(Update::Looking);
        }
        match renew(&updates, &http, &installed, &show).await {
            Ok(Some(version)) => {
                tracing::info!(version, "mise à jour installée");
                show(Update::Ready(version.clone()));
                installed = version;
            }
            Ok(None) => show(before),
            Err(error) => {
                tracing::warn!("mise à jour manquée : {error:#}");
                show(if before == Update::Latest { Update::Failed } else { before });
            }
        }
        let _ = timeout(NEXT_LOOK, look.notified()).await;
    }
}

/// Installe la version publiée si elle est plus récente, et rend son numéro.
async fn renew(updates: &Updates, http: &reqwest::Client, installed: &str, show: &impl Fn(Update)) -> anyhow::Result<Option<String>> {
    let get = |url: String| http.get(url).send();
    let response = get(format!("{}{RELEASE_PATH}", updates.server)).await?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        // Rien n'a encore été publié.
        return Ok(None);
    }
    let release: Release = response.error_for_status()?.json().await?;
    if release.version.parse::<Version>()? <= installed.parse()? {
        return Ok(None);
    }
    ensure!(release.size <= PACKAGE_BYTES, "fichier annoncé trop gros");
    let keys: Keys = get(updates.keys.clone()).await?.error_for_status()?.json().await?;
    release.verify(&keys)?;

    show(Update::Downloading(release.version.clone()));
    let mut response = http.get(format!("{}{PACKAGE_PATH}", updates.server)).timeout(DOWNLOAD_TIMEOUT).send().await?.error_for_status()?;
    let mut package = Vec::with_capacity(release.size);
    while let Some(chunk) = response.chunk().await? {
        ensure!(package.len() + chunk.len() <= release.size, "fichier plus gros qu'annoncé");
        package.extend_from_slice(&chunk);
    }
    release.matches(&package)?;
    let program = updates.program.clone();
    tokio::task::spawn_blocking(move || install(&package, &program)).await??;
    Ok(Some(release.version))
}

fn beside(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(".");
    name.push(suffix);
    path.with_file_name(name)
}

/// Chaque fichier publié, avec sa place ici.
fn unpack(package: &[u8], program: &Path) -> anyhow::Result<Vec<(PathBuf, Vec<u8>)>> {
    let mut archive = zip::ZipArchive::new(Cursor::new(package))?;
    let mut files = Vec::new();
    for index in 0..archive.len() {
        let file = archive.by_index(index)?;
        if file.is_dir() {
            continue;
        }
        let name = file.enclosed_name().and_then(|path| path.file_name().map(ToOwned::to_owned)).context("nom de fichier refusé")?;
        let place = if name == PROGRAM { program.to_owned() } else { program.with_file_name(name) };
        let mut content = Vec::new();
        file.take(4 * PACKAGE_BYTES as u64).read_to_end(&mut content)?;
        files.push((place, content));
    }
    ensure!(files.iter().any(|(place, _)| place == program), "le programme manque dans le fichier publié");
    Ok(files)
}

/// Écrit tout à côté, puis échange les noms. En cas d'échec, l'ancienne version reste entière.
fn install(package: &[u8], program: &Path) -> anyhow::Result<()> {
    let mut files = unpack(package, program)?;
    files.retain(|(place, content)| std::fs::read(place).ok().as_ref() != Some(content));
    for (place, content) in &files {
        std::fs::write(beside(place, NEW), content).with_context(|| format!("impossible d'écrire {}", place.display()))?;
    }
    let mut moved: Vec<(&Path, Option<PathBuf>)> = Vec::new();
    for (place, _) in &files {
        if let Err(error) = swap(place, &mut moved) {
            for (place, old) in moved.into_iter().rev() {
                let _ = match old {
                    Some(old) => std::fs::rename(old, place),
                    None => std::fs::remove_file(place),
                };
            }
            clean(program);
            bail!("{} ne se remplace pas : {error}", place.display());
        }
    }
    Ok(())
}

fn swap<'a>(place: &'a Path, moved: &mut Vec<(&'a Path, Option<PathBuf>)>) -> std::io::Result<()> {
    let old = if place.exists() {
        // Un ancien fichier encore en marche ne s'efface pas : le suivant prend un autre nom.
        let free = (1..).map(|number| beside(place, &format!("{number}.{OLD}"))).find(|path| !path.exists());
        let old = free.unwrap_or_else(|| beside(place, OLD));
        std::fs::rename(place, &old)?;
        Some(old)
    } else {
        None
    };
    moved.push((place, old));
    std::fs::rename(beside(place, NEW), place)
}

/// Retire ce qu'une mise à jour a laissé. Ce qui sert encore partira la prochaine fois.
fn clean(program: &Path) {
    let Some(files) = program.parent().and_then(|folder| std::fs::read_dir(folder).ok()) else { return };
    for file in files.flatten() {
        let name = file.file_name();
        let Some(name) = name.to_str() else { continue };
        let ours = [NEW, OLD].iter().any(|suffix| name.ends_with(&format!(".{suffix}")));
        if ours && file.file_type().is_ok_and(|kind| kind.is_file()) {
            let _ = std::fs::remove_file(file.path());
        }
    }
}
