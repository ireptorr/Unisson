use serde::{Deserialize, Serialize};

use crate::limits;

const TEXT_CHARS: usize = 300;
const URL_CHARS: usize = 500;
const SPOTIFY_ID_CHARS: usize = 22;
const DURATION_MS: std::ops::RangeInclusive<u64> = 1_000..=24 * 60 * 60 * 1_000;

/// Le strict nécessaire pour afficher et lancer un titre.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Track {
    pub uri: String,
    pub name: String,
    pub artists: String,
    pub image: Option<String>,
    pub duration_ms: u64,
}

impl Track {
    /// Un titre vient d'un autre client : rien n'est affiché ni lancé sans ce contrôle.
    pub fn is_valid(&self) -> bool {
        let id_ok = self
            .uri
            .strip_prefix("spotify:track:")
            .is_some_and(|id| id.len() == SPOTIFY_ID_CHARS && id.bytes().all(|b| b.is_ascii_alphanumeric()));
        id_ok
            && !self.name.is_empty()
            && self.name.chars().count() <= TEXT_CHARS
            && self.artists.chars().count() <= TEXT_CHARS
            && self.image.as_deref().is_none_or(is_https_url)
            && DURATION_MS.contains(&self.duration_ms)
    }
}

pub(crate) fn is_https_url(url: &str) -> bool {
    url.starts_with("https://")
        && url.len() <= URL_CHARS
        && !url.contains(|c: char| c.is_whitespace() || c.is_control() || matches!(c, '"' | '\'' | '<' | '>' | '\\'))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub image: Option<String>,
}

impl Profile {
    /// Nettoie ce que Spotify renvoie avant de le montrer aux amis.
    pub fn sanitized(mut self) -> Self {
        self.name = self.name.chars().filter(|c| !c.is_control()).take(60).collect::<String>().trim().to_owned();
        if self.name.is_empty() {
            self.name = "Sans nom".to_owned();
        }
        self.image = self.image.filter(|url| is_https_url(url));
        self
    }
}

/// Ce qu'un ami écoute, ou la dernière chose qu'il a écoutée.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Activity {
    pub track: Track,
    pub playing: bool,
    /// Dernier changement, en millisecondes depuis 1970, à l'heure du serveur.
    pub at: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Friend {
    #[serde(flatten)]
    pub profile: Profile,
    pub online: bool,
    pub in_jam: bool,
    /// Absent si l'ami ne partage pas son écoute.
    pub activity: Option<Activity>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MessageBody {
    Text { text: String },
    Track { track: Track },
    JamInvite { code: String },
}

impl MessageBody {
    pub fn is_valid(&self) -> bool {
        match self {
            Self::Text { text } => !text.trim().is_empty() && text.chars().count() <= limits::MESSAGE_CHARS,
            Self::Track { track } => track.is_valid(),
            Self::JamInvite { code } => is_code(code),
        }
    }
}

pub(crate) fn is_code(code: &str) -> bool {
    code.len() == limits::CODE_CHARS && code.bytes().all(|b| limits::CODE_ALPHABET.contains(&b))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    pub id: i64,
    pub from: String,
    pub to: String,
    pub body: MessageBody,
    pub at: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Conversation {
    pub friend: String,
    pub last: Message,
    pub unread: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track() -> Track {
        Track {
            uri: "spotify:track:4uLU6hMCjMI75M1A2tKUQC".into(),
            name: "Titre".into(),
            artists: "Artiste".into(),
            image: Some("https://i.scdn.co/image/a".into()),
            duration_ms: 200_000,
        }
    }

    #[test]
    fn refuse_les_titres_forges() {
        assert!(track().is_valid());
        for uri in ["spotify:album:4uLU6hMCjMI75M1A2tKUQC", "spotify:track:court", "javascript:alert(1)"] {
            assert!(!Track { uri: uri.into(), ..track() }.is_valid(), "{uri}");
        }
        for image in ["http://a/b", "https://a/\"onerror=", "data:image/png;base64,"] {
            assert!(!Track { image: Some(image.into()), ..track() }.is_valid(), "{image}");
        }
        assert!(!Track { duration_ms: 0, ..track() }.is_valid());
    }

    #[test]
    fn refuse_les_messages_vides_ou_trop_longs() {
        let text = |text: String| MessageBody::Text { text }.is_valid();
        assert!(text("salut".into()));
        assert!(!text("  \n".into()));
        assert!(text("é".repeat(limits::MESSAGE_CHARS)));
        assert!(!text("é".repeat(limits::MESSAGE_CHARS + 1)));
    }
}
