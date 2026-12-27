use eframe::egui::{Align, CursorIcon, Label, Layout, OpenUrl, Rect, RichText, Role, Sense, Stroke, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use unisson_core::{Accent, Command, LibrarySort, LibraryView, LinkStatus, PlayerStatus, Remote, StartPage};
use unisson_protocol::ClientMessage;

use super::Route;
use super::files::FolderPicker;
use crate::cx::Cx;
use crate::dialogs::Dialog;
use crate::format::{count, plain};
use crate::sound::SoundSettings;
use crate::theme::{ACCENTS, LINE, SOFT, TEXT, accent_color, body, music, strong};
use crate::widgets::{self, Tone, bar, button, checkbox, code, heading, hint, page_title, text_field};

const FIELD: f32 = 380.0;
const LINE_WIDTH: f32 = 780.0;

pub struct Settings {
    client_id: ClientId,
    server: String,
    advanced: bool,
    sound: SoundSettings,
    search: String,
    folders: FolderPicker,
    proxy: String,
    /// Taille du cache, mesurée une fois par visite.
    cache: Remote<u64>,
    emptied: bool,
}

/// Champ du Client ID, commun à l'accueil et aux réglages.
#[derive(Default)]
pub struct ClientId(String);

impl ClientId {
    pub fn new(cx: &Cx) -> Self {
        Self(cx.state.session.client_id.clone().unwrap_or_default())
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &Cx, action: &str) {
        ui.label(RichText::new("Client ID Spotify").font(strong(14.0)));
        bar(ui, |ui| {
            let (_, entered) = text_field(ui, &mut self.0, "Client ID Spotify", "32 caractères", FIELD);
            if button(ui, action, Tone::Main).clicked() || entered {
                cx.send(Command::SetClientId(self.0.clone()));
            }
        });
        bar(ui, |ui| {
            hint(ui, "Adresse de retour à déclarer :");
            if code(ui, &cx.state.session.redirect, "Copier l'adresse de retour").clicked() {
                cx.copy(ui.ctx(), &cx.state.session.redirect, "Adresse copiée.");
            }
        });
    }
}

fn wrapped_hint(ui: &mut Ui, text: &str) {
    ui.scope(|ui| {
        ui.set_max_width(ui.available_width().min(620.0));
        ui.add(Label::new(RichText::new(text).size(13.0).color(SOFT)).wrap());
    });
}

/// Une ligne de réglage : son nom et une phrase à gauche, sa commande à droite.
/// Une recherche en cours cache celles qui ne la concernent pas.
pub struct Lines<'a> {
    words: &'a str,
}

impl Lines<'_> {
    /// Vrai si la recherche en cours, s'il y en a une, concerne ce mot.
    pub fn concerns(&self, word: &str) -> bool {
        plain(word).contains(self.words)
    }

    pub fn heading(&self, ui: &mut Ui, text: &str) {
        if self.words.is_empty() {
            heading(ui, text);
        }
    }

    pub fn line(&self, ui: &mut Ui, name: &str, detail: &str, control: impl FnOnce(&mut Ui)) {
        if !self.words.is_empty() && !plain(&format!("{name} {detail}")).contains(self.words) {
            return;
        }
        let width = ui.available_width().min(LINE_WIDTH);
        let words = (!detail.is_empty()).then(|| widgets::rows(ui, detail, body(13.0), SOFT, width - 270.0, 3));
        let below = words.as_ref().map_or(0.0, |words| words.size().y);
        let (_, rect) = ui.allocate_space(vec2(width, (34.0 + below).max(46.0)));
        let middle = rect.center().y;
        let top = middle - (20.0 + below) / 2.0;
        widgets::paint_line(ui, pos2(rect.left(), top + 9.0), name, strong(14.5), TEXT, width - 260.0);
        if let Some(words) = words {
            ui.painter().galley(pos2(rect.left(), top + 21.0), words, SOFT);
        }
        let place = Rect::from_min_max(pos2(rect.right() - 250.0, middle - 19.0), pos2(rect.right(), middle + 19.0));
        let layout = Layout::right_to_left(Align::Center);
        control(&mut ui.new_child(UiBuilder::new().max_rect(place).layout(layout).id_salt(name)));
    }

    pub fn switch(&self, ui: &mut Ui, name: &str, detail: &str, on: bool, change: impl FnOnce()) {
        self.line(ui, name, detail, |ui| {
            if widgets::switch(ui, on, name) {
                change();
            }
        });
    }

    pub fn choice<T: Copy + PartialEq>(&self, ui: &mut Ui, name: &str, detail: &str, now: T, all: &[(T, &str)], change: impl FnOnce(T)) {
        self.line(ui, name, detail, |ui| {
            if let Some(chosen) = widgets::choice(ui, name, now, all) {
                change(chosen);
            }
        });
    }

    pub fn action(&self, ui: &mut Ui, name: &str, detail: &str, text: &str, tone: Tone) -> bool {
        let mut clicked = false;
        self.line(ui, name, detail, |ui| clicked = button(ui, text, tone).clicked());
        clicked
    }
}

