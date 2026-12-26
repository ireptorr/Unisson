//! Les invitations : un lien long, un lien court à suivre, une adresse `spotify:` ou le code seul.

use url::Url;

use crate::spotify::Result;

const HOPS: usize = 5;
/// Les liens courts ne sont suivis que chez Spotify.
const HOSTS: [&str; 4] = ["open.spotify.com", "spotify.link", "spotify.app.link", "link.tospotify.com"];
const MARKS: [&str; 2] = ["socialsession/", "socialsession:"];

pub fn invitation(token: &str) -> String {
    format!("https://open.spotify.com/socialsession/{token}")
}

fn is_token(text: &str) -> bool {
    (8..=128).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

/// Le code contenu dans un texte, écrit en clair ou encodé dans une autre adresse.
fn find(text: &str) -> Option<String> {
    let text = text.replace("%2F", "/").replace("%2f", "/").replace("%3A", ":").replace("%3a", ":");
    MARKS.iter().find_map(|mark| {
        text.split(mark).skip(1).find_map(|rest| {
            let end = rest.find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))).unwrap_or(rest.len());
            is_token(&rest[..end]).then(|| rest[..end].to_owned())
        })
    })
}

fn followable(url: &Url) -> bool {
    url.scheme() == "https" && url.host_str().is_some_and(|host| HOSTS.contains(&host))
}

/// Trouve le code d'une invitation, en suivant un lien court s'il le faut.
pub async fn token(http: &reqwest::Client, text: &str) -> Result<Option<String>> {
    let text = text.trim();
    if let Some(token) = find(text) {
        return Ok(Some(token));
    }
    if is_token(text) {
        return Ok(Some(text.to_owned()));
    }
    // Un message d'invitation contient parfois une phrase autour du lien.
    let Some(mut url) = text.split_whitespace().find_map(|word| Url::parse(word).ok().filter(followable)) else { return Ok(None) };
    for _ in 0..HOPS {
        let response = http.get(url.clone()).send().await?;
        let next = response.headers().get(reqwest::header::LOCATION).and_then(|next| next.to_str().ok()).map(str::to_owned);
        let Some(next) = next else { return Ok(find(&response.text().await?)) };
        if let Some(token) = find(&next) {
            return Ok(Some(token));
        }
        match url.join(&next) {
            Ok(next) if followable(&next) => url = next,
            _ => return Ok(None),
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trouve_le_code_dans_toutes_les_formes_de_lien() {
        for text in [
            "https://open.spotify.com/socialsession/4kVnUBuGwLd2ODB9?si=abc",
            "spotify:socialsession:4kVnUBuGwLd2ODB9",
            "https://spotify.app.link/?$deeplink_path=socialsession%2F4kVnUBuGwLd2ODB9&x=1",
            "Rejoins mon Jam ! https://open.spotify.com/socialsession/4kVnUBuGwLd2ODB9",
        ] {
            assert_eq!(find(text).as_deref(), Some("4kVnUBuGwLd2ODB9"), "{text}");
        }
        assert_eq!(find("https://open.spotify.com/track/4kVnUBuGwLd2ODB9"), None);
        assert_eq!(find("socialsession/../../v1/me"), None);
    }

    #[test]
    fn ne_suit_que_les_liens_de_spotify() {
        let followed = |text: &str| Url::parse(text).is_ok_and(|url| followable(&url));
        assert!(followed("https://spotify.link/abcdef"));
        for refused in ["http://spotify.link/a", "https://spotify.link.exemple.fr/a", "https://127.0.0.1/a"] {
            assert!(!followed(refused), "{refused}");
        }
    }
}
