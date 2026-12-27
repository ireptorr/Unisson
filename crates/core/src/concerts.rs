//! Les concerts, tels que les montre l'application de Spotify. L'API officielle n'en dit rien : tout
//! passe par les pages internes, en lecture seule, une fois la connexion des Jams acceptée.
//!
//! La ville choisie ici reste sur cet ordinateur : celle du compte Spotify n'est jamais changée.
//! La forme des réponses vient des relevés de WaveeMusic (MIT, Christos Karapasias).

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::discover::{Discover, image, largest, list, number};
use crate::spotify::model::{Card, Kind, Named};
use crate::spotify::{Error, Result};
use crate::spotify_jam::Operation;

const FEED: Operation = Operation { name: "concertFeed", hashes: &["9cae2dbee3f47904c60bab45256260b3ddb9844d5ef25038c17112619d14ce9a"] };
const COUNT: Operation = Operation { name: "concertCount", hashes: &["29be9d486e073a49268e13ed9e2d2180187e669fcb7a19b98011aca7ab61b141"] };
const GENRES: Operation =
    Operation { name: "concertConcepts", hashes: &["a409c1eb39b6345e7993d424d2408b65a6699bafc2b8a03217033e517cd76b72"] };
const HOME: Operation = Operation { name: "userLocation", hashes: &["079939378ca79b67c6d047be9152ea940d21f10bbfa2f5d4cf4d8320d87774c2"] };
const PLACE: Operation =
    Operation { name: "concertLocationDetails", hashes: &["b13f195349f188fee25480ae889d782852d68663bf07743c654244454750d681"] };
const PLACES: Operation =
    Operation { name: "searchConcertLocations", hashes: &["43ededefcba8b3f519fd0c2d6c025dfeec9f742cf47d04a3c3711d95b27deda3"] };
const ARTIST: Operation =
    Operation { name: "ArtistConcerts", hashes: &["ef53c43b865496b9890b7167eab1dc614a8949ef9451b3c41184ea888de8bd2b"] };
const CONCERT: Operation = Operation {
    name: "concert",
    hashes: &[
        "21afefc1c7f9e38cbf7c60d03f5c8b6e602b7a91e04f2c2e0aa7d1743052768e",
        "3bd57025db4f4b2ccd76f1d7b23b24d6929b5fecc8901983bb062e6b530e5872",
    ],
};

const CONCERT_URI: &str = "spotify:concert:";
const SAVE: Operation =
    Operation { name: "addConcertToLibrary", hashes: &["c4670bb9503f201cff5a61ee426a0aa93cac0eaa1c1b9b8c66d53e058f270f7c"] };
const FORGET: Operation =
    Operation { name: "removeConcertFromLibrary", hashes: &["2b6a3dc45db6b423eb36c628ccb26768f2c03e75ae274e09a1701336d46dd21d"] };
/// Portraits cherchés un par un pour l'affiche d'un concert.
const PORTRAITS: usize = 6;

/// Une ville que Spotify connaît.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    /// Numéro GeoNames.
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub geohash: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Concert {
    pub id: String,
    pub title: String,
    pub artists: Vec<Named>,
    pub image: Option<String>,
    /// Heure de la salle, « 2026-08-31T19:30 ».
    pub start: String,
    pub venue: String,
    pub city: String,
    pub festival: bool,
}