/// Les mêmes que ceux du clavier : au-delà, la fenêtre n'aurait plus la place de tout montrer.
const ZOOMS: [(u16, &str); 7] =
    [(80, "80 %"), (90, "90 %"), (100, "100 %"), (110, "110 %"), (125, "125 %"), (140, "140 %"), (160, "160 %")];

impl Settings {
    pub fn new(cx: &Cx) -> Self {
        Self {
            client_id: ClientId::new(cx),
            server: cx.state.session.server.clone().unwrap_or_default(),
            advanced: false,
            sound: SoundSettings::default(),
            search: String::new(),
            folders: FolderPicker::default(),
            proxy: cx.state.session.preferences.proxy.clone().unwrap_or_default(),
            cache: cx.core.cache_size(),
            emptied: false,
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        page_title(ui, "Réglages");
        text_field(ui, &mut self.search, "Chercher un réglage", "Chercher un réglage", 300.0);
        let words = plain(self.search.trim());
        let lines = Lines { words: &words };
        account(ui, cx, &lines);
        self.sound.ui(ui, cx, &lines);
        playing(ui, cx, &lines);
        display(ui, cx, &lines);
        library(ui, cx, &lines);
        super::files::settings(ui, cx, &lines, &mut self.folders);
        listening(ui, cx, &lines);
        application(ui, cx, &lines);
        self.machine(ui, cx, &lines);
        if !words.is_empty() {
            return;
        }

        super::spotify_jam::settings(ui, cx);

        if cx.codes() {
            heading(ui, "Amis par code");
            if cx.state.social.status == LinkStatus::Online {
                Self::account(ui, cx);
            } else {
                crate::people::unreachable(ui, cx);
            }
        }

        heading(ui, "À propos");
        let player = match cx.state.player.status {
            PlayerStatus::Ready => "prêt",
            PlayerStatus::Loading => "en chargement",
            PlayerStatus::Lost => "en reconnexion",
            PlayerStatus::Failed(_) => "en échec",
        };
        ui.label(format!("Unisson {}. Lecteur Spotify : {player}.", env!("CARGO_PKG_VERSION")));
        crate::update::settings(ui, cx);
        wrapped_hint(
            ui,
            "Projet indépendant, sans lien avec Spotify AB. Paroles de LRCLIB. Suggestions de ListenBrainz et MusicBrainz, présentations de Wikipédia.",
        );

        ui.add_space(16.0);
        if button(ui, if self.advanced { "Masquer les réglages avancés" } else { "Réglages avancés" }, Tone::Quiet).clicked() {
            self.advanced = !self.advanced;
        }
        if self.advanced {
            self.advanced(ui, cx);
        }
    }

    /// Stockage, réseau et carte graphique. Tout s'y applique au lancement.
    fn machine(&mut self, ui: &mut Ui, cx: &mut Cx, lines: &Lines) {
        let now = cx.state.session.preferences.clone();
        lines.heading(ui, "Stockage et compatibilité");
        let size = self.cache.get().and_then(Result::ok).map_or_else(String::new, |bytes| format!("{} Mo. ", bytes.div_ceil(1_000_000)));
        let detail = if self.emptied {
            "Le cache sera vidé au prochain lancement.".to_owned()
        } else {
            format!("{size}Ce que le lecteur garde pour aller plus vite. Le vider ne retire rien de ta bibliothèque.")
        };
        if lines.action(ui, "Cache", &detail, "Vider", Tone::Quiet) {
            self.emptied = cx.core.empty_cache();
        }
        lines.switch(
            ui,
            "Accélération matérielle",
            "La carte graphique dessine la fenêtre. Éteins-la seulement si l'affichage a des défauts. Au prochain lancement.",
            now.hardware,
            || cx.prefer(|preferences| preferences.hardware = !now.hardware),
        );
        lines.line(ui, "Serveur mandataire", "Vide, Unisson suit celui de Windows. Au prochain lancement.", |ui| {
            let changed = self.proxy.trim() != now.proxy.as_deref().unwrap_or_default();
            let saved = changed && button(ui, "Garder", Tone::Main).clicked();
            let width = if changed { 150.0 } else { 240.0 };
            let (_, entered) = text_field(ui, &mut self.proxy, "Serveur mandataire", "http://hôte:port", width);
            if (saved || entered) && changed {
                let wanted = Some(self.proxy.trim()).filter(|text| !text.is_empty());
                let clean = wanted.and_then(unisson_core::clean_proxy);
                if wanted.is_some() && clean.is_none() {
                    cx.send(Command::Notify("Cette adresse n'est pas celle d'un serveur mandataire.".to_owned()));
                } else {
                    self.proxy = clean.clone().unwrap_or_default();
                    cx.prefer(|preferences| preferences.proxy = clean);
                }
            }
        });
    }

    fn advanced(&mut self, ui: &mut Ui, cx: &Cx) {
        ui.add_space(8.0);
        if cx.state.session.ready_made {
            wrapped_hint(ui, "Tout est déjà rempli. Ne change ces champs que si tu héberges ta propre version.");
            ui.add_space(6.0);
        }
        self.client_id.ui(ui, cx, "Changer");
        ui.add_space(10.0);
        let codes = cx.codes();
        if checkbox(ui, codes, "Amis et jams par code, entre utilisateurs d'Unisson") {
            cx.prefer(|preferences| preferences.codes = !codes);
        }
        if !codes {
            return;
        }
        ui.add_space(10.0);
        ui.label(RichText::new("Serveur d'amis").font(strong(14.0)));
        bar(ui, |ui| {
            let (_, entered) = text_field(ui, &mut self.server, "Serveur d'amis", "https://amis.exemple.fr", FIELD);
            if button(ui, "Enregistrer", Tone::Main).clicked() || entered {
                cx.send(Command::SetServer(self.server.clone()));
            }
        });
        wrapped_hint(
            ui,
            "À la première connexion, le serveur vérifie ton compte auprès de Spotify avec ton jeton, puis l'oublie. N'indique qu'un serveur de confiance.",
        );
    }

    fn account(ui: &mut Ui, cx: &mut Cx) {
        let social = &cx.state.social;
        if checkbox(ui, social.sharing, "Montrer à mes amis ce que j'écoute") {
            cx.social(ClientMessage::SetSharing { enabled: !social.sharing });
        }
        bar(ui, |ui| {
            ui.label("Ton code d'ami :");
            if code(ui, &social.friend_code, "Copier ton code d'ami").clicked() {
                cx.copy(ui.ctx(), &social.friend_code, "Ton code est copié. Envoie-le à un ami.");
            }
            if button(ui, "Changer de code", Tone::Quiet).clicked() {
                cx.social(ClientMessage::RenewFriendCode);
            }
        });
        wrapped_hint(ui, "Changer de code n'enlève aucun ami. L'ancien ne marche plus.");
        ui.add_space(8.0);
        if button(ui, "Supprimer mon compte d'amis", Tone::Danger).clicked() {
            cx.open(Dialog::Confirm {
                title: "Supprimer ton compte d'amis ?".to_owned(),
                text: "Tes amis, tes messages et ton activité sont effacés du serveur, pour toi et pour tes amis. Ton compte Spotify n'est pas touché.",
                action: "Supprimer",
                command: Box::new(Command::Social(ClientMessage::DeleteAccount)),
            });
        }
    }
}

fn account(ui: &mut Ui, cx: &mut Cx, lines: &Lines) {
    lines.heading(ui, "Compte");
    let name = cx.shelf.me().map(|me| me.name.clone()).unwrap_or_default();
    if cx.state.session.outdated {
        let detail = "Reconnecte-toi une fois pour reprendre tes podcasts où tu t'es arrêté et changer l'image de tes playlists.";
        if lines.action(ui, "Autorisation à renouveler", detail, "Autoriser", Tone::Main) {
            cx.send(Command::Login);
        }
    }
    if lines.action(ui, "Profil", &name, "Voir", Tone::Quiet) {
        cx.go(Route::Profile);
    }
    if lines.action(ui, "Abonnement et mot de passe", "Sur le site de Spotify.", "Ouvrir", Tone::Quiet) {
        ui.ctx().open_url(OpenUrl::new_tab("https://www.spotify.com/account/overview/"));
    }
    if lines.action(ui, "Se déconnecter", "Ta bibliothèque reste chez Spotify.", "Se déconnecter", Tone::Quiet) {
        cx.send(Command::Logout);
    }
}

fn playing(ui: &mut Ui, cx: &mut Cx, lines: &Lines) {
    let now = cx.state.session.preferences.clone();
    lines.heading(ui, "Lecture");
    lines.switch(
        ui,
        "Lecture automatique",
        "Quand ta musique s'arrête, des titres du même genre prennent la suite.",
        now.autoplay,
        || cx.prefer(|preferences| preferences.autoplay = !now.autoplay),
    );
    lines.switch(
        ui,
        "Lecture aléatoire intelligente",
        "Un second clic sur le bouton aléatoire glisse des suggestions dans ta playlist.",
        now.smart_shuffle,
        || cx.prefer(|preferences| preferences.smart_shuffle = !now.smart_shuffle),
    );
    lines.switch(ui, "Autoriser les titres explicites", "Éteint, ils sont grisés et sautés.", !now.hide_explicit, || {
        cx.prefer(|preferences| preferences.hide_explicit = !now.hide_explicit)
    });
    lines.switch(
        ui,
        "Afficher le temps restant",
        "À la place de la durée du titre. Un clic dessus change aussi.",
        now.remaining_time,
        || cx.prefer(|preferences| preferences.remaining_time = !now.remaining_time),
    );
    lines.switch(
        ui,
        "Montrer « Lecture en cours » au lancement d'un titre",
        "Le panneau de droite s'ouvre avec la pochette et les crédits.",
        now.panel_on_play,
        || cx.prefer(|preferences| preferences.panel_on_play = !now.panel_on_play),
    );
    lines.switch(
        ui,
        "Canvas",
        "La courte vidéo de certains titres remplace la pochette. Il faut la connexion des Jams.",
        now.canvas,
        || cx.prefer(|preferences| preferences.canvas = !now.canvas),
    );
    for hidden in &now.hidden {
        let what =
            if hidden.uri.contains(":artist:") { "Artiste que tu ne veux plus entendre." } else { "Titre que tu ne veux plus entendre." };
        if lines.action(ui, &hidden.name, what, "Rejouer", Tone::Quiet) {
            cx.prefer(|preferences| preferences.toggle_hidden(&hidden.uri, &hidden.name));
        }
    }
    lines.switch(ui, "Voix du DJ", "Elle présente les titres qu'il choisit, par-dessus la musique.", now.dj_voice, || {
        cx.prefer(|preferences| preferences.dj_voice = !now.dj_voice);
    });
}

fn display(ui: &mut Ui, cx: &mut Cx, lines: &Lines) {
    let now = cx.state.session.preferences.clone();
    lines.heading(ui, "Affichage");
    lines.line(ui, "Couleur d'accent", "« Pochette » suit le titre en cours.", |ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        for (accent, name) in ACCENTS.into_iter().rev() {
            if swatch(ui, accent, name, now.accent == accent) {
                cx.prefer(|preferences| preferences.accent = accent);
            }
        }
    });
    lines.switch(ui, "Ambiance", "La fenêtre prend la couleur de la pochette en cours.", now.ambience, || {
        cx.prefer(|preferences| preferences.ambience = !now.ambience)
    });
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let zoom = (now.zoom * 100.0).round() as u16;
    lines.choice(ui, "Taille de l'interface", "Aussi avec Ctrl + plus ou moins.", zoom, &ZOOMS, |zoom| {
        cx.prefer(|preferences| preferences.zoom = f32::from(zoom) / 100.0);
    });
    lines.switch(ui, "Réduire les animations", "Moins de mouvement, les changements sont immédiats.", now.reduced_motion, || {
        cx.prefer(|preferences| preferences.reduced_motion = !now.reduced_motion)
    });
    lines.switch(ui, "Listes de titres compactes", "Une ligne par titre, sans pochette.", now.compact_tracks, || {
        cx.prefer(|preferences| preferences.compact_tracks = !now.compact_tracks)
    });
}

