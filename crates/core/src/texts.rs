//! Les erreurs, dites à l'utilisateur.

use unisson_protocol::ErrorCode;

use crate::spotify::Error;

/// Une phrase prête à afficher.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure(String);

impl Failure {
    pub fn new(text: impl Into<String>) -> Self {
        Self(text.into())
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        tracing::debug!(%error, "appel à Spotify en échec");
        Self::new(match error {
            Error::LoggedOut => "Ta session Spotify a expiré. Reconnecte-toi dans les réglages.",
            Error::RateLimited(seconds) => return Self(format!("Spotify demande une pause à Unisson. Réessaie dans {}.", wait(seconds))),
            Error::Forbidden => "Spotify refuse cette action. Il faut un compte Premium, déclaré dans ton application Spotify.",
            Error::Refused => "Spotify ne laisse pas Unisson lire cette page pour le moment. Ton compte n'y est pour rien.",
            Error::NotFound => "Spotify ne trouve pas cet élément.",
            Error::Network(_) => "Connexion impossible. Vérifie ton accès à Internet.",
            Error::Unexpected(_) => "Spotify a répondu une erreur. Réessaie dans un instant.",
        })
    }
}

/// Une attente à lire d'un coup d'œil : « 40 s », « 12 min », « 22 h 39 ».
fn wait(seconds: u64) -> String {
    let minutes = seconds.div_ceil(60);
    match (minutes / 60, minutes % 60) {
        _ if seconds < 60 => format!("{seconds} s"),
        (0, minutes) => format!("{minutes} min"),
        (hours, 0) => format!("{hours} h"),
        (hours, minutes) => format!("{hours} h {minutes:02}"),
    }
}

pub const OFFLINE: &str = "Tu es hors ligne côté amis. Réessaie une fois la connexion revenue.";
pub const HOST_ONLY: &str = "Seul l'hôte peut faire ça dans ce jam.";

pub fn social(code: ErrorCode) -> &'static str {
    match code {
        ErrorCode::Invalid => "Le serveur n'a pas compris cette demande.",
        ErrorCode::TooFast => "Doucement, trop de demandes à la fois.",
        ErrorCode::Unauthorized => "Le serveur ne reconnaît plus ta session.",
        ErrorCode::OutdatedClient => "Cette version d'Unisson est trop ancienne pour ce serveur.",
        ErrorCode::SpotifyUnreachable => "Le serveur n'arrive pas à joindre Spotify.",
        ErrorCode::UnknownCode => "Aucun résultat pour ce code.",
        ErrorCode::OwnCode => "C'est ton propre code.",
        ErrorCode::AlreadyFriends => "Vous êtes déjà amis.",
        ErrorCode::NotFriends => "Vous n'êtes plus amis.",
        ErrorCode::TooManyFriends => "La liste d'amis est pleine.",
        ErrorCode::NotInJam => "Tu n'es plus dans un jam.",
        ErrorCode::JamFull => "Ce jam est complet.",
        ErrorCode::QueueFull => "La file du jam est pleine.",
        ErrorCode::HostOnly => HOST_ONLY,
        ErrorCode::Internal => "Le serveur a eu un problème. Réessaie dans un instant.",
    }
}

/// Le texte sans majuscules ni accents, pour chercher et trier : « reglages » trouve « Réglages ».
pub fn plain(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    for letter in text.chars().flat_map(char::to_lowercase) {
        plain.push_str(match letter {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => "a",
            'ç' => "c",
            'è' | 'é' | 'ê' | 'ë' => "e",
            'ì' | 'í' | 'î' | 'ï' => "i",
            'ñ' => "n",
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' => "o",
            'ù' | 'ú' | 'û' | 'ü' => "u",
            'ý' | 'ÿ' => "y",
            'œ' => "oe",
            'æ' => "ae",
            '’' => "'",
            other => {
                plain.push(other);
                continue;
            }
        });
    }
    plain
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dit_une_attente_lisible() {
        for (seconds, text) in [(40, "40 s"), (60, "1 min"), (61, "2 min"), (3600, "1 h"), (81_488, "22 h 39")] {
            assert_eq!(wait(seconds), text);
        }
    }
}
