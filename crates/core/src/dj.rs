//! Le DJ de Spotify : cinq titres sur un thème, une voix qui les présente, puis un autre thème.
//!
//! Spotify compose la suite et écrit le texte ; il le fait aussi dire, et rend l'adresse du son. Le
//! déroulement vient de l'étude de WaveeMusic (MIT, Christos Karapasias).

use prost::Message;
use serde_json::Value;

use crate::discover::{Discover, TALKING_DJ, list};
use crate::spotify::model::Track;
use crate::spotify::{Error, Result};

const SESSION: &str = "/lexicon-session-provider/context-resolve/v2/session";

/// Ce que l'interface montre du DJ.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Dj {
    /// Thème des titres en cours, « Tes découvertes de l'été ».
    pub theme: String,
    /// Ce qu'il en dit.
    pub words: String,
    /// Il choisit autre chose.
    pub looking: bool,
}

/// Cinq titres et leur présentation.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Set {
    pub theme: String,
    pub tracks: Vec<Track>,
    /// Textes à dire quand la musique y arrive d'elle-même.
    pub intro: Vec<String>,
    /// Textes à dire quand l'utilisateur vient de demander autre chose.
    pub jump: Vec<String>,
    /// Où demander la suite.
    pub next: Option<String>,
}

/// Une phrase à faire dire. Spotify ne publie pas cette description : les valeurs sont celles de son application.
#[derive(Clone, PartialEq, Message)]
struct Speech {
    #[prost(string, tag = "2")]
    ssml: String,
    #[prost(uint32, tag = "3")]
    provider: u32,
    #[prost(uint32, tag = "5")]
    voice: u32,
    #[prost(uint32, tag = "6")]
    codec: u32,
    #[prost(uint32, tag = "7")]
    rate: u32,
}

/// Le texte sans ses balises, pour l'écrire à l'écran.
pub fn written(ssml: &[String]) -> String {
    let mut text = String::new();
    for part in ssml {
        let mut inside = false;
        text.push(' ');
        for letter in part.chars() {
            match letter {
                '<' => inside = true,
                '>' => inside = false,
                _ if !inside => text.push(letter),
                _ => {}
            }
        }
    }
    let text = text.replace("&apos;", "'").replace("&quot;", "\"").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&");
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn said(metadata: Option<&Value>, when: &str) -> Option<String> {
    let ssml = metadata?.get(format!("narration.{when}.ssml"))?.as_str()?;
    (ssml.len() < 8000 && !written(&[ssml.to_owned()]).is_empty()).then(|| ssml.to_owned())
}

/// L'adresse de la suite, seulement si elle reste dans ce service.
fn next(page: &Value) -> Option<String> {
    let address = page.get("next_page_url").or_else(|| page.pointer("/pages/0/next_page_url"))?.as_str()?;
    let path = address.strip_prefix("hm:/").unwrap_or(address);
    (path.starts_with(SESSION) && !path.contains("..")).then(|| path.to_owned())
}

impl Discover {
    /// Le DJ arrive : son bonjour, puis ses premiers titres.
    pub async fn dj(&self) -> Result<Set> {
        let session = self.door()?.get_common(&format!("{SESSION}?contextUri={TALKING_DJ}&reason=interactive")).await?;
        let mut set = self.dj_next(&next(&session).ok_or(Error::NotFound)?).await?;
        let welcome = said(session.get("metadata"), "welcome");
        set.intro = welcome.into_iter().chain(set.intro).collect();
        set.jump.clone_from(&set.intro);
        Ok(set)
    }

    pub(crate) async fn dj_next(&self, path: &str) -> Result<Set> {
        let page = self.door()?.get_common(path).await?;
        let items: Vec<&Value> = list(page.get("tracks").or_else(|| page.pointer("/pages/0/tracks"))).collect();
        let ids: Vec<String> =
            items.iter().filter_map(|item| Some(item.get("uri")?.as_str()?.strip_prefix("spotify:track:")?.to_owned())).collect();
        if ids.is_empty() {
            return Err(Error::NotFound);
        }
        let first = items[0].get("metadata");
        let intro: Vec<String> = said(first, "intro").into_iter().collect();
        let jump = said(first, "jump").map_or_else(|| intro.clone(), |jump| vec![jump]);
        let theme = first.and_then(|first| first.get("station_subtitle")?.as_str()).unwrap_or_default().trim().to_owned();
        Ok(Set { theme, tracks: self.api().tracks(&ids).await?, intro, jump, next: next(&page) })
    }

    /// Fait dire ces textes. Rend l'adresse de chaque son, dans l'ordre.
    pub(crate) async fn dj_voices(&self, ssml: &[String]) -> Result<Vec<String>> {
        let mut door = self.door()?;
        let mut voices = Vec::new();
        for ssml in ssml {
            let speech = Speech { ssml: ssml.clone(), provider: 5, voice: 1, codec: 6, rate: 44_100 };
            voices.push(door.speech(&speech).await?);
        }
        Ok(voices)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn ecrit_ce_que_dit_le_dj_et_reste_dans_son_service() {
        let ssml = r#"<speak xml:lang="fr-FR">On passe à <entity type="artist" uri="1">Simon &amp; Oda</entity>, tout de suite.</speak>"#;
        assert_eq!(written(&["<speak>Salut !</speak>".to_owned(), ssml.to_owned()]), "Salut ! On passe à Simon & Oda, tout de suite.");
        assert_eq!(said(Some(&json!({ "narration.intro.ssml": "<speak></speak>" })), "intro"), None);
        let page = |url: &str| json!({ "next_page_url": url });
        assert_eq!(next(&page(&format!("hm:/{SESSION}/0?requestId=a"))), Some(format!("{SESSION}/0?requestId=a")));
        assert_eq!(next(&page("hm://playlist/v2/user/x")), None);
    }
}
