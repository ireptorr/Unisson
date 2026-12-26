//! L'activité des amis Spotify : les gens suivis qui la partagent depuis leur application.
//!
//! « Activité d'écoute » de l'application officielle vient d'une nouvelle adresse, qui ne donne que des
//! identifiants. Sa forme n'est décrite nulle part : on y cherche ce qu'il faut sans dépendre des noms
//! de champs. L'ancienne adresse, souvent incomplète, sert de secours.

use librespot_core::SpotifyId;
use serde::Deserialize;
use serde_json::Value;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::spotify::model::{Card, Kind};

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

/// Le profil public de quelqu'un, tel que le montre l'application de Spotify.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpotifyProfile {
    pub name: String,
    pub image: Option<String>,
    pub followers: Option<u64>,
    pub following: Option<u64>,
    pub artists: Vec<Card>,
    pub playlists: Vec<Card>,
}

#[derive(Debug, Deserialize)]
pub struct RawProfile {
    name: Option<String>,
    image_url: Option<String>,
    followers_count: Option<u64>,
    following_count: Option<u64>,
    #[serde(default)]
    recently_played_artists: Vec<RawCard>,
    #[serde(default)]
    public_playlists: Vec<RawCard>,
}

#[derive(Debug, Deserialize)]
struct RawCard {
    uri: Option<String>,
    name: Option<String>,
    image_url: Option<String>,
    owner_name: Option<String>,
}

/// Une image s'annonce par son adresse, ou par un identifiant `spotify:image:`.
fn image(text: Option<String>) -> Option<String> {
    let text = text?;
    match text.strip_prefix("spotify:image:") {
        Some(id) => id.bytes().all(|byte| byte.is_ascii_alphanumeric()).then(|| format!("https://i.scdn.co/image/{id}")),
        None => text.starts_with("https://").then_some(text),
    }
}

impl RawProfile {
    pub fn profile(self, id: &str) -> SpotifyProfile {
        let cards = |list: Vec<RawCard>, kind: Kind, prefix: &str| {
            let card = |raw: RawCard| {
                let uri = raw.uri?;
                let id = uri.strip_prefix(prefix)?.to_owned();
                let detail = match raw.owner_name {
                    Some(owner) => format!("Playlist · {owner}"),
                    None => (if kind == Kind::Artist { "Artiste" } else { "Playlist" }).to_owned(),
                };
                Some(Card { kind, id, uri, name: raw.name?, detail, image: image(raw.image_url), date: String::new() })
            };
            list.into_iter().filter_map(card).collect()
        };
        SpotifyProfile {
            name: self.name.unwrap_or_else(|| id.to_owned()),
            image: image(self.image_url),
            followers: self.followers_count,
            following: self.following_count,
            artists: cards(self.recently_played_artists, Kind::Artist, "spotify:artist:"),
            playlists: cards(self.public_playlists, Kind::Playlist, "spotify:playlist:"),
        }
    }
}

/// Une écoute de la nouvelle liste, avant de connaître les noms.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listen {
    pub user: String,
    pub track_uri: String,
    /// 0 quand la réponse n'en dit rien.
    pub at: u64,
}

/// Une valeur de date, en millisecondes : secondes, millisecondes ou texte ISO.
fn date(value: &Value) -> Option<u64> {
    let number = match value {
        Value::Number(number) => number.as_u64()?,
        Value::String(text) => match text.parse() {
            Ok(number) => number,
            Err(_) => u64::try_from(OffsetDateTime::parse(text, &Rfc3339).ok()?.unix_timestamp()).ok()?,
        },
        _ => return None,
    };
    match number {
        // De 2001 à 2286, en secondes puis en millisecondes.
        1_000_000_000..10_000_000_000 => Some(number * 1000),
        1_000_000_000_000..10_000_000_000_000 => Some(number),
        _ => None,
    }
}

/// Parcourt toute la valeur, en disant si l'on est sous un champ de date.
fn visit<'a>(value: &'a Value, dated: bool, see: &mut impl FnMut(&'a Value, bool)) {
    match value {
        Value::Object(fields) => {
            for (name, value) in fields {
                let name_dated = name.to_ascii_lowercase().contains("time") || name.ends_with("At") || name.ends_with("_at");
                visit(value, dated || name_dated, see);
            }
        }
        Value::Array(items) => items.iter().for_each(|item| visit(item, dated, see)),
        leaf => see(leaf, dated),
    }
}

fn listen(item: &Value) -> Option<Listen> {
    let (mut user, mut track, mut at) = (None, None, 0);
    visit(item, false, &mut |leaf, dated| {
        if let Some(text) = leaf.as_str() {
            if let Some(id) = text.strip_prefix("spotify:user:").filter(|id| !id.is_empty() && !id.contains(':')) {
                user.get_or_insert(id);
            } else if text.starts_with("spotify:track:") || text.starts_with("spotify:episode:") {
                track.get_or_insert(text);
            }
        }
        if dated {
            at = at.max(date(leaf).unwrap_or(0));
        }
    });
    Some(Listen { user: user?.to_owned(), track_uri: track?.to_owned(), at })
}

