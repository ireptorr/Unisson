//! Les Blends : une playlist que Spotify compose avec les goûts de plusieurs personnes.
//!
//! L'API officielle n'en dit rien. Tout passe par la connexion des Jams, et rien n'est créé,
//! rejoint, renommé ni quitté sans un clic de l'utilisateur. Le fonctionnement du service est décrit par la
//! documentation de Melzo ; aucun code n'en vient.

use serde_json::{Value, json};

use crate::discover::{Discover, list};
use crate::spotify::model::{Card, Kind, Track};
use crate::spotify::{Error, Result, plain};
use crate::spotify_jam::invitation_code;

const SERVICE: &str = "/blend-invitation";
const MARKS: [&str; 4] = ["blend/taste-match/", "blend/invitation/", "blend:taste-match:", "blend:invitation:"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlendPerson {
    pub name: String,
    pub image: Option<String>,
}

/// Une phrase de Spotify sur les goûts du groupe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlendStory {
    pub title: String,
    pub text: String,
    pub image: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Blend {
    pub title: String,
    pub people: Vec<BlendPerson>,
    /// Lien pour inviter quelqu'un de plus.
    pub link: Option<String>,
    pub stories: Vec<BlendStory>,
    pub tracks: Vec<Track>,
    pub rights: BlendRights,
}

/// Ce que Spotify laisse faire à ce compte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlendRights {
    pub rename: bool,
    pub leave: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlendStep {
    /// On peut la rejoindre.
    Open,
    /// La sienne : quelqu'un d'autre doit l'ouvrir.
    Mine,
    Joined,
    Full,
    Gone,
}

/// Une invitation, avant de la rejoindre.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlendInvite {
    pub id: String,
    pub step: BlendStep,
    pub title: String,
    pub text: String,
    pub people: Vec<BlendPerson>,
    /// La playlist, si elle existe déjà pour ce compte.
    pub playlist: Option<String>,
}

fn words(value: &Value, name: &str) -> String {
    value.get(name).and_then(Value::as_str).map(plain).unwrap_or_default().trim().to_owned()
}

fn picture(value: &Value, name: &str) -> Option<String> {
    let url = value.get(name)?.as_str()?;
    (url.starts_with("https://") || url.starts_with("http://127.0.0.1:")).then(|| url.to_owned())
}

fn person(value: &Value) -> Option<BlendPerson> {
    let name = Some(words(value, "name")).filter(|name| !name.is_empty()).or_else(|| Some(words(value, "username")))?;
    (!name.is_empty()).then(|| BlendPerson { name, image: picture(value, "image_url") })
}

fn playlist_id(value: &Value) -> Option<String> {
    let id = value.get("playlist_uri")?.as_str()?.strip_prefix("spotify:playlist:")?;
    is_id(id).then(|| id.to_owned())
}

fn is_id(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

/// Les Blends parmi toutes les playlists du compte.
fn blends(root: &Value) -> Vec<Card> {
    let items = list(root.pointer("/contents/items"));
    let about = list(root.pointer("/contents/metaItems"));
    items
        .zip(about)
        .filter_map(|(item, about)| {
            let uri = item.get("uri")?.as_str()?;
            let id = uri.strip_prefix("spotify:playlist:").filter(|id| is_id(id))?;
            let attributes = about.get("attributes")?;
            if !words(attributes, "format").to_lowercase().contains("blend") {
                return None;
            }
            let sizes = || list(attributes.get("pictureSize"));
            let image = sizes().find(|size| words(size, "targetName") == "large").or_else(|| sizes().next());
            Some(Card {
                kind: Kind::Playlist,
                id: id.to_owned(),
                uri: uri.to_owned(),
                name: words(attributes, "name"),
                detail: Some(words(attributes, "description")).filter(|text| !text.is_empty()).unwrap_or_else(|| "Blend".to_owned()),
                image: image.and_then(|size| picture(size, "url")),
                date: String::new(),
            })
        })
        .collect()
}

/// Le nom de cette playlist et les droits du compte. Sans indication, seul un essai le dira.
fn standing(root: &Value, id: &str) -> (String, BlendRights) {
    let uri = format!("spotify:playlist:{id}");
    let about = list(root.pointer("/contents/items"))
        .zip(list(root.pointer("/contents/metaItems")))
        .find_map(|(item, about)| (item.get("uri")?.as_str()? == uri).then_some(about));
    let name = about.and_then(|about| about.get("attributes")).map(|attributes| words(attributes, "name")).unwrap_or_default();
    let known = about.and_then(|about| about.get("capabilities"));
    let may = |right: &str| known.is_none_or(|known| known.get(right).and_then(Value::as_bool).unwrap_or(false));
    (name, BlendRights { rename: may("canEditMetadata"), leave: may("canCancelMembership") })
}

fn invite(id: &str, page: &Value) -> BlendInvite {
    let step = match page.get("page_type").and_then(Value::as_str).unwrap_or_default() {
        "PENDING_INVITATION" => BlendStep::Mine,
        "ALREADY_JOINED" => BlendStep::Joined,
        "MAX_MEMBERS" => BlendStep::Full,
        kind if kind.starts_with("READY_TO_JOIN") => BlendStep::Open,
        _ => BlendStep::Gone,
    };
    let mut people: Vec<BlendPerson> = list(page.get("members")).filter_map(person).collect();
    if people.is_empty() {
        people.extend(page.get("recipient").and_then(person));
    }
    BlendInvite { id: id.to_owned(), step, title: words(page, "title"), text: words(page, "subtitle"), people, playlist: playlist_id(page) }
}

fn stories(page: &Value) -> Vec<BlendStory> {
    list(page.get("stories"))
        .map(|story| {
            let parts = [words(story, "subtitle"), words(story, "body")];
            let text = parts.into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" ");
            BlendStory { title: words(story, "title"), text, image: picture(story, "image") }
        })
        .filter(|story| !story.title.is_empty() || !story.text.is_empty())
        .collect()
}

