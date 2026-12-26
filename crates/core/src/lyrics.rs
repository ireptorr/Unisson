//! Paroles de LRCLIB, une base ouverte. Spotify ne donne pas les siennes.

use serde::Deserialize;

use crate::texts::Failure;

const NOT_FOUND: u16 = 404;
const MAX_BYTES: usize = 200_000;

#[derive(Debug, Clone)]
pub struct Wanted {
    pub name: String,
    pub artist: String,
    pub album: String,
    pub duration_ms: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Line {
    /// `None` pour des paroles sans minutage.
    pub at_ms: Option<u64>,
    pub text: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Found {
    plain_lyrics: Option<String>,
    synced_lyrics: Option<String>,
}

pub struct Lyrics {
    http: reqwest::Client,
    url: String,
}

impl Lyrics {
    pub fn new(http: reqwest::Client, api: String) -> Self {
        Self { http, url: format!("{api}/api/get") }
    }

    /// Une liste vide si le titre n'a pas de paroles connues.
    pub async fn find(&self, wanted: &Wanted) -> Result<Vec<Line>, Failure> {
        self.ask(wanted).await.map_err(|error| {
            tracing::warn!(error = %error.without_url(), "paroles indisponibles");
            Failure::new("Le service de paroles ne répond pas.")
        })
    }

    async fn ask(&self, wanted: &Wanted) -> Result<Vec<Line>, reqwest::Error> {
        let seconds = (wanted.duration_ms / 1000).to_string();
        let query = [("track_name", &wanted.name), ("artist_name", &wanted.artist), ("album_name", &wanted.album), ("duration", &seconds)];
        let response = self.http.get(&self.url).query(&query).send().await?;
        if response.status().as_u16() == NOT_FOUND {
            return Ok(Vec::new());
        }
        let found: Found = response.error_for_status()?.json().await?;
        let usable = |text: &String| !text.trim().is_empty() && text.len() <= MAX_BYTES;
        if let Some(synced) = found.synced_lyrics.filter(usable) {
            let lines = parse_synced(&synced);
            if !lines.is_empty() {
                return Ok(lines);
            }
        }
        let plain = found.plain_lyrics.filter(usable).unwrap_or_default();
        Ok(plain.lines().map(|text| Line { at_ms: None, text: text.trim().to_owned() }).collect())
    }
}

/// Lit `[mm:ss.cc] texte`. Un refrain peut porter plusieurs instants sur une même ligne.
fn parse_synced(text: &str) -> Vec<Line> {
    let mut lines = Vec::new();
    for line in text.lines() {
        let mut rest = line.trim();
        let mut times = Vec::new();
        while let Some((stamp, after)) = rest.strip_prefix('[').and_then(|inner| inner.split_once(']')) {
            let Some(at) = parse_stamp(stamp) else { break };
            times.push(at);
            rest = after.trim_start();
        }
        lines.extend(times.into_iter().map(|at| Line { at_ms: Some(at), text: rest.to_owned() }));
    }
    lines.sort_by_key(|line| line.at_ms);
    lines
}

fn parse_stamp(stamp: &str) -> Option<u64> {
    let (minutes, seconds) = stamp.split_once(':')?;
    let (whole, fraction) = seconds.split_once(['.', ':']).unwrap_or((seconds, "0"));
    if fraction.is_empty() || !fraction.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    // « 5 », « 50 » et « 500 » valent tous une demi-seconde.
    let millis: u64 = format!("{fraction:0<3}")[..3].parse().ok()?;
    let (minutes, whole): (u64, u64) = (minutes.parse().ok()?, whole.parse().ok()?);
    minutes.checked_mul(60)?.checked_add(whole)?.checked_mul(1000)?.checked_add(millis)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lit_les_paroles_minutees() {
        let lines = parse_synced("[ar:Quelqu'un]\n[00:12.50] Un\n[00:01.5][00:20.123]Refrain\n[00:15.00]\nsans temps");
        let read: Vec<_> = lines.iter().map(|line| (line.at_ms.unwrap(), line.text.as_str())).collect();
        assert_eq!(read, [(1_500, "Refrain"), (12_500, "Un"), (15_000, ""), (20_123, "Refrain")]);
    }

    #[test]
    fn ignore_les_temps_absurdes() {
        for stamp in ["", "a:b", "1:2.é", "99999999999999999999:0", "0:1."] {
            assert_eq!(parse_stamp(stamp), None, "{stamp}");
        }
    }
}