/// Les écoutes de la nouvelle liste, une par personne, la plus récente d'abord.
pub fn listens(feed: &Value) -> Vec<Listen> {
    fn collect(value: &Value, out: &mut Vec<Listen>) {
        match value {
            Value::Array(items) => {
                for item in items {
                    match listen(item) {
                        Some(found) => out.push(found),
                        None => collect(item, out),
                    }
                }
            }
            Value::Object(fields) => fields.values().for_each(|value| collect(value, out)),
            _ => {}
        }
    }
    let mut found = Vec::new();
    collect(feed, &mut found);
    found.sort_by_key(|listen| std::cmp::Reverse(listen.at));
    let mut seen = std::collections::HashSet::new();
    found.retain(|listen| seen.insert(listen.user.clone()));
    found
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Person {
    pub name: Option<String>,
    pub image_url: Option<String>,
}

pub fn person_path(id: &str, playlists: u32, artists: u32) -> String {
    // L'identifiant vient de Spotify, mais reste un texte libre dans une adresse.
    let id: String = url::form_urlencoded::byte_serialize(id.as_bytes()).collect();
    format!("/user-profile-view/v3/profile/{id}?playlist_limit={playlists}&artist_limit={artists}")
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Song {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub artist: Vec<SongArtist>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SongArtist {
    pub name: String,
}

impl Song {
    pub fn artists(&self) -> String {
        self.artist.iter().map(|artist| artist.name.as_str()).collect::<Vec<_>>().join(", ")
    }
}

/// Où lire le nom d'un titre ou d'un épisode, d'après son adresse `spotify:`.
pub fn song_path(uri: &str) -> Option<String> {
    let (kind, id) = uri.strip_prefix("spotify:")?.split_once(':')?;
    let id = SpotifyId::from_base62(id).ok()?.to_base16().ok()?;
    matches!(kind, "track" | "episode").then(|| format!("/metadata/4/{kind}/{id}"))
}

impl RawList {
    pub fn friends(self) -> Vec<SpotifyFriend> {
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
        friends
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
    fn lit_l_ancienne_liste() {
        let list: RawList = serde_json::from_value(serde_json::json!({ "friends": [{
            "timestamp": 1_798_292_000_000_u64,
            "user": { "uri": "spotify:user:zoe", "name": "Zoé" },
            "track": { "uri": "spotify:track:x", "name": "Pluie", "artist": { "uri": "spotify:artist:y", "name": "Oda" } },
        }] }))
        .unwrap();
        let [friend] = &list.friends()[..] else { panic!() };
        assert_eq!((friend.id.as_str(), friend.track.as_str(), friend.artist.as_str()), ("zoe", "Pluie", "Oda"));
    }

    #[test]
    fn lit_la_nouvelle_liste_sans_connaitre_ses_champs() {
        let (track, other) = ("spotify:track:4uLU6hMCjMI75M1A2tKUQC", "spotify:track:1301WleyT98MSxVHPZCA6M");
        let feed = serde_json::json!({
            "items": [
                { "userEntity": { "uri": "spotify:user:tom" }, "followEntity": { "following": true },
                  "listen": { "uri": track, "context": "spotify:playlist:37i9dQ", "timestamp": "1798292000" } },
                { "user": "spotify:user:zoe", "content": [{ "uri": other }], "playedAt": "2026-12-26T14:00:00Z", "durationMs": 1_798_293_999_000_u64 },
                { "user": "spotify:user:tom", "track": other, "time": { "seconds": 1_798_000_000 } },
                { "user": "spotify:user:sans-titre" },
            ],
        });
        let found = listens(&feed);
        assert_eq!(
            found.iter().map(|listen| (listen.user.as_str(), listen.track_uri.as_str(), listen.at)).collect::<Vec<_>>(),
            [("zoe", other, 1_798_293_600_000), ("tom", track, 1_798_292_000_000),]
        );
        assert!(listens(&serde_json::json!({ "items": [] })).is_empty());
        assert!(song_path(track).is_some_and(|path| path.starts_with("/metadata/4/track/") && path.len() == 50));
        assert_eq!(song_path("spotify:track:trop-court"), None);
    }

    #[test]
    fn lit_un_profil_meme_incomplet() {
        let raw: RawProfile = serde_json::from_value(serde_json::json!({
            "name": "Lucas", "followers_count": 3,
            "public_playlists": [
                { "uri": "spotify:playlist:abc", "name": "Route", "image_url": "spotify:image:ab12", "owner_name": "Lucas" },
                { "uri": "spotify:playlist:def" },
            ],
        }))
        .unwrap();
        let profile = raw.profile("lucas");
        assert_eq!((profile.name.as_str(), profile.followers, profile.following), ("Lucas", Some(3), None));
        let [card] = &profile.playlists[..] else { panic!("{:?}", profile.playlists) };
        assert_eq!((card.id.as_str(), card.image.as_deref()), ("abc", Some("https://i.scdn.co/image/ab12")));
    }

    #[test]
    fn la_forme_ne_dit_rien_des_gens() {
        let value = serde_json::json!({ "users": [{ "name": "Tom", "at": 12, "on": true }], "by": { "spotify:user:tom": null } });
        let shape = shape(&value);
        assert!(shape.contains("name:texte") && shape.contains("at:nombre"), "{shape}");
        assert!(!shape.to_lowercase().contains("tom"), "{shape}");
    }
}
