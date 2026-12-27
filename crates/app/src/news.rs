//! Une fois par jour : les artistes suivis ont-ils sorti quelque chose ?

use eframe::egui::Context;
use unisson_core::model::Card;
use unisson_core::{Command, Remote};

use crate::cx::Cx;
use crate::format::{count, today};

/// La bibliothèque et l'accueil passent d'abord : cette recherche coûte une demande par artiste.
const LATER: f64 = 25.0;

#[derive(Default)]
pub struct News {
    since: Option<f64>,
    asked: Option<Remote<Vec<Card>>>,
}

impl News {
    pub fn poll(&mut self, ctx: &Context, cx: &Cx) {
        let preferences = &cx.state.session.preferences;
        let day = today().to_string();
        if !preferences.announce_releases || preferences.releases_day == day {
            return;
        }
        let now = ctx.input(|input| input.time);
        if now - *self.since.get_or_insert(now) < LATER {
            return;
        }
        let asked = self.asked.get_or_insert_with(|| cx.core.fetch(|api| async move { api.releases().await }));
        let Some(answer) = asked.get() else { return };
        self.asked = None;
        let Ok(found) = answer else {
            // Un refus : on réessaie plus tard, sans insister.
            self.since = Some(now + 3600.0);
            return;
        };
        let new = fresh(&found, &preferences.known_releases);
        match new[..] {
            [] => {}
            [card] => cx.send(Command::Notify(format!("Nouveau : « {} » de {}.", card.name, card.detail))),
            _ => cx.send(Command::Notify(format!("{} de tes artistes. Elles sont sous la cloche.", count(new.len(), "nouveauté")))),
        }
        let many = new.len();
        cx.prefer(|preferences| {
            preferences.releases_day = day;
            preferences.new_releases += many;
            preferences.known_releases = found.iter().map(|card| card.id.clone()).collect();
        });
    }
}

/// Celles que l'on n'a jamais vues. La toute première fois, rien n'est nouveau.
fn fresh<'a>(found: &'a [Card], known: &[String]) -> Vec<&'a Card> {
    if known.is_empty() { Vec::new() } else { found.iter().filter(|card| !known.contains(&card.id)).collect() }
}

#[cfg(test)]
mod tests {
    use unisson_core::model::Kind;

    use super::*;

    #[test]
    fn ne_signale_que_ce_qui_est_nouveau() {
        let card = |id: &str| Card {
            kind: Kind::Album,
            id: id.into(),
            uri: String::new(),
            name: id.into(),
            detail: String::new(),
            image: None,
            date: String::new(),
        };
        let found = [card("a"), card("b")];
        assert!(fresh(&found, &[]).is_empty());
        assert_eq!(fresh(&found, &["b".into()]).len(), 1);
    }
}