/// Ce que l'on cherche. Tout vide : la ville du compte, sans date ni genre.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConcertFilter {
    pub place: Option<Place>,
    pub radius: u32,
    /// Premier et dernier jour, « 2026-08-31 ».
    pub dates: Option<(String, String)>,
    pub genres: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConcertGroup {
    /// Nom donné par Spotify au groupe, dans sa langue à lui.
    pub key: String,
    pub concerts: Vec<Concert>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Concerts {
    /// Rangées choisies par Spotify : près d'ici, pour toi, par genre.
    pub groups: Vec<ConcertGroup>,
    /// La liste complète, par date.
    pub all: Vec<Concert>,
    /// De quoi demander la suite de cette liste.
    pub next: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConcertGenre {
    pub uri: String,
    pub name: String,
}

/// Où l'on cherche, et ce que l'on peut y filtrer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConcertPlace {
    /// `None` si le compte n'a pas de ville et que l'utilisateur n'en a pas choisi.
    pub place: Option<Place>,
    pub genres: Vec<ConcertGenre>,
}

/// Où acheter une place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub seller: String,
    pub url: String,
    pub sold_out: bool,
    /// « 35 à 60 EUR », si le vendeur le dit.
    pub price: String,
    /// Début de la vente, quand elle n'est pas ouverte.
    pub opens: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ConcertPage {
    pub concert: Concert,
    pub doors: Option<String>,
    pub cancelled: bool,
    pub postponed: bool,
    pub region: String,
    /// Latitude et longitude de la salle.
    pub spot: Option<(f64, f64)>,
    pub offers: Vec<Offer>,
    pub artists: Vec<Card>,
    pub genres: Vec<String>,
    pub related: Vec<Concert>,
    /// Marqué « Ça m'intéresse » par ce compte.
    pub saved: bool,
}

impl Discover {
    /// La ville où chercher, avec les genres qu'on y joue.
    pub async fn concert_place(&self, chosen: Option<Place>) -> Result<ConcertPlace> {
        let place = match chosen {
            Some(place) if !place.geohash.is_empty() => Some(place),
            // Une ville trouvée par son nom arrive sans ses coordonnées.
            Some(place) => {
                let details = self.page(PLACE, json!({ "geonameId": place.id, "isAnonymous": false })).await;
                let found = details.ok().and_then(|page| places(&page).into_iter().find(|found| found.id == place.id));
                Some(found.unwrap_or(place))
            }
            None => self.page(HOME, json!({})).await?.pointer("/data/me/profile/location").and_then(place),
        };
        let geohash = place.as_ref().map_or("", |place| place.geohash.as_str());
        // Sans genres, la page reste utile.
        let genres =
            self.page(GENRES, json!({ "geohash": geohash, "conceptUri": null })).await.map(|page| genres(&page)).unwrap_or_default();
        Ok(ConcertPlace { place, genres })
    }

    pub async fn find_places(&self, text: &str) -> Result<Vec<Place>> {
        Ok(places(&self.page(PLACES, json!({ "query": text })).await?))
    }

    /// Les concerts qui conviennent, et la suite de la liste avec `next`.
    pub async fn concerts(&self, filter: ConcertFilter, next: Option<String>) -> Result<Concerts> {
        let mut wanted = variables(&filter);
        wanted["geoHash"] = if filter.place.as_ref().is_some_and(|place| place.id.is_empty()) {
            json!(filter.place.as_ref().map(|place| &place.geohash))
        } else {
            Value::Null
        };
        wanted["paginationKey"] = json!(next);
        let page = self.page(FEED, wanted).await?;
        let found = feed(&page);
        tracing::info!(groups = found.groups.len(), concerts = found.all.len(), more = found.next.is_some(), "concerts lus");
        Ok(found)
    }

    /// Combien de concerts conviennent.
    pub async fn count_concerts(&self, filter: ConcertFilter) -> Result<u64> {
        let page = self.page(COUNT, variables(&filter)).await?;
        page.pointer("/data/concerts/concerts/totalCount").and_then(number).ok_or(Error::Unexpected(200))
    }

    /// Toutes les dates d'un artiste. Vide sans la connexion des Jams.
    pub async fn artist_concerts(&self, id: &str) -> Result<Vec<Concert>> {
        if !self.inside() {
            return Ok(Vec::new());
        }
        let wanted = json!({ "artistUri": format!("spotify:artist:{id}"), "geoHash": null, "includeNearby": false });
        let page = self.page(ARTIST, wanted).await?;
        // Un artiste sans date rend un objet vide.
        Ok(gather(page.pointer("/data/concerts/concerts/items")))
    }

    pub async fn concert(&self, id: &str) -> Result<ConcertPage> {
        let page = self
            .page(CONCERT, json!({ "uri": format!("{CONCERT_URI}{id}"), "authenticated": true, "supportsPremiumUpsell": false }))
            .await?;
        let mut found = page.pointer("/data/concert").and_then(concert_page).ok_or(Error::NotFound)?;
        for artist in found.artists.iter_mut().filter(|artist| artist.image.is_none()).take(PORTRAITS) {
            match self.api().artist(&artist.id).await {
                Ok(card) => artist.image = card.image,
                Err(Error::RateLimited(_)) => break,
                Err(_) => {}
            }
        }
        if found.concert.image.is_none() {
            found.concert.image = found.artists.iter().find_map(|artist| artist.image.clone());
        }
        Ok(found)
    }

    /// Marque ce concert « Ça m'intéresse », ou retire la marque. Rend ce qui est vrai ensuite.
    pub async fn mark_concert(&self, id: &str, saved: bool) -> Result<bool> {
        let page = self.page(if saved { SAVE } else { FORGET }, json!({ "concertUri": format!("{CONCERT_URI}{id}") })).await?;
        page.get("data").filter(|data| !data.is_null()).map(|_| saved).ok_or(Error::Unexpected(200))
    }
}

fn variables(filter: &ConcertFilter) -> Value {
    json!({
        "geonameId": filter.place.as_ref().map(|place| &place.id).filter(|id| !id.is_empty()),
        "dateRange": filter.dates.as_ref().map(|(from, to)| json!({ "from": from, "to": to })),
        "conceptUris": (!filter.genres.is_empty()).then_some(&filter.genres),
        "radiusInKm": filter.radius.max(1),
    })
}

fn text(value: &Value, path: &str) -> String {
    value.pointer(path).and_then(Value::as_str).unwrap_or_default().trim().to_owned()
}

fn place(value: &Value) -> Option<Place> {
    let place = Place { id: text(value, "/geonameId"), name: text(value, "/name"), geohash: text(value, "/geoHash") };
    // Un compte sans ville rend des champs vides plutôt que rien.
    (!place.name.is_empty() && !(place.id.is_empty() && place.geohash.is_empty())).then_some(place)
}

fn places(page: &Value) -> Vec<Place> {
    list(page.pointer("/data/concertLocations/items")).filter_map(place).filter(|place| !place.id.is_empty()).collect()
}

fn genres(page: &Value) -> Vec<ConcertGenre> {
    let weight = |item: &&Value| item.get("weight").and_then(Value::as_f64).unwrap_or(0.0);
    let mut items: Vec<&Value> = list(page.pointer("/data/concertConcepts/items")).collect();
    items.sort_by(|one, other| weight(other).total_cmp(&weight(one)));
    let genre = |item: &Value| ConcertGenre { uri: text(item, "/data/uri"), name: text(item, "/data/name") };
    items.into_iter().map(genre).filter(|genre| !genre.uri.is_empty() && !genre.name.is_empty()).collect()
}

fn concert(value: &Value) -> Option<Concert> {
    let data = value.get("data").unwrap_or(value);
    let id = data.get("uri")?.as_str()?.strip_prefix(CONCERT_URI)?.to_owned();
    // L'heure est celle de la salle : le décalage qui la suit ne dit rien d'utile.
    let start = text(data, "/startDateIsoString");
    let start = start.get(..16).or(start.get(..10))?.to_owned();
    if !id.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
        return None;
    }
    let artist = |item: &Value| {
        let data = item.get("data").unwrap_or(item);
        let name = text(data, "/profile/name");
        let id = data.get("uri").and_then(Value::as_str).and_then(|uri| uri.strip_prefix("spotify:artist:")).map(str::to_owned);
        (!name.is_empty()).then_some(Named { id, name })
    };
    let artists: Vec<Named> = list(data.pointer("/artists/items")).filter_map(artist).collect();
    let title = Some(text(data, "/title")).filter(|title| !title.is_empty()).or_else(|| Some(artists.first()?.name.clone()))?;
    let pictures = ["/images/items/0/sources", "/visuals/avatarImage/sources"].iter().find_map(|path| image(data.pointer(path)));
    let portrait = || list(data.pointer("/artists/items")).find_map(|item| image(item.pointer("/data/visuals/avatarImage/sources")));
    Some(Concert {
        id,
        title,
        image: pictures.or_else(portrait),
        artists,
        start,
        venue: text(data, "/location/name"),
        city: text(data, "/location/city"),
        festival: data.get("festival").and_then(Value::as_bool).unwrap_or(false),
    })
}

