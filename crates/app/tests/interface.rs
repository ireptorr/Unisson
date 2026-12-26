//! L'interface entière, conduite comme par un utilisateur : on trouve les éléments par leur
//! nom, celui que lit aussi un lecteur d'écran.
//!
//! Avec `UNISSON_CAPTURES=dossier`, chaque étape est aussi enregistrée en image.
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{Key, Modifiers, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use testkit::{JAM_LINK, Person, World, uri};
use unisson_app::App;
use unisson_core::model::Track;
use unisson_core::protocol::{ClientMessage, JamAction, MessageBody};
use unisson_core::{Command, Core, SpotifyJamAsk, State};

struct Window {
    harness: Harness<'static, App>,
    captures: Option<PathBuf>,
}

impl Window {
    fn open(core: Core) -> Self {
        let captures = std::env::var_os("UNISSON_CAPTURES").map(PathBuf::from);
        let mut builder = Harness::builder().with_size(vec2(1280.0, 800.0)).with_step_dt(1.0 / 30.0);
        if captures.is_some() {
            builder = builder.wgpu();
        }
        let harness = builder.build_eframe(|creation| App::new(&creation.egui_ctx, core));
        Self { harness, captures }
    }

    fn state(&self) -> Arc<State> {
        self.harness.state().core().state()
    }

    /// Laisse vivre l'interface jusqu'à ce que `ready` soit vrai.
    #[track_caller]
    fn until(&mut self, what: &str, ready: impl Fn(&Self) -> bool) {
        let end = Instant::now() + Duration::from_secs(12);
        loop {
            self.harness.step();
            if ready(self) {
                return;
            }
            if Instant::now() > end {
                self.capture("echec");
                panic!("jamais arrivé : {what}");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[track_caller]
    fn see(&mut self, label: &str) {
        self.until(label, |window| window.harness.query_all_by_label(label).next().is_some());
    }

    #[track_caller]
    fn click(&mut self, label: &str) {
        self.see(label);
        self.harness.get_all_by_label(label).last().unwrap().click();
        self.settle();
    }

    /// Le temps que les animations finissent.
    fn settle(&mut self) {
        for _ in 0..14 {
            self.harness.step();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn write(&mut self, label: &str, text: &str) {
        self.see(label);
        self.harness.get_all_by_label(label).last().unwrap().focus();
        self.harness.step();
        self.harness.get_all_by_label(label).last().unwrap().type_text(text);
        self.settle();
    }

    fn capture(&mut self, name: &str) {
        let Some(folder) = self.captures.clone() else { return };
        // Les images arrivent quelques instants après la page.
        for _ in 0..25 {
            self.harness.step();
            std::thread::sleep(Duration::from_millis(8));
        }
        std::fs::create_dir_all(&folder).unwrap();
        self.harness.render().unwrap().save(folder.join(format!("{name}.png"))).unwrap();
    }
}

fn liked(person: &Person) -> Vec<Track> {
    let page = person.core.fetch(|api| async move { api.liked(0).await });
    loop {
        if let Some(page) = page.get() {
            return page.unwrap().items.clone();
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn say(from: &Person, to: &str, text: &str) {
    from.social(ClientMessage::SendMessage { to: to.into(), body: MessageBody::Text { text: text.into() } });
}

#[test]
fn accueille_un_nouveau_venu() {
    let world = World::new();
    let nina = world.stranger("nina");
    let mut window = Window::open(nina.core);
    window.see("Continuer");
    window.capture("01-accueil");
    window.write("Client ID Spotify", "0123456789abcdef0123456789abcdef");
    window.click("Continuer");
    window.click("Se connecter avec Spotify");
    window.see("Rien ne s'ouvre ? Copier le lien");
    window.capture("02-connexion");
}

#[test]
fn parcourt_la_bibliotheque_et_lit() {
    let world = World::new();
    let lea = world.person("lea");
    let player = lea.player.clone();
    let mut window = Window::open(lea.core);
    window.see("Écouté récemment");
    window.capture("10-page-accueil");

    window.click("Bibliothèque");
    window.see("Route de nuit");
    window.capture("11-bibliotheque");
    window.click("Route de nuit");
    window.click("Lire Verre et sel");
    window.until("lecture", |window| window.state().player.is_current(&uri(2)));
    assert_eq!(player.sound().unwrap().0, uri(2));
    window.see("Pause");
    window.capture("12-playlist");

    window.click("Options pour Verre et sel");
    window.see("Ajouter à une playlist");
    window.capture("13-menu");
    window.click("Ajouter à une playlist");
    window.see("Pour cuisiner");
    window.capture("14-choix-playlist");
    window.click("Pour cuisiner");
    window.until("ajout confirmé", |window| window.state().notices.iter().any(|notice| notice.text.contains("Pour cuisiner")));
    assert!(world.spotify.calls().iter().any(|call| call.starts_with("lea POST playlists/") && call.ends_with("/items")));

    window.click("Page précédente");
    window.see("Pour cuisiner");
    window.click("Titres likés");
    window.see("Lire Nuit blanche");
    window.capture("15-likes");

    window.harness.key_press_modifiers(Modifiers::COMMAND, Key::K);
    window.settle();
    window.write("Rechercher", "marée");
    window.see("Lise Aubin");
    window.capture("16-recherche");

    window.click("Paroles");
    window.see("Et nous on marche au bord");
    window.capture("17-paroles");
    window.click("À suivre");
    window.see("Lire Marée haute");

    // La barre d'espace commande la lecture tant qu'on n'écrit pas.
    window.harness.key_press(Key::Space);
    window.until("pause", |window| window.state().player.paused);

    // Rien ne bouge : l'interface dort au lieu de redessiner en boucle.
    std::thread::sleep(Duration::from_secs(5));
    window.settle();
    let wait = window.harness.output().viewport_output.values().map(|viewport| viewport.repaint_delay).min();
    assert!(wait >= Some(Duration::from_secs(1)), "nouvelle image demandée dans {wait:?}");
}

/// Mesure à lancer en version optimisée : `cargo test --release -p unisson -- --ignored --nocapture`.
#[test]
#[ignore = "mesure, pas vérification"]
fn mesure_le_defilement() {
    let world = World::new();
    let lea = world.person("lea");
    let mut window = Window::open(lea.core);
    window.click("Bibliothèque");
    window.click("Titres likés");
    window.see("Lire Nuit blanche");
    window.harness.hover_at(eframe::egui::pos2(640.0, 500.0));
    let mut times: Vec<Duration> = (0..600)
        .map(|frame| {
            let delta = vec2(0.0, if frame % 200 < 100 { -60.0 } else { 60.0 });
            window.harness.event(eframe::egui::Event::MouseWheel {
                unit: eframe::egui::MouseWheelUnit::Point,
                delta,
                phase: eframe::egui::TouchPhase::Move,
                source: eframe::egui::MouseWheelSource::Wheel,
                modifiers: Modifiers::NONE,
            });
            let start = Instant::now();
            window.harness.step();
            start.elapsed()
        })
        .collect();
    times.sort();
    println!("calcul d'une image pendant un défilement : médiane {:?}, 99e centile {:?}", times[300], times[594]);
}

#[test]
fn vit_avec_ses_amis() {
    let world = World::new();
    let (lea, tom, oda) = (world.person("lea"), world.person("tom"), world.person("oda"));
    world.befriend(&lea, &tom);
    let titles = liked(&tom);
    let lea_id = lea.id();
    tom.core.send(Command::Play { tracks: titles.as_slice().into(), start: 5, context: None });
    let code = lea.core.state().social.friend_code.clone();
    oda.social(ClientMessage::AddFriend { code });
    lea.wait("demande", |state| !state.social.incoming.is_empty() && state.social.friends[0].activity.is_some());

    let mut window = Window::open(lea.core);
    window.see("Écrire à tom");
    window.see("Écouté récemment");
    window.capture("20-demande");
    window.click("Accepter oda");
    window.see("Écrire à oda");

    say(&tom, &lea_id, "T'as écouté le dernier Marius K ?");
    tom.core.send(Command::ShareTrack { friend: lea_id.clone(), track: titles[5].clone() });
    window.see("Écrire à tom, 2 non lus");
    window.capture("21-non-lus");
    window.click("Écrire à tom, 2 non lus");
    window.write("Ton message", "Oui ! La dernière piste surtout, celle qui monte pendant trois minutes sans jamais retomber.");
    window.capture("21b-brouillon");
    window.harness.key_press(Key::Enter);
    window.settle();
    tom.wait("réponse", |state| state.social.conversations[&lea_id].last.from == lea_id);
    window.until("tout lu", |window| window.state().social.unread() == 0);
    window.capture("22-conversation");

    // Un jam à trois, avec une file.
    window.click("Jam");
    window.see("Rejoindre");
    window.capture("23-jam-vide");
    window.click("Lancer un jam");
    window.click("Inviter un ami");
    window.see("Inviter au jam");
    window.capture("24-inviter");
    window.harness.key_press(Key::Escape);
    window.settle();
    let code = window.state().social.jam.as_ref().unwrap().code.clone();
    for person in [&tom, &oda] {
        person.social(ClientMessage::JoinJam { code: code.clone() });
        person.wait("dans le jam", |state| state.social.jam.is_some());
    }
    tom.core.send(Command::Enqueue(titles[7].clone()));
    for number in [8, 9, 10] {
        oda.core.send(Command::Enqueue(titles[number].clone()));
    }
    window.until("file", |window| window.state().social.jam.as_ref().is_some_and(|jam| jam.queue.len() == 3 && jam.members.len() == 3));
    window.see("Exclure tom");
    window.capture("25-jam");
    tom.core.send(Command::Jam(JamAction::Pause));
    tom.wait("refus", |state| state.notices.iter().any(|notice| notice.text.contains("Seul l'hôte")));
    window.click("Tout le monde contrôle la lecture");
    tom.wait("droits donnés", |state| state.social.may_control());

    window.click("Réglages");
    window.see("Supprimer mon compte d'amis");
    window.capture("26-reglages");
    window.click("Supprimer mon compte d'amis");
    window.see("Annuler");
    window.capture("27-confirmation");
    window.click("Annuler");
    assert!(window.state().social.me.is_some());

    // La plus petite fenêtre permise.
    window.harness.set_size(vec2(940.0, 600.0));
    window.click("Accueil");
    window.see("Écouté récemment");
    window.capture("28-petite-fenetre");
}

#[test]
fn rejoint_un_jam_de_l_appli_spotify() {
    let world = World::new();
    let (lea, nina) = (world.person("lea"), world.person("nina"));

    let mut window = Window::open(nina.core);
    // Assez haute pour que toute la page des réglages soit visible.
    window.harness.set_size(vec2(1280.0, 1100.0));
    window.click("Réglages");
    window.see("J'accepte le risque, activer");
    window.capture("30-jam-spotify-reglages");
    window.click("J'accepte le risque, activer");
    window.see("Désactiver et oublier la connexion");
    window.click("Jam");
    window.see("Se connecter pour les Jams");
    window.capture("31-jam-spotify-connexion");

    lea.core.send(Command::AllowSpotifyJams(true));
    lea.core.send(Command::SpotifyJam(SpotifyJamAsk::Login));
    world.approve_jams(&lea);
    world.spotify.start_jam("tom");
    let mut window = Window::open(lea.core);
    window.click("Jam");
    window.write("Lien du Jam Spotify", JAM_LINK);
    window.capture("32-jam-spotify-lien");
    window.click("Rejoindre ce Jam");
    window.see("Quitter le Jam Spotify");
    window.capture("33-jam-spotify");
    window.click("Écouter dans Unisson");
    window.until("lecture amenée ici", |_| world.spotify.calls().iter().any(|call| call == "lea PUT me/player"));
    window.click("Quitter le Jam Spotify");
    window.see("Lien du Jam Spotify");
}