/// Pastille de couleur. Vrai si elle vient d'être choisie.
fn swatch(ui: &mut Ui, accent: Accent, name: &str, on: bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::Button, true, on, name));
    let center = rect.center();
    if accent == Accent::Cover {
        // Un disque : cette couleur change avec la musique.
        ui.painter().circle_filled(center, 11.0, LINE);
        ui.painter().circle_filled(center, 4.0, music());
    } else {
        ui.painter().circle_filled(center, 11.0, accent_color(accent, None));
    }
    if on || response.hovered() {
        ui.painter().circle_stroke(center, 14.5, Stroke::new(2.0, if on { TEXT } else { SOFT }));
    }
    widgets::focus_ring(ui, &response, rect, 16);
    response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(name).clicked()
}

fn library(ui: &mut Ui, cx: &mut Cx, lines: &Lines) {
    let now = cx.state.session.preferences.clone();
    lines.heading(ui, "Bibliothèque");
    let views = [(LibraryView::Compact, "Liste compacte"), (LibraryView::List, "Liste"), (LibraryView::Grid, "Grille")];
    lines.choice(ui, "Présentation", "Celle de la colonne de gauche.", now.library_view, &views, |view| {
        cx.prefer(|preferences| preferences.library_view = view);
    });
    let sorts = [
        (LibrarySort::Played, "Écoutés récemment"),
        (LibrarySort::Added, "Ajoutés récemment"),
        (LibrarySort::Name, "Ordre alphabétique"),
        (LibrarySort::Creator, "Par créateur"),
    ];
    lines.choice(ui, "Tri", "", now.library_sort, &sorts, |sort| cx.prefer(|preferences| preferences.library_sort = sort));
}