/// Tous les concerts d'une liste, y compris ceux des tournées que Spotify regroupe.
fn gather(items: Option<&Value>) -> Vec<Concert> {
    fn walk(items: Option<&Value>, seen: &mut HashSet<String>, found: &mut Vec<Concert>) {
        for item in list(items) {
            if let Some(concert) = concert(item) {
                if seen.insert(concert.id.clone()) {
                    found.push(concert);
                }
            } else {
                walk(item.get("concerts").or_else(|| item.pointer("/data/concerts")), seen, found);
            }
        }
    }
    let mut found = Vec::new();
    walk(items, &mut HashSet::new(), &mut found);
    found
}

fn feed(page: &Value) -> Concerts {
    let mut concerts = Concerts::default();
    let mut seen = HashSet::new();
    for section in list(page.pointer("/data/liveEventsFeed/sections")) {
        let whole = section.get("__typename").and_then(Value::as_str) == Some("AllEvents") || section.get("sections").is_some();
        if whole {
            let next = section.get("paginationKey").and_then(Value::as_str).filter(|key| !key.is_empty());
            concerts.next = next.map(str::to_owned).or(concerts.next);
            let parts = list(section.get("sections")).flat_map(|part| gather(part.get("concerts")));
            let all = parts.chain(gather(section.get("concerts")));
            concerts.all.extend(all.filter(|concert| seen.insert(concert.id.clone())));
        } else {
            let found = gather(section.get("concerts"));
            if !found.is_empty() {
                concerts.groups.push(ConcertGroup { key: text(section, "/key"), concerts: found });
            }
        }
    }
    concerts
}