/// Un lien d'invitation, seulement s'il mène chez Spotify : il part chez des amis.
fn link(page: &Value, name: &str) -> Option<String> {
    let link = page.get(name)?.as_str()?;
    ["https://open.spotify.com/", "https://spotify.link/"].iter().any(|host| link.starts_with(host)).then(|| link.to_owned())
}

/// Dossier de playlists rangé dans l'appli Spotify. Unisson le montre sans y toucher.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpotifyFolder {
    pub id: String,
    /// « Parent / Enfant » pour un dossier dans un dossier.
    pub name: String,
    pub items: Vec<String>,
}

/// La liste des playlists est à plat : un dossier y a un début et une fin.
fn folders(root: &Value) -> Vec<SpotifyFolder> {
    let mut found: Vec<SpotifyFolder> = Vec::new();
    let mut open: Vec<usize> = Vec::new();
    for uri in list(root.pointer("/contents/items")).filter_map(|item| item.get("uri")?.as_str()) {
        if let Some(group) = uri.strip_prefix("spotify:start-group:") {
            let (id, name) = group.split_once(':').unwrap_or((group, ""));
            let name = url::form_urlencoded::parse(format!("a={name}").as_bytes()).next().map(|(_, name)| name.into_owned());
            let name = name.filter(|name| !name.trim().is_empty()).unwrap_or_else(|| "Sans nom".to_owned());
            let name = open.last().map_or_else(|| name.clone(), |parent| format!("{} / {name}", found[*parent].name));
            open.push(found.len());
            found.push(SpotifyFolder { id: id.to_owned(), name, items: Vec::new() });
        } else if uri.starts_with("spotify:end-group:") {
            open.pop();
        } else if let Some(folder) = open.last() {
            found[*folder].items.push(uri.to_owned());
        }
    }
    found
}

impl Discover {
    /// Les dossiers de playlists de ce compte.
    pub async fn folders(&self) -> Result<Vec<SpotifyFolder>> {
        Ok(folders(&self.rootlist().await?))
    }

    /// Les Blends auxquels ce compte participe.
    pub async fn blends(&self) -> Result<Vec<Card>> {
        let found = blends(&self.rootlist().await?);
        tracing::info!(count = found.len(), "Blends lus");
        Ok(found)
    }

    /// Toutes les playlists du compte, dans l'ordre de l'appli Spotify.
    async fn rootlist(&self) -> Result<Value> {
        let mut door = self.door()?;
        let me = door.me().await?;
        let mut path = url::Url::parse("https://a/playlist/v2/user").map_err(|_| Error::NotFound)?;
        path.path_segments_mut().map_err(|()| Error::NotFound)?.extend([me.as_str(), "rootlist"]);
        let path = format!("{}?decorate=revision,length,attributes,timestamp,owner,capabilities", path.path());
        door.get_common(&path).await
    }

    pub async fn blend(&self, id: &str) -> Result<Blend> {
        if !is_id(id) {
            return Err(Error::NotFound);
        }
        let mut door = self.door()?;
        let page = door.get_common(&format!("{SERVICE}/v3/get-invitation/{id}")).await?;
        // Sans les phrases, la page reste utile.
        let stories = door.get_common(&format!("{SERVICE}/v3/data-stories/{id}")).await.map(|page| stories(&page)).unwrap_or_default();
        let (name, rights) = standing(&self.rootlist().await.unwrap_or_default(), id);
        Ok(Blend {
            title: Some(name).filter(|name| !name.is_empty()).unwrap_or_else(|| words(&page, "title")),
            people: list(page.get("members")).filter_map(person).collect(),
            link: link(&page, "invitation_link"),
            stories,
            tracks: self.contents(&format!("spotify:playlist:{id}")).await?,
            rights,
        })
    }