fn listening(ui: &mut Ui, cx: &mut Cx, lines: &Lines) {
    let now = cx.state.session.preferences.clone();
    lines.heading(ui, "Suggestions, historique et partage");
    lines.switch(
        ui,
        "Session privée",
        "Ce que tu écoutes ne va ni dans ton historique, ni sur Discord, ni chez tes amis par code. Elle s'arrête quand tu fermes Unisson.",
        now.private,
        || cx.prefer(|preferences| preferences.private = !now.private),
    );
    lines.switch(
        ui,
        "Suggestions libres",
        "Tendances, artistes proches et présentations viennent de bases publiques. Elles ne reçoivent que des noms d'artistes et de titres, jamais ton compte.",
        now.discover,
        || cx.prefer(|preferences| preferences.discover = !now.discover),
    );
    lines.switch(
        ui,
        "Garder mon historique d'écoute",
        "Sur ton ordinateur seulement. Il sert à l'historique et aux statistiques.",
        now.keep_listens,
        || cx.prefer(|preferences| preferences.keep_listens = !now.keep_listens),
    );
    lines.switch(
        ui,
        "Afficher ma musique sur Discord",
        "Le titre en cours apparaît sur ton profil. Éteins-le si Discord affiche déjà Spotify, pour ne pas l'avoir en double.",
        now.discord,
        || cx.prefer(|preferences| preferences.discord = !now.discord),
    );
    let kept = count(cx.core.listens().len(), "écoute");
    if lines.action(ui, "Effacer l'historique", &format!("{kept} pour l'instant."), "Effacer", Tone::Danger) {
        cx.open(Dialog::Confirm {
            title: "Effacer ton historique ?".to_owned(),
            text: "Les écoutes gardées par Unisson et tes statistiques sont effacées de cet ordinateur. Spotify garde les siennes.",
            action: "Effacer",
            command: Box::new(Command::ForgetListens),
        });
    }
    if !now.searches.is_empty() && lines.action(ui, "Recherches récentes", &count(now.searches.len(), "recherche"), "Oublier", Tone::Quiet)
    {
        cx.prefer(|preferences| preferences.searches.clear());
    }
}