fn offer(value: &Value) -> Option<Offer> {
    let url = text(value, "/url");
    // L'adresse part dans le navigateur : rien d'autre qu'une page web.
    if !url.starts_with("https://") {
        return None;
    }
    let amount = |path: &str| value.pointer(path).and_then(|price| price.as_f64().or_else(|| price.as_str()?.parse().ok()));
    let price = match (amount("/minPrice"), amount("/maxPrice"), text(value, "/currency")) {
        (_, _, currency) if currency.is_empty() => String::new(),
        (Some(least), Some(most), currency) if most > least => format!("{least:.0} à {most:.0} {currency}"),
        (Some(price), _, currency) | (None, Some(price), currency) => format!("{price:.0} {currency}"),
        _ => String::new(),
    };
    let sale = text(value, "/saleType").to_lowercase();
    Some(Offer {
        seller: Some(text(value, "/providerName")).filter(|name| !name.is_empty()).unwrap_or_else(|| "Billetterie".to_owned()),
        url,
        sold_out: matches!(text(value, "/availability").to_uppercase().as_str(), "SOLD_OUT" | "UNAVAILABLE") || sale == "sold-out",
        price,
        opens: Some(text(value, "/dates/startDateIsoString")).filter(|date| date.len() >= 10),
    })
}

