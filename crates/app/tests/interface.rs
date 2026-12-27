//! L'interface entière, conduite comme par un utilisateur : on trouve les éléments par leur
//! nom, celui que lit aussi un lecteur d'écran.
//!
//! Avec `UNISSON_CAPTURES=dossier`, chaque étape est aussi enregistrée en image.
#![allow(clippy::unwrap_used)]

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{Context, Event, Key, Modifiers, MouseWheelSource, MouseWheelUnit, PointerButton, TouchPhase, Vec2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use testkit::{BLEND_LINK, JAM_LINK, Person, Publisher, World, package, uri, wav};
use unisson_app::App;
use unisson_core::model::Track;
use unisson_core::protocol::{ClientMessage, JamAction, MessageBody};
use unisson_core::spotify_jam::wire;
use unisson_core::{Command, Core, LinkStatus, LocalFiles, Preferences, SpotifyJamAsk, State};
use unisson_windows::zones::{Hit, Zones};

struct Window {
    harness: Harness<'static, App>,
    captures: Option<PathBuf>,
}

impl Window {
    fn open(core: Core) -> Self {
        Self::build(|ctx| App::new(ctx, core))
    }

    fn build(app: impl FnOnce(&Context) -> App) -> Self {
        let captures = std::env::var_os("UNISSON_CAPTURES").map(PathBuf::from);
        let mut builder = Harness::builder().with_size(vec2(1280.0, 800.0)).with_step_dt(1.0 / 30.0);
        if captures.is_some() {
            builder = builder.wgpu();
        }
        let harness = builder.build_eframe(|creation| app(&creation.egui_ctx));
        Self { harness, captures }
    }

    /// Avec la barre de titre d'Unisson, comme sous Windows. Rend aussi ce que Windows en apprend.
    fn framed(core: Core) -> (Self, Rc<RefCell<Zones>>) {
        let zones = Rc::new(RefCell::new(Zones::default()));
        let told = Rc::clone(&zones);
        (Self::build(move |ctx| App::new(ctx, core).framed(move |zones| drop(told.replace(zones)))), zones)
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
                self.capture(&format!("echec-{}", std::thread::current().name().unwrap_or("?")));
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
        // Le même nom peut aussi se trouver plus bas dans une page : l'utilisateur clique ce qu'il voit.
        let screen = self.harness.ctx.content_rect();
        let found: Vec<_> = self.harness.get_all_by_label(label).collect();
        found.iter().rev().find(|node| screen.contains(node.rect().center())).or(found.last()).unwrap().click();
        self.settle();
    }

    /// Le temps que les animations finissent.
    fn menu(&mut self, label: &str) {
        self.see(label);
        // Le même nom peut aussi se trouver plus bas dans une page : l'utilisateur clique ce qu'il voit.
        let screen = self.harness.ctx.content_rect();
        let found: Vec<_> = self.harness.get_all_by_label(label).collect();
        found.iter().rev().find(|node| screen.contains(node.rect().center())).or(found.last()).unwrap().click_secondary();
        self.settle();
    }

    /// Le temps que les animations finissent.
    fn settle(&mut self) {
        for _ in 0..14 {
            self.harness.step();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Choisit un autre filtre de la bibliothèque, au bout de leur rangée.
    fn choose_shelf(&mut self, label: &str) {
        self.click("Tout afficher");
        let filters = self.harness.get_by_label("Albums").rect().center();
        self.harness.hover_at(filters);
        self.wheel(vec2(-400.0, 0.0));
        self.settle();
        self.click(label);
    }

    /// Fait défiler la page du milieu.
    fn scroll(&mut self, down: f32) {
        let center = self.harness.ctx.content_rect().center();
        self.harness.hover_at(center);
        self.harness.step();
        self.wheel(vec2(0.0, -down));
        self.settle();
    }

    fn wheel(&self, delta: Vec2) {
        let (unit, phase, source) = (MouseWheelUnit::Point, TouchPhase::Move, MouseWheelSource::Wheel);
        self.harness.event(Event::MouseWheel { unit, delta, phase, source, modifiers: Modifiers::NONE });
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
fn propose_de_redemarrer_sur_la_nouvelle_version() {
    let (world, github) = (World::new(), Publisher::new());
    let program = std::env::temp_dir().join(format!("unisson-redemarre-{}.exe", std::process::id()));
    github.publish("9.0.0", package(&[("unisson.exe", b"pas un vrai programme")]));
    let lea = world.install("lea", Some(github.updates(&program, "0.3.0")));
    world.log_in(&lea);
    let mut window = Window::open(lea.core);
    window.see("Unisson 9.0.0 est installé. Il s'ouvrira au prochain lancement.");
    window.click("Compte");
    window.click("Réglages");
    window.see("Redémarrer maintenant");
    window.capture("mise-a-jour");
    window.click("Redémarrer");
    window.see("Ferme Unisson et rouvre-le pour changer de version.");
    std::fs::remove_file(program).unwrap();
}

#[test]
fn parcourt_la_bibliotheque_et_lit() {
    let world = World::new();
    let lea = world.person("lea");
    let player = lea.player.clone();
    let mut window = Window::open(lea.core);
    window.see("Écouté récemment");
    window.capture("10-page-accueil");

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
    // La playlist du faux Spotify contient déjà ce titre : Unisson le dit avant d'ajouter.
    window.click("Ajouter quand même");
    window.until("ajout confirmé", |window| window.state().notices.iter().any(|notice| notice.text.contains("Pour cuisiner")));
    assert!(world.spotify.calls().iter().any(|call| call.starts_with("lea POST playlists/") && call.ends_with("/items")));

    window.click("Page précédente");
    window.see("Pour cuisiner");
    window.click("Titres likés");
    window.see("Lire Nuit blanche");
    window.capture("15-likes");
    // Un cœur retiré sort le titre de la liste ; la suite vient bien des titres likés, au-delà de ceux déjà chargés.
    window.click("Ne plus liker Nuit blanche");
    window.until("136 titres", |window| window.harness.query_by_label("lea · 136 titres").is_some());
    window.click("Lire Marée haute");
    window.until("lecture des titres likés", |window| window.state().player.context.as_deref() == Some(unisson_core::LIKED));
    assert_eq!(player.sound().unwrap().0, uri(3));

    window.harness.key_press_modifiers(Modifiers::COMMAND, Key::L);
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

#[test]
fn explore_le_catalogue() {
    let world = World::new();
    let lea = world.person("lea");
    let mut window = Window::open(lea.core);
    window.see("Reprendre l'écoute");

    window.click("Artistes");
    window.click("Lise Aubin");
    window.see("Titres populaires");
    window.see("Rives");
    window.capture("30-artiste");
    window.scroll(400.0);
    window.click("Singles et EP");
    window.see("Plein sud");
    window.scroll(-2000.0);
    window.click("Suivre");
    window.see("Ne plus suivre");
    window.capture("31-artiste-suivi");
    window.scroll(400.0);
    window.click("Plein sud");
    window.see("Plus de Marius K");
    window.capture("32-album");

    window.choose_shelf("Podcasts");
    window.click("Face B");
    window.see("Épisodes");
    window.capture("33-podcast");
    window.scroll(300.0);
    window.see("Lire 28. Une voix au téléphone");
    window.click("Lire 30. Le studio sous la gare");
    window.until("épisode lancé", |window| window.state().player.track.as_ref().is_some_and(|track| track.is_episode()));
    window.click("Vitesse de lecture : 1×");
    window.click("1,5×");
    window.until("plus vite", |window| window.state().player.podcast_speed == 1.5);
    window.click("Avancer de 15 secondes : +15");
    window.capture("33-podcast-lecture");
    window.choose_shelf("Livres audio");
    window.click("L'été des phares");
    window.see("Chapitres");
    window.capture("34-livre");

    window.click("Accueil");
    window.click("Tes plus écoutés");
    window.see("6 mois");
    window.capture("35-plus-ecoutes");
    window.click("Page précédente");
    window.click("Nouveautés de tes artistes");
    window.see("Cartes postales");
    window.capture("36-nouveautes");
    window.click("Page précédente");
    window.click("Épisodes gardés");
    window.capture("37-episodes");
    window.click("Bibliothèque");
    window.see("Ta bibliothèque");
    window.capture("38-bibliotheque");

    window.harness.key_press_modifiers(Modifiers::COMMAND, Key::L);
    window.see("Explorer par genre");
    window.capture("39-genres");
    window.write("Rechercher", "lise aubin");
    window.see("Meilleur résultat");
    window.see("Tout voir : Titres");
    window.capture("40-meilleur-resultat");
    window.click("Tout voir : Titres");
    // La suite se charge en défilant.
    window.wheel(vec2(0.0, -700.0));
    window.see("Lire Deux rues plus loin");
    window.capture("41-tous-les-titres");
}

#[test]
fn range_une_playlist_a_la_souris() {
    let world = World::new();
    let lea = world.person("lea");
    let mut window = Window::open(lea.core);
    window.click("Route de nuit");
    window.see("Lire Nuit blanche");
    let at = |window: &Window, label: &str| window.harness.get_all_by_label(label).last().unwrap().rect().center();
    // Le milieu d'une ligne la choisit, sans rien lancer.
    let middle = vec2(250.0, 0.0);
    let press = |window: &mut Window, label: &str, modifiers: Modifiers| {
        let pos = at(window, label) + middle;
        for pressed in [true, false] {
            window.harness.event(Event::PointerMoved(pos));
            window.harness.event_modifiers(Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers }, modifiers);
            window.harness.step();
        }
        window.settle();
    };
    press(&mut window, "Lire Le quai", Modifiers::NONE);
    press(&mut window, "Lire Marée haute", Modifiers::SHIFT);
    window.capture("50-selection");

    // Les trois titres choisis passent en tête.
    let (from, to) = (at(&window, "Lire Verre et sel") + middle, at(&window, "Lire Nuit blanche") + middle - vec2(0.0, 24.0));
    window.harness.drag_at(from);
    window.harness.step();
    for step in 1_u8..=5 {
        window.harness.hover_at(from + (to - from) * (f32::from(step) / 5.0));
        window.harness.step();
    }
    window.capture("51-deplacement");
    window.harness.drop_at(to);
    window.settle();
    window.until("ordre changé", |_| world.spotify.playlist(0)[..5] == [uri(1), uri(2), uri(3), uri(0), uri(4)]);

    // Déposés sur une autre playlist, ils s'y ajoutent.
    let (from, to) = (at(&window, "Lire Nuit blanche") + middle, at(&window, "Matins lents"));
    window.harness.drag_at(from);
    window.harness.step();
    for step in 1_u8..=5 {
        window.harness.hover_at(from + (to - from) * (f32::from(step) / 5.0));
        window.harness.step();
    }
    window.capture("52-depot");
    window.harness.drop_at(to);
    window.click("Ajouter quand même");
    window.until("ajouté ailleurs", |_| world.spotify.playlist(2).last() == Some(&uri(0)));

    window.scroll(200.0);
    press(&mut window, "Lire Fenêtre ouverte", Modifiers::NONE);
    window.harness.key_press(Key::Delete);
    window.until("retiré", |_| !world.spotify.playlist(0).contains(&uri(4)));

    window.scroll(-2000.0);
    window.click("Trier par titre");
    window.capture("53-tri");
    window.click("Filtrer la liste");
    window.write("Filtrer la liste", "quai");
    window.capture("54-filtre");
    window.click("Modifier la playlist");
    window.see("Nom");
    window.capture("55-modifier");
    window.click("Annuler");
    window.click("Créer");
    window.click("Créer une playlist");
    window.write("Nom de la playlist", "Neuve");
    window.click("Créer");
    window.see("Cette playlist est vide");
    window.capture("56-neuve");
}

#[test]
fn occupe_tout_l_ecran_ou_un_coin() {
    let world = World::new();
    let lea = world.person("lea");
    let titles = liked(&lea);
    lea.core.send(Command::Play { tracks: titles.as_slice().into(), start: 6, context: None });
    let mut window = Window::open(lea.core);
    window.see("Pause");
    window.click("Lecture en cours");
    window.see("Suivre");
    window.capture("60-lecture-en-cours");
    window.click("À suivre");
    window.see("Lire Verre et sel");
    window.capture("61-file");
    window.click("Écoutés");
    window.capture("62-ecoutes");
    window.click("Appareils");
    window.see("Enceinte du salon");
    window.capture("63-appareils");
    window.click("Enceinte du salon");
    window.until("au salon", |window| window.state().devices.remote.is_some() && !window.state().player.paused);
    window.capture("64-au-salon");

    window.click("Plein écran");
    window.see("Quitter le plein écran");
    window.capture("65-plein-ecran");
    window.click("Paroles");
    window.see("Et nous on marche au bord");
    window.click("Minuteur de veille");
    window.capture("66-plein-ecran-paroles");
    window.click("30 minutes");
    window.until("minuteur", |window| window.state().sleep.is_some());
    window.harness.key_press(Key::Escape);
    window.see("Mini-lecteur");
    window.click("Mini-lecteur");
    window.harness.set_size(vec2(330.0, 430.0));
    window.see("Revenir à la grande fenêtre");
    window.capture("67-mini");
    window.harness.set_size(vec2(330.0, 130.0));
    window.capture("68-mini-bas");
    window.harness.set_size(vec2(1280.0, 800.0));
    window.click("Revenir à la grande fenêtre");
    window.harness.key_press_modifiers(Modifiers::COMMAND, Key::Slash);
    window.see("Raccourcis clavier");
    window.capture("69-raccourcis");
}

#[test]
fn porte_sa_propre_barre_de_titre() {
    let world = World::new();
    let lea = world.person("lea");
    let titles = liked(&lea);
    lea.core.send(Command::Play { tracks: titles.as_slice().into(), start: 6, context: None });
    let (mut window, zones) = Window::framed(lea.core);
    window.see("Pause");
    let at = |window: &Window, label: &str| {
        let center = window.harness.get_by_label(label).rect().center();
        zones.borrow().hit((center.x as i32, center.y as i32), (1280, 800), 8)
    };
    for label in ["Accueil", "Rechercher", "Compte", "Réduire la fenêtre", "Fermer Unisson"] {
        assert_eq!(at(&window, label), Hit::Inside, "{label}");
    }
    assert_eq!(at(&window, "Agrandir la fenêtre"), Hit::Maximize);
    let empty = |zones: &Zones| zones.hit((200, 32), (1280, 800), 8);
    assert_eq!(empty(&zones.borrow()), Hit::Handle);
    window.capture("70-barre-de-titre");
    let close = window.harness.get_by_label("Fermer Unisson").rect().center();
    window.harness.hover_at(close);
    window.settle();
    window.capture("71-barre-de-titre-survol");

    window.click("Compte");
    window.see("Se déconnecter");
    assert_eq!(empty(&zones.borrow()), Hit::Inside, "un clic à côté ferme le menu");
    window.harness.key_press(Key::Escape);
    window.settle();
    window.harness.key_press_modifiers(Modifiers::COMMAND, Key::Slash);
    window.see("Raccourcis clavier");
    window.settle();
    assert_eq!(empty(&zones.borrow()), Hit::Handle, "une boîte n'empêche pas de déplacer la fenêtre");
    window.capture("72-barre-de-titre-boite");
    window.harness.key_press(Key::Escape);
    window.settle();

    window.harness.set_size(vec2(940.0, 500.0));
    window.capture("73-barre-de-titre-etroite");
    window.click("Mini-lecteur");
    window.harness.set_size(vec2(330.0, 464.0));
    window.see("Revenir à la grande fenêtre");
    window.capture("74-barre-de-titre-mini");
    assert!(zones.borrow().maximize.is_none());
    assert_eq!(zones.borrow().hit((40, 16), (330, 464), 8), Hit::Handle);
    window.harness.set_size(vec2(330.0, 164.0));
    window.capture("75-barre-de-titre-mini-bas");
    window.click("Revenir à la grande fenêtre");
    window.harness.set_size(vec2(1280.0, 800.0));
    window.click("Plein écran");
    window.see("Quitter le plein écran");
    window.settle();
    assert_eq!(*zones.borrow(), Zones::default());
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
            window.wheel(delta);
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

    window.click("Compte");
    window.click("Réglages");
    window.see("Supprimer mon compte d'amis");
    window.capture("26-reglages");
    window.scroll(5000.0);
    window.capture("26-reglages-fin");
    window.click("Supprimer mon compte d'amis");
    window.see("Annuler");
    window.capture("27-confirmation");
    window.click("Annuler");
    assert!(window.state().social.me.is_some());

    // La plus petite fenêtre permise.
    window.harness.set_size(vec2(940.0, 500.0));
    window.click("Accueil");
    window.see("Écouté récemment");
    window.capture("28-petite-fenetre");
}

#[test]
fn regle_le_son_comme_dans_spotify() {
    let world = World::new();
    let lea = world.stranger("lea");
    world.log_in(&lea);
    let mut window = Window::open(lea.core);
    window.see("Compte");
    window.click("Compte");
    window.click("Réglages");
    window.write("Chercher un réglage", "égaliseur");
    window.click("Égaliseur");
    window.until("égaliseur allumé", |window| window.state().session.preferences.sound.equalizer);
    window.click("Préréglage de l'égaliseur : Neutre");
    window.click("Rock");
    window.until("préréglage", |window| window.state().session.preferences.sound.gains[0] == 4.5);
    // Au clavier, puis à la souris.
    window.harness.get_by_label("60 Hz").focus();
    window.harness.step();
    window.harness.key_press(Key::ArrowUp);
    window.until("plus fort", |window| window.state().session.preferences.sound.gains[0] == 5.5);
    let band = window.harness.get_by_label("15 kHz").rect();
    window.harness.drag_at(band.center());
    window.harness.step();
    window.harness.hover_at(band.center_bottom());
    window.harness.step();
    window.harness.drop_at(band.center_bottom());
    window.until("aigus coupés", |window| window.state().session.preferences.sound.gains[5] == -12.0);
    window.see("Préréglage de l'égaliseur : Personnalisé");
    window.capture("50-egaliseur");

    // La recherche effacée, toute la page revient.
    window.harness.get_all_by_label("Chercher un réglage").last().unwrap().focus();
    window.harness.step();
    window.harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
    window.harness.key_press(Key::Backspace);
    window.settle();
    window.click("Qualité audio : Automatique");
    window.click("Très élevée · 256 kbit/s");
    window.click("Même volume pour tous les titres");
    window.see("Niveau : Normal");
    window.capture("51-son");
    window.scroll(560.0);
    let middle = window.harness.get_by_label("Fondu enchaîné").rect().center();
    window.harness.drag_at(middle);
    window.harness.step();
    window.harness.drop_at(middle);
    window.until("fondu", |window| window.state().session.preferences.sound.crossfade == 6);
    window.click("Montrer « Lecture en cours » au lancement d'un titre");
    window.capture("51-son-suite");
    lea.player.sound_failure();
    window.scroll(-300.0);
    window.see("Indisponibles");
    window.capture("52-son-indisponible");
}

#[test]
fn rejoint_un_jam_de_l_appli_spotify() {
    let world = World::new();
    let (lea, nina) = (world.person("lea"), world.person("nina"));
    for person in [&lea, &nina] {
        person.core.send(Command::Prefer(Preferences::default()));
        person.wait("sans codes", |state| state.social.status == LinkStatus::Off);
    }

    let mut window = Window::open(nina.core);
    // Assez haute pour que toute la page soit visible.
    window.harness.set_size(vec2(1280.0, 1100.0));
    window.see("Activer mes amis Spotify");
    window.click("Jam");
    window.capture("30-jam-a-activer");
    window.click("J'accepte le risque, activer");
    window.see("Se connecter pour les Jams");
    window.capture("31-jam-connexion");

    lea.core.send(Command::AllowSpotifyJams(true));
    lea.core.send(Command::SpotifyJam(SpotifyJamAsk::Login));
    world.approve_jams(&lea);
    world.spotify.start_jam("tom");
    let mut window = Window::open(lea.core);
    window.see("Lire ce qu'écoute Malik");
    window.menu("Lire ce qu'écoute Malik");
    window.click("Voir son profil");
    window.see("Playlists publiques");
    window.see("Lire son dernier titre");
    window.capture("35-profil");
    window.click("Jam");
    window.write("Lien du Jam", JAM_LINK);
    window.capture("32-jam-lien");
    window.click("Rejoindre");
    window.see("Quitter le Jam");
    window.capture("33-jam");
    window.click("Écouter dans Unisson");
    window.until("lecture amenée ici", |_| world.spotify.calls().iter().any(|call| call == "lea PUT me/player"));
    window.click("Quitter le Jam");
    window.see("Lien du Jam");

    // Depuis un titre, le Jam part tout de suite.
    world.spotify.end_jam();
    window.click("Titres likés");
    window.click("Options pour Verre et sel");
    window.see("Lancer un Jam");
    window.capture("34-menu");
    window.click("Lancer un Jam");
    window.see("Copier le lien d'invitation");
    window.until("titre lancé", |window| window.state().player.is_current(&uri(2)));
    assert!(window.state().spotify_jam.room.as_ref().is_some_and(|room| room.host));
}

#[test]
fn ecrit_dans_la_messagerie_de_spotify() {
    let world = World::new();
    let phone = world.spotify.chats();
    let text = |text: &str| wire::Content { text: Some(wire::Id { value: text.into() }), ..Default::default() };
    let share = |uri: String| wire::Content { share: Some(wire::Id { value: uri }), ..Default::default() };
    phone.write("malik", "lea", text("Tu connais ce morceau ? Je l'écoute en boucle depuis hier soir."), false);
    phone.write("malik", "lea", share(uri(5)), false);
    phone.write("lea", "malik", text("Pas encore, je lance ça"), false);
    // La police des tests n'a pas d'emojis : sur un vrai PC, ils viennent de Windows.
    phone.react("lea", "malik", ":)");
    phone.write("malik", "lea", text("Tu me diras"), false);
    phone.write("oda", "lea", text("Salut, c'est Oda"), true);

    let lea = world.person("lea");
    lea.core.send(Command::Prefer(Preferences::default()));
    lea.core.send(Command::AllowSpotifyJams(true));
    lea.core.send(Command::SpotifyJam(SpotifyJamAsk::Login));
    world.approve_jams(&lea);
    let mut window = Window::open(lea.core);
    window.see("Messages de Malik, non lus");
    window.capture("36-messages");

    window.click("Messages de Malik, non lus");
    window.see("Lire Avant la pluie");
    let sent =
        window.state().spotify_jam.chat.as_ref().unwrap().messages.as_ref().unwrap().iter().map(|message| message.mine).collect::<Vec<_>>();
    assert_eq!(sent, [false, false, true, false], "du plus ancien au plus récent");
    window.write("Ton message", "Trop bien");
    window.capture("37-conversation-spotify");
    window.click("Envoyer");
    window.until("message parti", |_| phone.between("lea", "malik").last().is_some_and(|(_, text)| text == "Trop bien"));
    window.click("Retour aux amis");

    window.click("Messages de Oda, non lus");
    window.see("Accepter");
    window.capture("38-demande");
    window.click("Accepter");
    window.see("Ton message");
    window.click("Retour aux amis");

    // À quelqu'un à qui l'on n'a jamais écrit, puis un refus qui rend le texte.
    window.menu("Lire ce qu'écoute Zoé");
    window.click("Écrire");
    window.see("Dis bonjour à Zoé");
    window.write("Ton message", "hé");
    window.click("Envoyer");
    window.until("texte rendu", |window| window.state().spotify_jam.chat.as_ref().is_some_and(|chat| chat.unsent.is_some()));
    window.capture("39-refus");

    window.click("Titres likés");
    window.click("Options pour Verre et sel");
    window.click("Envoyer sur Spotify");
    window.capture("40-envoyer");
    window.click("Malik");
    window.until("titre parti", |_| phone.between("lea", "malik").last().is_some_and(|(_, sent)| *sent == uri(2)));
}

#[test]
fn visite_les_nouvelles_pages() {
    const GO: Modifiers = Modifiers { alt: true, shift: true, ..Modifiers::NONE };
    let world = World::new();
    write_listens(&world, "lea");
    let lea = world.person("lea");
    lea.core.send(Command::Prefer(Preferences::default()));
    lea.core.send(Command::AllowSpotifyJams(true));
    lea.core.send(Command::SpotifyJam(SpotifyJamAsk::Login));
    world.approve_jams(&lea);
    let mut window = Window::open(lea.core);
    window.see("Conçu pour toi");
    window.capture("70-accueil");
    window.scroll(700.0);
    window.capture("71-accueil-suite");
    window.scroll(900.0);
    window.capture("72-accueil-fin");
    let visits = [
        (Key::M, "Conçu pour toi", "73-mixes"),
        (Key::C, "Titres du moment", "74-tendances"),
        (Key::Num3, "Ta bibliothèque", "75-artistes"),
    ];
    for (key, seen, name) in visits {
        window.harness.key_press_modifiers(GO, key);
        window.see(seen);
        window.capture(name);
    }
    for (label, seen, name) in [
        ("Profil", "Tes artistes du mois", "76-profil"),
        ("Écoutés récemment", "Tous tes appareils", "77-historique"),
        ("Tes statistiques", "7 jours", "78-statistiques"),
    ] {
        window.click("Compte");
        window.click(label);
        window.see(seen);
        window.capture(name);
    }
    window.click("Parcourir");
    window.click("Rap français");
    window.see("Titres");
    window.capture("79-genre");
    window.harness.key_press_modifiers(Modifiers::COMMAND, Key::K);
    window.write("Aller à", "nuit");
    window.capture("80-palette");
    window.harness.key_press(Key::Escape);
    window.settle();

    // Un dossier, puis une playlist dedans, puis les autres affichages.
    window.click("Créer");
    window.click("Créer un dossier");
    window.write("Nom du dossier", "Soirées");
    window.click("Créer");
    window.see("Soirées");
    window.menu("Route de nuit");
    window.capture("81-menu-carte");
    window.click("Épingler");
    window.until("épinglée", |window| window.state().session.preferences.pins.len() == 1);
    window.menu("Matins lents");
    window.click("Ranger dans un dossier");
    window.click("Soirées");
    window.until("rangée", |window| window.state().session.preferences.folders[0].items.len() == 1);
    window.capture("82-dossier");
    for (view, name) in [("Grille", "83-grille"), ("Liste compacte", "84-compacte")] {
        window.click("Trier et afficher");
        window.click(view);
        window.capture(name);
    }
}

#[test]
fn montre_ce_que_spotify_dit_d_un_artiste() {
    let world = World::new();
    let lea = world.person("lea");
    lea.core.send(Command::Prefer(Preferences::default()));
    lea.core.send(Command::AllowSpotifyJams(true));
    lea.core.send(Command::SpotifyJam(SpotifyJamAsk::Login));
    world.approve_jams(&lea);
    let mut window = Window::open(lea.core);
    window.see("Conçu pour toi");
    window.click("Artistes");
    window.click("Lise Aubin");
    window.see("Les fans écoutent aussi");
    window.capture("90-artiste");
    window.scroll(5000.0);
    window.capture("91-artiste-fin");
    window.click("Tout afficher");
    window.click("Route de nuit");
    window.see("Lire Verre et sel");
    window.scroll(5000.0);
    window.scroll(5000.0);
    window.see("Titres recommandés");
    window.scroll(5000.0);
    window.capture("92-recommandations");
    window.scroll(-9000.0);

    // Deux titres choisis passent devant la suite de la playlist, et se retirent.
    window.click("Lire Verre et sel");
    window.click("Options pour Marée haute");
    window.click("Ajouter à la file");
    window.click("Options pour Le quai");
    window.click("Lire ensuite");
    window.until("file remplie", |window| window.state().plan.len() == 2);
    assert_eq!(window.state().plan[0].track.name, "Le quai");
    window.click("À suivre");
    window.see("Ajoutés à la file");
    window.capture("93-file");
    window.click("Tout enlever");
    window.until("file vidée", |window| window.state().plan.is_empty());
    window.click("Lecture en cours");
    window.see("Voir les paroles");
    window.capture("94-lecture");
    // Sous le titre du panneau : une vidéo peut repousser les paroles hors de l'écran.
    let panel = window.harness.get_by_label("Fermer le panneau").rect().center() + vec2(-60.0, 200.0);
    window.harness.hover_at(panel);
    window.wheel(vec2(0.0, -3000.0));
    window.see("Tous les crédits");
    window.capture("95-lecture-suite");
    window.click("Tous les crédits");
    window.see("Fermer");
    window.capture("96-credits");
}

/// Quelques semaines d'écoute, pour que les statistiques aient de quoi montrer.
/// Avec la connexion des Jams, que ces pages demandent.
fn inside(world: &World, name: &str) -> Person {
    let person = world.person(name);
    person.core.send(Command::Prefer(Preferences::default()));
    person.core.send(Command::AllowSpotifyJams(true));
    person.core.send(Command::SpotifyJam(SpotifyJamAsk::Login));
    world.approve_jams(&person);
    person
}

#[test]
fn cherche_un_concert() {
    let world = World::new();
    let mut window = Window::open(inside(&world, "lea").core);
    window.see("Conçu pour toi");
    window.click("Concerts");
    window.see("Près de chez toi");
    window.capture("100-concerts");
    window.scroll(900.0);
    window.capture("101-concerts-liste");
    window.scroll(3000.0);
    window.until("suite chargée", |window| window.harness.query_all_by_label_contains("Concert : ").count() > 4);
    window.scroll(-9000.0);
    window.click("Jazz");
    window.until("filtré", |window| window.harness.query_all_by_label("Près de chez toi").next().is_none());
    window.capture("102-concerts-genre");
    window.click("Tous les genres");
    window.click("Ville : Paris");
    window.write("Ville", "Lyon");
    window.see("Lyon, France");
    window.capture("103-ville");
    window.click("Lyon, France");
    window.see("Ville : Lyon, France");
    assert_eq!(window.state().session.preferences.concert_place.as_ref().unwrap().id, "2996944");

    window.click("Concert : Lise Aubin, Le Trianon · Paris");
    window.see("Billets sur Billets du port");
    window.click("Ça m'intéresse");
    window.see("Ça ne m'intéresse plus");
    window.capture("104-concert");
    window.scroll(600.0);
    window.capture("105-concert-suite");

    window.click("Artistes");
    window.click("Lise Aubin");
    window.see("En concert");
    window.scroll(1000.0);
    window.capture("106-artiste-concerts");
}

#[test]
fn melange_ses_gouts_avec_un_ami() {
    let world = World::new();
    let mut window = Window::open(inside(&world, "lea").core);
    window.see("Conçu pour toi");
    window.click("Blend");
    window.see("Oda + Léa");
    window.write("Lien du Blend", BLEND_LINK);
    window.click("Voir");
    window.see("Rejoindre");
    window.capture("110-blend");
    window.click("Créer une invitation");
    window.see("Copier le lien d'invitation");
    window.click("Rejoindre");
    window.see("Ce qui vous rapproche");
    window.capture("111-blend-page");
    window.click("Options de Tom + Léa");
    window.click("Renommer");
    window.write("Nom du Blend", " en été");
    window.capture("112-blend-renommer");
    window.click("Renommer");
    window.see("Options de Tom + Léa en été");
    window.click("Options de Tom + Léa en été");
    window.click("Quitter ce Blend");
    window.see("Quitter ce Blend ?");
    window.capture("113-blend-quitter");
    window.click("Quitter");
    window.until("de retour à la liste", |window| window.harness.query_all_by_label("Rejoindre un Blend").next().is_some());
    window.see("Oda + Léa");
    window.click("Oda + Léa");
    window.click("Options de Oda + Léa");
    window.click("Renommer");
    window.until("explication", |window| window.state().notices.iter().any(|notice| notice.text.contains("ton téléphone")));
}

#[test]
fn laisse_le_dj_choisir_et_montre_la_video() {
    let world = World::new();
    let mut window = Window::open(inside(&world, "lea").core);
    window.see("Conçu pour toi");
    window.click("DJ");
    window.see("Lancer le DJ");
    window.capture("120-dj");
    window.click("Lancer le DJ");
    window.see("Laisser le DJ choisir autre chose");
    window.until("premier titre", |window| window.state().player.is_current(&uri(5)));
    window.click("Lecture en cours");
    window.capture("121-dj-joue");
    window.click("Titre suivant");
    window.until("vidéo", |window| window.state().canvas.as_ref().is_some_and(|canvas| canvas.uri == uri(6) && !canvas.frames.is_empty()));
    window.capture("122-canvas");
    window.harness.key_press_modifiers(Modifiers::COMMAND, Key::K);
    window.write("Aller à", "plein écran");
    window.harness.key_press(Key::Enter);
    window.see("Quitter le plein écran");
    window.capture("123-canvas-plein-ecran");
}

fn write_listens(world: &World, name: &str) {
    let now = u64::try_from(chrono::Utc::now().timestamp_millis()).unwrap();
    let hour = 3_600_000;
    let songs = [("Nuit blanche", "Lise Aubin", 1), ("Le quai", "Halo Sud", 2), ("Verre et sel", "Marius K", 3)];
    let lines: String = (0..160_u64)
        .rev()
        .map(|index| {
            let (title, artist, number) = songs[usize::try_from(index * index % 7 % 3).unwrap()];
            let at = now - index * hour * 5 - index % 4 * hour;
            let listen = unisson_core::Listen {
                at,
                heard_ms: 170_000 + index * 400,
                uri: uri(number),
                name: title.to_owned(),
                artists: vec![unisson_core::model::Named { id: None, name: artist.to_owned() }],
                album: None,
                image: None,
                duration_ms: 200_000,
            };
            serde_json::to_string(&listen).unwrap() + "\n"
        })
        .collect();
    std::fs::create_dir_all(world.folder.join(name)).unwrap();
    std::fs::write(world.folder.join(name).join("ecoutes.jsonl"), lines).unwrap();
}

#[test]
fn montre_la_musique_de_l_ordinateur() {
    let world = World::new();
    let person = world.person("lea");
    let folder = world.folder.join("musique");
    std::fs::create_dir_all(&folder).unwrap();
    for (artist, album, title) in [("Garage", "Maquette", "Un"), ("Garage", "Maquette", "Deux"), ("Voisins", "Cour", "Trois")] {
        std::fs::write(folder.join(format!("{title}.wav")), wav(artist, album, title, 20)).unwrap();
    }
    let local = LocalFiles { on: false, music: false, downloads: false, folders: vec![folder] };
    person.core.send(Command::Prefer(Preferences { local, ..Preferences::default() }));
    let mut window = Window::open(person.core);

    // Un clic suffit, depuis le menu « Créer ».
    window.click("Créer");
    window.click("Ajouter mes fichiers locaux");
    window.see("Écoute aussi la musique de ton ordinateur");
    window.capture("110-fichiers-eteints");
    window.click("Montrer ma musique");
    window.see("Lire Trois");
    window.see("Fichiers locaux");
    window.click("Lire Deux");
    window.until("lecture", |window| {
        let state = window.state();
        state.player.track.as_ref().is_some_and(|track| track.name == "Deux") && !state.player.paused
    });
    window.click("À suivre");
    window.until("la suite", |window| window.harness.query_all_by_label("Lire Trois").count() == 2);
    window.capture("111-fichiers");
    window.click("Options pour Trois");
    window.see("Ne plus jouer ce titre");
    assert!(window.harness.query_all_by_label("Ajouter à une playlist").next().is_none());
    window.click("Ne plus jouer ce titre");
    window.until("masqué", |window| window.state().session.preferences.hidden.len() == 1);
    window.until("suite sans lui", |window| window.harness.query_all_by_label("Lire Trois").count() == 1);
    window.capture("112-masque");

    window.click("Compte");
    window.click("Session privée");
    window.until("session privée", |window| window.state().session.preferences.private);
    window.click("Compte");
    window.click("Réglages");
    window.write("Chercher un réglage", "dossier");
    window.see("Dossier Musique");
    window.capture("113-reglages-fichiers");
    window.harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
    window.write("Chercher un réglage", "proxy");
    window.see("Proxy");
    window.capture("118-reglages-avances");
}

#[test]
fn ouvre_un_titre_et_un_episode() {
    let world = World::new();
    let mut window = Window::open(inside(&world, "lea").core);
    window.see("Conçu pour toi");
    // Les dossiers de l'appli Spotify se déplient, avec leurs playlists.
    window.click("Soirées calmes");
    window.capture("114-dossier-spotify");
    window.click("Route de nuit");
    window.click("Options pour Marée haute");
    window.click("Voir le titre");
    window.see("Titres proches");
    window.capture("115-titre");
    window.click("Albums");
    window.choose_shelf("Podcasts");
    window.click("Face B");
    window.click("Non écoutés");
    window.see("Lire 30. Le studio sous la gare");
    assert!(window.harness.query_all_by_label("Lire 29. Ce que garde la bande").next().is_none());
    window.capture("116-podcast");
    window.click("Voir 30. Le studio sous la gare");
    window.see("Description");
    window.capture("117-episode");
    // La lecture aléatoire passe par trois états, comme dans l'appli Spotify.
    window.choose_shelf("Playlists");
    window.click("Route de nuit");
    window.click("Lire Verre et sel");
    window.until("lecture", |window| window.state().player.is_current(&uri(2)));
    window.click("Lecture aléatoire");
    window.click("Ajouter des suggestions à la lecture aléatoire");
    window.see("Arrêter la lecture aléatoire intelligente");
    window.click("À suivre");
    window.until("suggestions", |window| window.state().plan.len() > 3);
    window.capture("119-aleatoire-intelligente");
}

#[test]
fn rouvre_sans_rien_redemander_et_annonce_les_pauses() {
    let world = World::new();
    drop(inside(&world, "lea"));
    let api = || {
        world
            .spotify
            .calls()
            .iter()
            .filter(|call| {
                ["me", "search", "artists", "tracks", "shows"]
                    .iter()
                    .any(|path| call.split(' ').nth(2).is_some_and(|called| called.split('/').next() == Some(path)))
            })
            .count()
    };
    let visit = |world: &World| {
        let before = api();
        let mut window = Window::open(world.stranger("lea").core);
        window.see("Reprendre l'écoute");
        for _ in 0..4 {
            window.scroll(700.0);
            window.settle();
        }
        window.see("Tendances de la semaine");
        (window, api() - before)
    };
    let (window, first) = visit(&world);
    drop(window);
    let (window, second) = visit(&world);
    drop(window);
    println!("demandes : {first} au premier lancement, {second} au suivant");
    assert!(second * 4 < first, "{second} demandes pour rouvrir, contre {first} la première fois");

    world.spotify.exhaust("search", 81_488);
    let mut window = Window::open(world.stranger("lea").core);
    window.see("Reprendre l'écoute");
    window.write("Rechercher", "jamais cherché");
    window.until("refus lisible", |window| window.harness.query_by_label_contains("22 h 39").is_some());
    window.capture("150-recherche-en-pause");
    drop(window);
    let mut window = Window::open(world.stranger("lea").core);
    window.until("pause annoncée", |window| window.harness.query_by_label_contains("Spotify limite les demandes").is_some());
    window.see("Reprendre l'écoute");
    window.capture("151-accueil-en-pause");
}
