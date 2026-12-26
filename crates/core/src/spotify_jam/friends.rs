//! L'activité des amis Spotify : les gens suivis qui la partagent depuis leur application.
//!
//! La liste vient de l'ancienne adresse, la seule dont la forme est connue. Spotify en a une
//! plus complète, dont on ne note ici que la forme, pour savoir la lire un jour.

use serde::Deserialize;
use serde_json::Value;

const FEED_DEPTH: usize = 7;
pub const LIST: &str = "/presence-view/v1/buddylist";
pub const FEED: &str = "/listening-activity/v1/feed";

#[derive(Debug, Clone, Default, PartialEq)]
pub enum Friends {
    #[default]
    Loading,
    /// Spotify n'a pas donné la liste.
    Failed,
    /// Le plus récent d'abord.
    Known(Vec<SpotifyFriend>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpotifyFriend {
    pub id: String,
    pub name: String,
    pub image: Option<String>,
    /// Dernière écoute, en millisecondes depuis 1970.
    pub at: u64,
    pub track_uri: String,
    pub track: String,
    pub artist: String,
}

#[derive(Debug, Deserialize)]
pub struct RawList {
    friends: Vec<RawFriend>,
}

#[derive(Debug, Deserialize)]
struct RawFriend {
    timestamp: u64,
    user: Named,
    track: RawTrack,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Named {
    uri: String,
    name: String,
    image_url: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawTrack {
    uri: String,
    name: String,
    artist: Option<Named>,
}

impl RawList {
    pub fn friends(self) -> Friends {
        let mut friends: Vec<SpotifyFriend> = self
            .friends
            .into_iter()
            .filter_map(|friend| {
                Some(SpotifyFriend {
                    id: friend.user.uri.strip_prefix("spotify:user:")?.to_owned(),
                    name: friend.user.name,
                    image: friend.user.image_url.filter(|url| url.starts_with("https://")),
                    at: friend.timestamp,
                    track_uri: friend.track.uri,
                    track: friend.track.name,
                    artist: friend.track.artist.map(|artist| artist.name).unwrap_or_default(),
                })
            })
            .collect();
        friends.sort_by_key(|friend| std::cmp::Reverse(friend.at));
        Friends::Known(friends)
    }
}

/// Les noms des champs d'une réponse, sans aucune valeur : elles parlent de gens.
pub fn shape(value: &Value) -> String {
    fn walk(value: &Value, depth: usize, out: &mut String) {
        match value {
            _ if depth == 0 => out.push('…'),
            Value::Object(fields) => {
                out.push('{');
                for (index, (name, value)) in fields.iter().enumerate() {
                    if index > 0 {
                        out.push(' ');
                    }
                    // Une clé peut elle-même être un identifiant.
                    let known = name.len() <= 40 && name.bytes().all(|byte| byte.is_ascii_alphabetic() || byte == b'_');
                    out.push_str(if known { name } else { "?" });
                    out.push(':');
                    walk(value, depth - 1, out);
                }
                out.push('}');
            }
            Value::Array(items) => {
                out.push('[');
                if let Some(first) = items.first() {
                    walk(first, depth - 1, out);
                }
                out.push(']');
            }
            Value::String(_) => out.push_str("texte"),
            Value::Number(_) => out.push_str("nombre"),
            Value::Bool(_) => out.push_str("booléen"),
            Value::Null => out.push_str("rien"),
        }
    }
    let mut out = String::new();
    walk(value, FEED_DEPTH, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_forme_ne_dit_rien_des_gens() {
        let value = serde_json::json!({ "users": [{ "name": "Tom", "at": 12, "on": true }], "by": { "spotify:user:tom": null } });
        let shape = shape(&value);
        assert!(shape.contains("name:texte") && shape.contains("at:nombre"), "{shape}");
        assert!(!shape.to_lowercase().contains("tom"), "{shape}");
    }
}
