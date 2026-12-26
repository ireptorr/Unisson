//! Lancement d'Unisson à l'ouverture de la session Windows.

use windows_registry::CURRENT_USER;

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const NAME: &str = "Unisson";

/// Faux aussi quand l'entrée désigne une ancienne copie : la recocher la répare.
pub fn enabled() -> bool {
    let Some(command) = command() else { return false };
    CURRENT_USER.open(RUN).and_then(|key| key.get_string(NAME)).is_ok_and(|current| current == command)
}

/// Rend faux si Windows a refusé.
pub fn set(enabled: bool) -> bool {
    let Ok(key) = CURRENT_USER.create(RUN) else { return false };
    if enabled { command().is_some_and(|command| key.set_string(NAME, command).is_ok()) } else { key.remove_value(NAME).is_ok() }
}

/// Entre guillemets : le chemin contient souvent des espaces.
fn command() -> Option<String> {
    std::env::current_exe().ok()?.to_str().map(|path| format!("\"{path}\""))
}
