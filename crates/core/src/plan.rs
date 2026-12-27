//! La file de l'utilisateur. Spotify ne laisse ni réordonner ni vider la sienne : Unisson garde donc
//! les titres chez lui, et ne confie le premier à Spotify qu'au dernier moment.

use std::sync::Arc;

use crate::spotify::model::Track;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Planned {
    pub id: u64,
    pub track: Track,
    /// Ajouté par la lecture automatique, pas par l'utilisateur.
    pub auto: bool,
    /// Déjà dans la file de Spotify : il jouera quoi qu'il arrive.
    pub sent: bool,
}

/// Toujours dans cet ordre : confiés à Spotify, choisis, puis automatiques.
#[derive(Debug, Clone, Default)]
pub struct Plan {
    items: Arc<Vec<Planned>>,
    next: u64,
    /// Parmi les titres confiés, ceux qu'un « suivant » vient de faire passer.
    passing: usize,
}

impl Plan {
    pub fn items(&self) -> Arc<Vec<Planned>> {
        Arc::clone(&self.items)
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    fn sent(&self) -> usize {
        self.items.iter().take_while(|item| item.sent).count()
    }

    fn insert(&mut self, at: usize, tracks: impl IntoIterator<Item = Track>, auto: bool) {
        let added: Vec<_> = tracks
            .into_iter()
            .map(|track| {
                self.next += 1;
                Planned { id: self.next, track, auto, sent: false }
            })
            .collect();
        Arc::make_mut(&mut self.items).splice(at..at, added);
    }

    /// Juste après le titre en cours.
    pub fn first(&mut self, tracks: impl IntoIterator<Item = Track>) {
        self.insert(self.sent(), tracks, false);
    }

    /// Après les autres titres choisis.
    pub fn last(&mut self, tracks: impl IntoIterator<Item = Track>) {
        let at = self.items.iter().position(|item| item.auto && !item.sent).unwrap_or(self.items.len());
        self.insert(at, tracks, false);
    }

    pub fn automatic(&mut self, tracks: impl IntoIterator<Item = Track>) {
        self.insert(self.items.len(), tracks, true);
    }

    /// Le prochain à confier à Spotify, s'il n'en a pas déjà un.
    pub fn head(&self) -> Option<&Planned> {
        self.items.first().filter(|item| !item.sent)
    }

    /// Spotify a déjà le suivant.
    pub fn promised(&self) -> bool {
        self.sent() > 0
    }

    pub fn find(&self, id: u64) -> Option<&Planned> {
        self.items.iter().find(|item| item.id == id)
    }

    /// Titres encore à venir, sans ceux que l'utilisateur a choisis.
    pub fn waiting(&self) -> usize {
        self.items.iter().filter(|item| item.auto && !item.sent).count()
    }

    /// Le confie à Spotify.
    pub fn send(&mut self) -> Option<Planned> {
        self.head()?;
        let item = &mut Arc::make_mut(&mut self.items)[0];
        item.sent = true;
        Some(item.clone())
    }

    /// Le retire pour le jouer tout de suite.
    pub fn take(&mut self) -> Option<Track> {
        self.head()?;
        Some(Arc::make_mut(&mut self.items).remove(0).track)
    }

    pub fn remove(&mut self, id: u64) {
        Arc::make_mut(&mut self.items).retain(|item| item.id != id || item.sent);
    }

    /// Un refus de Spotify : le titre ne jouera pas.
    pub fn refused(&mut self, id: u64) {
        Arc::make_mut(&mut self.items).retain(|item| item.id != id);
    }

    /// Avance jusqu'à ce titre, qui sort de la file avec ceux d'avant. Rend tout ce qui sort : le titre voulu est le dernier.
    pub fn jump(&mut self, id: u64) -> Option<Vec<Planned>> {
        let at = self.items.iter().position(|item| item.id == id && !item.sent)?;
        Some(Arc::make_mut(&mut self.items).drain(..=at).collect())
    }

    /// Remet à leur place des titres sortis pour rien.
    pub fn restore(&mut self, items: Vec<Planned>) {
        let (sent, waiting): (Vec<_>, Vec<_>) = items.into_iter().partition(|item| item.sent);
        let at = self.sent();
        let items = Arc::make_mut(&mut self.items);
        items.splice(at..at, waiting);
        items.splice(0..0, sent);
    }

    /// Place un titre avant un autre, ou à la fin. Un titre automatique déplacé devient un choix.
    pub fn move_before(&mut self, id: u64, before: Option<u64>) {
        let Some(from) = self.items.iter().position(|item| item.id == id && !item.sent) else { return };
        if before == Some(id) {
            return;
        }
        let floor = self.sent();
        let items = Arc::make_mut(&mut self.items);
        let mut item = items.remove(from);
        let at = before.and_then(|before| items.iter().position(|item| item.id == before)).unwrap_or(items.len()).max(floor);
        item.auto = at > 0 && items[at - 1].auto;
        items.insert(at, item);
    }

    /// Un « suivant » part : le premier titre confié est consommé, même si son passage est trop bref pour être vu.
    pub fn skipped(&mut self) {
        self.passing = (self.passing + 1).min(self.sent());
    }

    /// Le titre en cours a changé : s'il vient d'ici, il quitte la file. Sinon les titres confiés sont déjà
    /// passés, sauf si l'utilisateur a lancé autre chose : Spotify les garde alors pour après.
    pub fn played(&mut self, launched: bool, is_playing: impl Fn(&str) -> bool) {
        let sent = self.sent();
        let seen = self.items[..sent].iter().position(|item| is_playing(&item.track.uri));
        let gone = seen.map_or(if launched { self.passing } else { sent }, |at| at + 1);
        self.passing = self.passing.saturating_sub(gone);
        if gone > 0 {
            Arc::make_mut(&mut self.items).drain(..gone);
        }
    }

    pub fn clear(&mut self) {
        Arc::make_mut(&mut self.items).retain(|item| item.sent);
    }

    /// Une autre liste commence : la suite automatique de la précédente n'a plus de sens.
    pub fn drop_automatic(&mut self) {
        if self.items.iter().any(|item| item.auto && !item.sent) {
            Arc::make_mut(&mut self.items).retain(|item| !item.auto || item.sent);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(name: &str) -> Track {
        Track { uri: name.to_owned(), name: name.to_owned(), ..Track::default() }
    }

    fn names(plan: &Plan) -> String {
        plan.items().iter().map(|item| item.track.name.clone()).collect()
    }

    fn id(plan: &Plan, name: &str) -> u64 {
        plan.items().iter().find(|item| item.track.name == name).unwrap().id
    }

    #[test]
    fn garde_l_ordre_des_choix_avant_la_suite_automatique() {
        let mut plan = Plan::default();
        plan.automatic([track("y"), track("z")]);
        plan.last([track("b")]);
        plan.last([track("c")]);
        plan.first([track("a")]);
        assert_eq!(names(&plan), "abcyz");
        assert_eq!(plan.send().unwrap().track.name, "a");
        assert!(plan.send().is_none() && plan.head().is_none(), "un seul à la fois chez Spotify");
        plan.first([track("d")]);
        assert_eq!(names(&plan), "adbcyz");
        plan.move_before(id(&plan, "c"), Some(id(&plan, "a")));
        plan.move_before(id(&plan, "b"), None);
        assert_eq!(names(&plan), "acdyzb");
        plan.remove(id(&plan, "a"));
        plan.remove(id(&plan, "d"));
        assert_eq!(names(&plan), "acyzb");
        plan.drop_automatic();
        assert_eq!(names(&plan), "ac");
        plan.played(false, |uri| uri == "a");
        assert_eq!(names(&plan), "c");
    }

    #[test]
    fn un_titre_confie_ne_bloque_jamais_la_file() {
        let mut plan = Plan::default();
        plan.last(["a", "b", "c"].map(track));
        plan.send();
        plan.played(true, |uri| uri == "x");
        assert_eq!(names(&plan), "abc", "Spotify le joue après la nouvelle liste");
        plan.skipped();
        plan.played(true, |uri| uri == "x");
        assert_eq!(names(&plan), "bc", "passé sans être vu");
        plan.send();
        plan.played(false, |uri| uri == "x");
        assert_eq!(names(&plan), "c");
    }

    #[test]
    fn saute_a_un_titre_de_la_file() {
        let mut plan = Plan::default();
        plan.last(["a", "b", "c", "d"].map(track));
        plan.send();
        let out = plan.jump(id(&plan, "c")).unwrap();
        assert_eq!((out.last().unwrap().track.name.as_str(), names(&plan).as_str()), ("c", "d"));
        plan.restore(out);
        assert_eq!((names(&plan).as_str(), plan.sent()), ("abcd", 1), "un refus de Spotify ne perd rien");
        plan.clear();
        assert_eq!(names(&plan), "a", "Spotify le jouera quoi qu'il arrive");
    }
}