fn concert_page(data: &Value) -> Option<ConcertPage> {
    let mut shown = concert(data)?;
    let artists: Vec<Card> = list(data.pointer("/artists/items"))
        .filter_map(|item| {
            let artist = item.get("data")?;
            let uri = artist.get("uri")?.as_str()?;
            Some(Card {
                kind: Kind::Artist,
                id: uri.strip_prefix("spotify:artist:")?.to_owned(),
                uri: uri.to_owned(),
                name: text(artist, "/profile/name"),
                detail: "Artiste".to_owned(),
                image: image(artist.pointer("/visuals/avatarImage/sources")),
                date: String::new(),
            })
        })
        .collect();
    let wide = list(data.pointer("/artists/items")).find_map(|item| largest(item.pointer("/data/headerImage/data/sources")?));
    shown.image = wide.or(shown.image);
    let status = text(data, "/status").to_uppercase();
    let coordinate = |name: &str| data.pointer(&format!("/location/coordinates/{name}")).and_then(Value::as_f64);
    Some(ConcertPage {
        doors: Some(text(data, "/doorsOpenTimeIsoString")).filter(|time| time.len() >= 16),
        cancelled: status.contains("CANCEL"),
        postponed: status.contains("POSTPONED"),
        region: [text(data, "/location/region"), text(data, "/location/country")]
            .into_iter()
            .filter(|part| !part.is_empty() && *part != shown.city)
            .collect::<Vec<_>>()
            .join(", "),
        spot: coordinate("latitude").zip(coordinate("longitude")),
        offers: list(data.pointer("/offers/items")).filter_map(offer).collect(),
        genres: list(data.pointer("/concepts/items")).map(|item| text(item, "/data/name")).filter(|name| !name.is_empty()).collect(),
        related: gather(data.pointer("/relatedConcerts/items")),
        saved: data.get("saved").and_then(Value::as_bool).unwrap_or(false),
        artists,
        concert: shown,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lit_les_concerts_malgre_leurs_formes() {
        let show = |id: &str| {
            json!({ "__typename": "ConcertV2ResponseWrapper", "data": {
                "uri": format!("spotify:concert:{id}"), "title": "Oda en tournée", "startDateIsoString": "2027-02-03T20:00+01:00",
                "location": { "name": "Le Trianon", "city": "Paris" },
                "artists": { "items": [{ "data": { "uri": "spotify:artist:r1", "profile": { "name": "Oda" } } }] },
            } })
        };
        let playlist =
            json!({ "__typename": "PlaylistResponseWrapper", "data": { "uri": "spotify:playlist:p1", "name": "Concerts Near You" } });
        let page = json!({ "data": { "liveEventsFeed": { "sections": [
            { "__typename": "ConcertCarousel", "key": "concerts-near-you", "concerts": [playlist, show("a"), show("a")] },
            { "__typename": "LiveEventSection", "key": "vide", "concerts": [] },
            { "__typename": "AllEvents", "paginationKey": "MjU=", "sections": [
                { "key": "2027-02-03", "concerts": [show("a"), { "__typename": "ConcertGroup", "concerts": [show("b"), show("c")] }] },
            ] },
        ] } } });
        let found = feed(&page);
        assert_eq!((found.groups.len(), found.groups[0].concerts.len(), found.all.len()), (1, 1, 3));
        assert_eq!(found.next.as_deref(), Some("MjU="));
        assert_eq!((found.all[1].start.as_str(), found.all[1].artists[0].id.as_deref()), ("2027-02-03T20:00", Some("r1")));

        // Sans date annoncée, Spotify rend des objets vides.
        assert!(gather(json!({ "data": { "concerts": {} } }).pointer("/data/concerts/concerts/items")).is_empty());
        assert_eq!(place(&json!({ "geoHash": "u15pmurhmcgq", "geonameId": "", "name": "" })), None);
        assert_eq!(offer(&json!({ "url": "file:///etc/passwd", "providerName": "X" })), None);
        let ticket = offer(&json!({ "url": "https://billets.test/1", "minPrice": 35.0, "maxPrice": "60", "currency": "EUR" })).unwrap();
        assert_eq!((ticket.seller.as_str(), ticket.price.as_str()), ("Billetterie", "35 à 60 EUR"));
    }
}