    pub async fn rename_blend(&self, id: &str, name: &str) -> Result<()> {
        let name = name.trim();
        if !is_id(id) || name.is_empty() {
            return Err(Error::NotFound);
        }
        let change = json!({ "deltas": [{
            "ops": [{ "kind": "UPDATE_LIST_ATTRIBUTES", "updateListAttributes": { "newAttributes": { "values": { "name": name } } } }],
            "info": { "source": { "client": "WEBPLAYER" } },
        }] });
        self.door()?.post_common(&format!("/playlist/v2/playlist/{id}/changes"), &change).await.map(drop)
    }

    /// Quitte ce Blend. À deux, il disparaît pour l'autre aussi.
    pub async fn leave_blend(&self, id: &str) -> Result<()> {
        if !is_id(id) {
            return Err(Error::NotFound);
        }
        let mut door = self.door()?;
        let me = door.me().await?;
        let mut path = url::Url::parse("https://a/playlist-permission/v1/playlist").map_err(|_| Error::NotFound)?;
        path.path_segments_mut().map_err(|()| Error::NotFound)?.extend([id, "permission", "member", "user", me.as_str()]);
        door.delete_common(path.path()).await
    }

    /// Crée une invitation et rend son lien. La playlist naît quand quelqu'un l'ouvre.
    pub async fn create_blend(&self) -> Result<String> {
        let page = self.door()?.post_empty(&format!("{SERVICE}/v1/generate")).await?;
        link(&page, "invite").ok_or(Error::Unexpected(200))
    }

    /// L'invitation que désigne ce texte. Ne rejoint rien.
    pub async fn blend_invite(&self, text: &str) -> Result<BlendInvite> {
        let id = invitation_code(self.http(), text, &MARKS).await?.ok_or(Error::NotFound)?;
        let page = self.door()?.get_common(&format!("{SERVICE}/v3/view-invitation/{id}")).await?;
        Ok(invite(&id, &page))
    }

    /// Rejoint un Blend et rend l'identifiant de sa playlist.
    pub async fn join_blend(&self, id: &str) -> Result<String> {
        if !is_id(id) {
            return Err(Error::NotFound);
        }
        let page = self.door()?.put_common(&format!("{SERVICE}/v2/join/{id}")).await?;
        playlist_id(&page).ok_or(Error::Unexpected(200))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ne_promet_que_ce_que_spotify_permet() {
        let root = json!({ "contents": {
            "items": [{ "uri": "spotify:playlist:a" }, { "uri": "spotify:playlist:b" }],
            "metaItems": [
                { "attributes": { "name": "Léa + Tom" }, "capabilities": { "canView": true, "canCancelMembership": true } },
                { "attributes": { "name": "Oda" } },
            ],
        } });
        assert_eq!(standing(&root, "a"), ("Léa + Tom".to_owned(), BlendRights { rename: false, leave: true }));
        assert_eq!(standing(&root, "b").1, BlendRights { rename: true, leave: true });
        assert_eq!(standing(&root, "c"), (String::new(), BlendRights { rename: true, leave: true }));
    }

    #[test]
    fn lit_les_dossiers_de_l_appli_spotify() {
        let root = json!({ "contents": { "items": [
            { "uri": "spotify:playlist:a" }, { "uri": "spotify:start-group:1:Soir%C3%A9es+calmes" }, { "uri": "spotify:playlist:b" },
            { "uri": "spotify:start-group:2:Hiver" }, { "uri": "spotify:playlist:c" }, { "uri": "spotify:end-group:2" },
            { "uri": "spotify:playlist:d" }, { "uri": "spotify:end-group:1" }, { "uri": "spotify:playlist:e" },
        ] } });
        let found = folders(&root);
        let names: Vec<_> = found.iter().map(|folder| (folder.name.as_str(), folder.items.len())).collect();
        assert_eq!(names, [("Soirées calmes", 2), ("Soirées calmes / Hiver", 1)]);
        assert_eq!(found[0].items, ["spotify:playlist:b", "spotify:playlist:d"]);
    }

    #[test]
    fn ne_propose_de_rejoindre_que_l_invitation_d_un_autre() {
        let step = |kind: &str| invite("abc", &json!({ "page_type": kind, "recipient": { "name": "Tom", "image_url": "" } })).step;
        assert_eq!(step("READY_TO_JOIN_EMPTY_BLEND"), BlendStep::Open);
        assert_eq!(step("PENDING_INVITATION"), BlendStep::Mine);
        assert_eq!(step("DELETED"), BlendStep::Gone);
        assert_eq!(step("QUELQUE_CHOSE_DE_NEUF"), BlendStep::Gone);
        assert_eq!(playlist_id(&json!({ "playlist_uri": "spotify:playlist:../me" })), None);
        assert_eq!(link(&json!({ "invite": "https://exemple.fr/blend" }), "invite"), None);
    }
}