fn application(ui: &mut Ui, cx: &mut Cx, lines: &Lines) {
    let now = cx.state.session.preferences.clone();
    lines.heading(ui, "Application");
    let pages = [(StartPage::Home, "Accueil"), (StartPage::Library, "Bibliothèque"), (StartPage::Liked, "Titres likés")];
    lines.choice(ui, "Page d'ouverture", "", now.start_page, &pages, |page| cx.prefer(|preferences| preferences.start_page = page));
    #[cfg(windows)]
    {
        let starts = unisson_windows::autostart::enabled();
        lines.switch(ui, "Lancer Unisson au démarrage de Windows", "", starts, || {
            if !unisson_windows::autostart::set(!starts) {
                cx.send(Command::Notify("Windows a refusé ce réglage.".to_owned()));
            }
        });
    }
    lines.switch(ui, "Ouvrir la fenêtre réduite", "Unisson démarre près de l'horloge, sans fenêtre.", now.start_minimized, || {
        cx.prefer(|preferences| preferences.start_minimized = !now.start_minimized)
    });
    lines.switch(
        ui,
        "Fermer la fenêtre la réduit",
        "La musique continue, et l'icône près de l'horloge la rouvre.",
        now.close_minimizes,
        || cx.prefer(|preferences| preferences.close_minimizes = !now.close_minimizes),
    );
    lines.switch(
        ui,
        "Prévenir des nouvelles sorties",
        "Une fois par jour, Unisson regarde si tes artistes ont sorti quelque chose. La cloche le signale.",
        now.announce_releases,
        || cx.prefer(|preferences| preferences.announce_releases = !now.announce_releases),
    );
    if lines.action(ui, "Raccourcis clavier", "Tous ceux de Spotify, et quelques autres.", "Voir", Tone::Quiet) {
        cx.open(Dialog::Shortcuts);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn propose_les_memes_tailles_que_le_clavier() {
        assert_eq!(super::ZOOMS.map(|(size, _)| f32::from(size) / 100.0), crate::app::ZOOMS);
    }
}
