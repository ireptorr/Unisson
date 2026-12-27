//! Durées, dates et nombres, à la française.

use std::time::Duration;

use chrono::{DateTime, Datelike, Local, NaiveDate, TimeZone, Timelike};

pub fn duration(value: Duration) -> String {
    let seconds = value.as_secs();
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 { format!("{hours}:{minutes:02}:{seconds:02}") } else { format!("{minutes}:{seconds:02}") }
}

pub fn count(number: usize, word: &str) -> String {
    format!("{number} {word}{}", if number > 1 { "s" } else { "" })
}

/// Grand nombre, par tranches de trois chiffres.
pub fn big(number: u64) -> String {
    let digits = number.to_string();
    let mut text = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            text.push('\u{a0}');
        }
        text.push(digit);
    }
    text
}

pub fn ago(at: u64, now: u64) -> String {
    let minutes = now.saturating_sub(at) / 60_000;
    match minutes {
        0 => "À l'instant".to_owned(),
        1..60 => format!("Il y a {minutes} min"),
        60..1440 => format!("Il y a {} h", minutes / 60),
        _ => format!("Il y a {} j", minutes / 1440),
    }
}

fn local(at: u64) -> Option<DateTime<Local>> {
    Local.timestamp_millis_opt(i64::try_from(at).ok()?).single()
}

pub fn clock(at: u64) -> String {
    local(at).map_or_else(String::new, |time| format!("{:02}:{:02}", time.hour(), time.minute()))
}

pub fn date_of(at: u64) -> Option<NaiveDate> {
    local(at).map(|time| time.date_naive())
}

pub fn day(date: NaiveDate, today: NaiveDate) -> String {
    const MONTHS: [&str; 12] =
        ["janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre", "octobre", "novembre", "décembre"];
    match (today - date).num_days() {
        0 => return "Aujourd'hui".to_owned(),
        1 => return "Hier".to_owned(),
        _ => {}
    }
    let month = MONTHS[date.month0() as usize];
    let day = if date.day() == 1 { "1er".to_owned() } else { date.day().to_string() };
    if date.year() == today.year() { format!("{day} {month}") } else { format!("{day} {month} {}", date.year()) }
}

/// Date d'une réponse de Spotify, « 2026-03-02T10:20:30Z », « 2026-03 » ou « 2026 ».
pub fn iso_date(text: &str) -> String {
    // Avec une heure, c'est celle de Greenwich : passé minuit chez nous, le jour n'est pas le même.
    let moment = DateTime::parse_from_rfc3339(text).ok().map(|moment| moment.with_timezone(&Local).date_naive());
    let date = moment.or_else(|| NaiveDate::parse_from_str(text.get(..10)?, "%Y-%m-%d").ok());
    date.map_or_else(|| text.get(..4).unwrap_or_default().to_owned(), |date| day(date, today()))
}

/// Durée en toutes lettres, pour un album ou un épisode.
pub fn long_duration(value: Duration) -> String {
    let minutes = value.as_secs().div_ceil(60);
    if minutes < 60 { format!("{minutes} min") } else { format!("{} h {:02} min", minutes / 60, minutes % 60) }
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

pub fn today() -> NaiveDate {
    Local::now().date_naive()
}

pub fn greeting() -> &'static str {
    if (5..18).contains(&Local::now().hour()) { "Bonjour" } else { "Bonsoir" }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oublie_les_accents() {
        assert_eq!(plain("Réglages, ÇA et l’Œuvre 2"), "reglages, ca et l'oeuvre 2");
    }

    #[test]
    fn ecrit_durees_et_dates() {
        assert_eq!(duration(Duration::from_secs(65)), "1:05");
        assert_eq!(duration(Duration::from_secs(3725)), "1:02:05");
        assert_eq!(ago(0, 59_000), "À l'instant");
        assert_eq!(ago(0, 3 * 3_600_000), "Il y a 3 h");
        let date = |y, m, d| NaiveDate::from_ymd_opt(y, m, d).unwrap();
        let today = date(2026, 3, 2);
        assert_eq!(day(date(2026, 3, 1), today), "Hier");
        assert_eq!(day(date(2026, 1, 1), today), "1er janvier");
        assert_eq!(day(date(2025, 8, 14), today), "14 août 2025");
        assert_eq!((iso_date("1999"), iso_date("2001-05-04T10:00:00Z")), ("1999".into(), "4 mai 2001".into()));
        assert_eq!(long_duration(Duration::from_secs(3725)), "1 h 03 min");
        assert_eq!((count(1, "titre"), count(3, "titre")), ("1 titre".into(), "3 titres".into()));
    }
}
