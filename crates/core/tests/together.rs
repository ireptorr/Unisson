//! Deux personnes, chacune avec son cœur et son lecteur, à travers le vrai serveur d'amis.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::time::Duration;

use testkit::{JAM_LINK, JAM_SHORT_LINK, Person, SPEAKER, World, uri};
use unisson_core::model::{PlaylistEdit, Track};
use unisson_core::protocol::{ClientMessage, JamAction, MessageBody};
use unisson_core::spotify_jam::wire;
use unisson_core::{
    ChatAsk, ChatBody, ChatRequest, ChatTarget, Command, LinkStatus, Preferences, Remote, SleepIn, SpotifyChat, SpotifyChats,
    SpotifyFriends, SpotifyJamAsk as Ask, SpotifyJamStep as Step, State,
};

const SECOND: Duration = Duration::from_secs(1);

fn ready<T>(remote: &Remote<T>) -> Arc<T> {
    for _ in 0..600 {
        if let Some(result) = remote.get() {
            return result.unwrap();
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("rien reçu");
}

fn liked(person: &Person) -> Arc<[Track]> {
    ready(&person.core.fetch(|api| async move { api.liked(0).await })).items.as_slice().into()
}

fn play(person: &Person, tracks: &Arc<[Track]>, start: usize) {
    person.core.send(Command::Play { tracks: Arc::clone(tracks), start, context: None });
}

fn noticed(person: &Person, text: &str) {
    person.wait(text, |state| state.notices.iter().any(|notice| notice.text.contains(text)));
}

#[test]
fn lit_la_musique_de_spotify() {
    let world = World::new();
    let lea = world.person("lea");
    let tracks = liked(&lea);
    assert_eq!((tracks.len(), tracks[0].name.as_str()), (50, "Nuit blanche"));

    play(&lea, &tracks, 2);
    lea.hears("le titre choisi", |playing, _, paused| playing == uri(2) && !paused);
    lea.wait("état du lecteur", |state| {
        state.player.is_current(&uri(2)) && !state.player.paused && !state.player.starting && state.player.saved == Some(false)
    });
    lea.core.send(Command::Next);
    lea.hears("le suivant de la liste", |playing, _, _| playing == uri(3));

    lea.core.send(Command::Seek(60 * SECOND));
    lea.hears("la nouvelle position", |_, position, _| position >= 60 * SECOND);
    lea.core.send(Command::Previous);
    lea.hears("le début du même titre", |playing, position, _| playing == uri(3) && position < 2 * SECOND);
    lea.core.send(Command::Toggle);
    lea.hears("la pause", |_, _, paused| paused);

    lea.core.send(Command::Save { uri: uri(3), name: "Marée haute".into(), saved: true });
    noticed(&lea, "ajouté à ta bibliothèque");
    assert_eq!(lea.core.state().player.saved, Some(true));

    lea.core.send(Command::Logout);
    lea.wait("déconnexion", |state| !state.session.logged_in && state.player.track.is_none() && state.social.me.is_none());
}

#[test]
fn range_ses_playlists() {
    let world = World::new();
    let lea = world.person("lea");
    let tracks = liked(&lea);
    let id = ready(&lea.core.fetch(|api| async move { api.playlists(0).await })).items[1].id.clone();
    let contents = |what: &str, wanted: &[usize]| {
        let wanted: Vec<String> = wanted.iter().map(|number| uri(*number)).collect();
        for _ in 0..200 {
            if world.spotify.playlist(1).starts_with(&wanted) {
                return;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        panic!("{what} : {:?}", world.spotify.playlist(1));
    };

    lea.core.send(Command::MoveInPlaylist { playlist: id.clone(), from: vec![1, 3], before: 0 });
    contents("titres déplacés", &[1, 3, 0, 2, 4]);
    lea.core.send(Command::RemoveFromPlaylist { playlist: id.clone(), uris: vec![uri(3), uri(0)] });
    contents("titres retirés", &[1, 2, 4]);
    let edit = PlaylistEdit { name: Some("Pour danser".into()), ..PlaylistEdit::default() };
    lea.core.send(Command::EditPlaylist { playlist: id.clone(), edit });
    noticed(&lea, "Playlist modifiée");
    let before = lea.core.state().library;
    lea.core.send(Command::CreatePlaylist { name: "Neuve".into(), tracks: tracks[4..7].into() });
    lea.wait("bibliothèque relue", |state| state.library > before);
    noticed(&lea, "Neuve");
    let names: Vec<String> =
        ready(&lea.core.fetch(|api| async move { api.playlists(0).await })).items.iter().map(|card| card.name.clone()).collect();
    assert_eq!(names[..3], ["Neuve", "Route de nuit", "Pour danser"]);
}

#[test]
fn change_d_appareil_et_s_endort() {
    let world = World::new();
    let lea = world.person("lea");
    let tracks = liked(&lea);
    play(&lea, &tracks, 3);
    lea.wait("lecture", |state| state.player.is_current(&uri(3)) && !state.player.paused);

    lea.core.send(Command::RefreshDevices);
    let state = lea.wait("appareils", |state| state.devices.list.len() == 2);
    let speaker = state.devices.list.iter().find(|device| device.id == SPEAKER).unwrap().clone();
    lea.core.send(Command::UseDevice(Some(speaker)));
    lea.hears("le silence ici", |_, _, paused| paused);
    lea.wait("suivi de l'enceinte", |state| state.devices.remote.is_some() && state.player.is_current(&uri(3)) && !state.player.paused);
    lea.core.send(Command::Toggle);
    lea.wait("pause au salon", |state| state.player.paused);
    for _ in 0..200 {
        if world.spotify.speaker("lea") == Some(false) {
            break;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    assert_eq!(world.spotify.speaker("lea"), Some(false));
    lea.core.send(Command::UseDevice(None));
    lea.hears("le retour du son", |playing, _, paused| playing == uri(3) && !paused);
    lea.wait("retour ici", |state| state.devices.remote.is_none());

    // Le titre 1 ne dure que quatre secondes.
    play(&lea, &tracks, 1);
    lea.wait("titre court", |state| state.player.is_current(&uri(1)));
    lea.core.send(Command::Sleep(Some(SleepIn::EndOfTrack)));
    lea.wait("minuteur armé", |state| state.sleep.is_some());
    lea.wait("endormi", |state| state.sleep.is_none() && state.player.paused);
    lea.hears("plus rien", |_, _, paused| paused);
}

#[test]
fn refuse_les_reglages_invalides() {
    let world = World::new();
    let nina = world.stranger("nina");
    nina.core.send(Command::SetClientId("trop court".into()));
    noticed(&nina, "32 caractères");
    nina.core.send(Command::SetServer("http://exemple.fr".into()));
    noticed(&nina, "https://");
    assert!(nina.core.state().session.server.is_none());
}

#[test]
fn les_amis_se_voient_et_s_ecrivent() {
    let mut world = World::new();
    let (lea, tom) = (world.person("lea"), world.person("tom"));
    world.befriend(&lea, &tom);
    let tracks = liked(&lea);

    play(&lea, &tracks, 4);
    let state = tom.wait("activité de Léa", |state| state.social.friends[0].activity.as_ref().is_some_and(|activity| activity.playing));
    assert_eq!(state.social.friends[0].activity.as_ref().unwrap().track.uri, uri(4));

    let hello = MessageBody::Text { text: "Écoute ça".into() };
    lea.social(ClientMessage::SendMessage { to: tom.id(), body: hello });
    lea.core.send(Command::ShareTrack { friend: tom.id(), track: tracks[4].clone() });
    tom.wait("deux non lus", |state| state.social.unread() == 2);
    noticed(&tom, "lea : t'envoie « Fenêtre ouverte »");
    tom.core.send(Command::Reading(Some(lea.id())));
    let state = tom.wait("conversation lue", |state| {
        state.social.unread() == 0 && state.social.threads.get(&lea.id()).is_some_and(|thread| thread.messages.len() == 2)
    });
    assert!(matches!(&state.social.threads[&lea.id()].messages[1].body, MessageBody::Track { track } if track.uri == uri(4)));

    // Une panne du serveur ne coupe pas la musique, et tout revient ensuite.
    world.stop_server();
    tom.wait("coupure vue", |state| state.social.status == LinkStatus::Connecting && state.social.me.is_some());
    tom.core.send(Command::ShareTrack { friend: lea.id(), track: tracks[0].clone() });
    noticed(&tom, "hors ligne");
    lea.hears("la musique continue", |_, _, paused| !paused);
    world.restart_server();
    tom.wait("retour", |state| {
        state.social.status == LinkStatus::Online && state.social.friends.iter().any(|friend| friend.online && friend.activity.is_some())
    });

    tom.social(ClientMessage::DeleteAccount);
    lea.wait("ami disparu", |state| state.social.friends.is_empty() && state.social.conversations.is_empty());
}

#[test]
fn un_jam_garde_tout_le_monde_au_meme_endroit() {
    let world = World::new();
    let (lea, tom) = (world.person("lea"), world.person("tom"));
    world.befriend(&lea, &tom);
    let tracks = liked(&lea);
    let together = |what: &str, wanted: &str| {
        for person in [&lea, &tom] {
            person.hears(what, |playing, _, paused| playing == wanted && !paused);
        }
        lea.hears("la même position que Tom", |playing, position, _| {
            tom.player
                .sound()
                .is_some_and(|(other, elsewhere, _)| other == playing && position.abs_diff(elsewhere) < Duration::from_millis(700))
        });
    };

    play(&lea, &tracks, 3);
    lea.hears("un titre", |playing, _, _| playing == uri(3));
    lea.wait("titre connu", |state| state.player.is_current(&uri(3)));
    lea.core.send(Command::Seek(40 * SECOND));
    lea.core.send(Command::CreateJam);
    lea.wait("jam ouvert", |state| state.social.jam.is_some());
    lea.core.send(Command::InviteToJam(tom.id()));
    let state = tom.wait("invitation", |state| state.social.conversations.contains_key(&lea.id()));
    let MessageBody::JamInvite { code } = state.social.conversations[&lea.id()].last.body.clone() else { panic!("pas une invitation") };
    tom.social(ClientMessage::JoinJam { code });
    together("le titre de Léa", &uri(3));
    noticed(&lea, "tom a rejoint le jam");
    tom.hears("le milieu du titre", |_, position, _| position >= 40 * SECOND);

    lea.core.send(Command::Seek(90 * SECOND));
    tom.hears("le saut", |_, position, _| position >= 90 * SECOND);

    // La file avance toute seule : le titre 1 ne dure que quatre secondes.
    lea.core.send(Command::PlayAll { tracks: Arc::from([tracks[1].clone(), tracks[5].clone()]), context: None });
    together("la file lancée", &uri(1));
    tom.core.send(Command::Enqueue(tracks[6].clone()));
    lea.wait("ajout de Tom", |state| {
        state.social.jam.as_ref().is_some_and(|jam| jam.queue.last().is_some_and(|entry| entry.added_by == tom.id()))
    });
    together("l'enchaînement", &uri(5));

    // Avec la main, une touche média vaut pour tous.
    lea.core.send(Command::Jam(JamAction::GuestsControl { enabled: true }));
    tom.wait("droits donnés", |state| state.social.may_control());
    std::thread::sleep(Duration::from_millis(600));
    tom.player.media_key();
    lea.hears("la pause de Tom", |_, _, paused| paused);
    lea.core.send(Command::Toggle);
    together("la reprise", &uri(5));

    // Invité sans la main : il se met en pause pour lui seul, puis revient.
    lea.core.send(Command::Jam(JamAction::GuestsControl { enabled: false }));
    tom.wait("droits retirés", |state| !state.social.may_control());
    tom.core.send(Command::Next);
    noticed(&tom, "Seul l'hôte");
    tom.core.send(Command::Toggle);
    tom.hears("sa pause", |_, _, paused| paused);
    tom.wait("détaché", |state| state.social.detached);
    lea.hears("la suite sans Tom", |_, _, paused| !paused);
    tom.core.send(Command::Toggle);
    together("le retour de Tom", &uri(5));

    lea.social(ClientMessage::LeaveJam);
    tom.wait("devient hôte", |state| state.social.is_host());
    noticed(&tom, "hôte du jam");
}

#[test]
fn rejoint_un_jam_de_l_appli_spotify() {
    let world = World::new();
    let lea = world.person("lea");
    let internal = || world.spotify.calls().iter().filter(|call| call.contains("social-connect")).count();
    world.spotify.start_jam("tom");

    // Sans accord, rien ne part vers les adresses internes.
    lea.core.send(Command::SpotifyJam(Ask::Join(JAM_LINK.into())));
    lea.core.send(Command::Notify("repère".into()));
    noticed(&lea, "repère");
    assert_eq!((lea.core.state().spotify_jam.step, internal()), (Step::Off, 0));

    lea.core.send(Command::AllowSpotifyJams(true));
    lea.wait("connexion à faire", |state| state.spotify_jam.step == Step::LoggedOut);
    lea.core.send(Command::SpotifyJam(Ask::Login));
    world.approve_jams(&lea);
    lea.wait("prête", |state| state.spotify_jam.step == Step::Ready);

    lea.core.send(Command::SpotifyJam(Ask::Join("https://exemple.fr/autre-chose".into())));
    noticed(&lea, "lien est incomplet");
    lea.core.send(Command::SpotifyJam(Ask::Join(JAM_LINK.into())));
    let state = lea.wait("dans le Jam", |state| state.spotify_jam.room.is_some());
    let room = state.spotify_jam.room.as_ref().unwrap();
    assert!(!room.host);
    assert_eq!(room.members.iter().map(|member| member.name.as_str()).collect::<Vec<_>>(), ["tom", "lea"]);
    let has_short = |state: &State| state.spotify_jam.room.as_ref().is_some_and(|room| room.link.as_deref() == Some(JAM_SHORT_LINK));
    lea.wait("lien court", has_short);
    // Spotify apprend quel appareil doit jouer le Jam.
    assert!(world.spotify.calls().iter().any(|call| call.contains("/join/") && call.contains("local_device_id=")));

    // Les amis Spotify arrivent par la même connexion, le plus récent d'abord.
    let state =
        lea.wait("amis Spotify", |state| matches!(&state.spotify_jam.friends, SpotifyFriends::Known(friends) if friends.len() == 2));
    let SpotifyFriends::Known(friends) = &state.spotify_jam.friends else { unreachable!() };
    assert_eq!((friends[0].name.as_str(), friends[0].track_uri.as_str()), ("Malik", uri(5).as_str()));
    assert_eq!((friends[0].track.as_str(), friends[0].artist.as_str()), ("Avant la pluie", "Tempête Calme"));

    lea.core.send(Command::Enqueue(liked(&lea)[4].clone()));
    noticed(&lea, "ajouté au Jam");
    assert!(world.spotify.calls().iter().any(|call| call.contains("jam-1/commands/from/")));

    lea.core.send(Command::SpotifyJam(Ask::Leave));
    lea.wait("sortie", |state| state.spotify_jam.room.is_none() && state.spotify_jam.step == Step::Ready);

    // Un Jam terminé ailleurs disparaît aussi d'ici.
    lea.core.send(Command::SpotifyJam(Ask::Join(JAM_LINK.into())));
    lea.wait("de retour", |state| state.spotify_jam.room.is_some());
    world.spotify.end_jam();
    std::thread::sleep(3 * SECOND);
    lea.wait("fin vue", |state| state.spotify_jam.room.is_none());

    lea.core.send(Command::AllowSpotifyJams(false));
    lea.wait("accord retiré", |state| state.spotify_jam.step == Step::Off);
    lea.core.send(Command::AllowSpotifyJams(true));
    lea.wait("connexion oubliée", |state| state.spotify_jam.step == Step::LoggedOut);
}

#[test]
fn sans_les_codes_le_serveur_d_amis_reste_muet() {
    let world = World::new();
    let lea = world.person("lea");
    lea.core.send(Command::Prefer(Preferences::default()));
    lea.wait("serveur quitté", |state| state.social.status == LinkStatus::Off && state.social.me.is_none());
    lea.core.send(Command::Prefer(Preferences { codes: true, ..Preferences::default() }));
    lea.wait("serveur retrouvé", |state| state.social.me.is_some());
}

fn chats(state: &State) -> &[SpotifyChat] {
    if let SpotifyChats::Known(chats) = &state.spotify_jam.chats { chats } else { &[] }
}

/// Les textes de la conversation affichée.
fn shown(state: &State) -> Vec<&str> {
    let messages = state.spotify_jam.chat.as_ref().and_then(|chat| chat.messages.as_ref());
    messages
        .into_iter()
        .flatten()
        .map(|message| match &message.body {
            ChatBody::Text(text) => text.as_str(),
            ChatBody::Share { name, .. } => name.as_str(),
            _ => "?",
        })
        .collect()
}

#[test]
fn ecrit_a_quelqu_un_qui_n_a_que_spotify() {
    let world = World::new();
    let phone = world.spotify.chats();
    let text = |text: &str| wire::Content { text: Some(wire::Id { value: text.into() }), ..Default::default() };
    phone.write("malik", "lea", text("tu écoutes quoi ?"), false);

    let lea = world.person("lea");
    let chat = |ask| lea.core.send(Command::SpotifyJam(Ask::Chat(ask)));
    let person = |name: &str| ChatTarget::Person(name.into());
    lea.core.send(Command::AllowSpotifyJams(true));
    lea.core.send(Command::SpotifyJam(Ask::Login));
    world.approve_jams(&lea);

    let state = lea.wait("conversations", |state| chats(state).len() == 1);
    assert_eq!((chats(&state)[0].name.as_str(), chats(&state)[0].unread, state.spotify_jam.unread()), ("Malik", true, 1));

    // Lire, puis répondre dans la conversation déjà ouverte.
    chat(ChatAsk::Show(person("malik")));
    lea.wait("message de Malik", |state| shown(state) == ["tu écoutes quoi ?"]);
    assert!(!phone.seen_by("lea", "malik"), "ouvrir ne suffit pas : la fenêtre peut être derrière une autre");
    chat(ChatAsk::Seen);
    lea.wait("lu", |state| state.spotify_jam.unread() == 0);
    assert!(phone.seen_by("lea", "malik"));
    chat(ChatAsk::Say("ça".into()));
    chat(ChatAsk::Share { to: person("malik"), uri: uri(5) });
    noticed(&lea, "Titre envoyé");
    lea.wait("réponse affichée", |state| shown(state) == ["tu écoutes quoi ?", "ça", "Avant la pluie"]);
    let line = |who: &str, what: &str| (who.to_owned(), what.to_owned());
    assert_eq!(phone.between("lea", "malik")[1..], [line("lea", "ça"), line("lea", &uri(5))]);

    // Regarder quelqu'un n'écrit à personne : la conversation naît avec le premier message.
    chat(ChatAsk::Show(person("nina")));
    let empty = |state: &State| state.spotify_jam.chat.as_ref().is_some_and(|chat| chat.name == "Nina" && chat.messages.is_some());
    lea.wait("page vide", empty);
    assert_eq!(phone.count(), 1);
    chat(ChatAsk::Say("coucou".into()));
    chat(ChatAsk::Say("c'est Léa".into()));
    lea.wait("premiers messages", |state| shown(state) == ["coucou", "c'est Léa"]);
    assert_eq!((phone.count(), phone.between("nina", "lea").len()), (2, 2));

    // Refusé : le texte revient, et rien n'est tenté une seconde fois.
    chat(ChatAsk::Show(person("zoé")));
    chat(ChatAsk::Say("hé".into()));
    noticed(&lea, "Spotify refuse");
    let state = lea.wait("texte rendu", |state| state.spotify_jam.chat.as_ref().is_some_and(|chat| chat.unsent.is_some()));
    assert_eq!(state.spotify_jam.chat.as_ref().unwrap().unsent.as_ref().unwrap().1, "hé");
    assert_eq!(state.spotify_jam.step, Step::Ready);

    // Une demande à accepter. Répondre relit la liste.
    phone.write("oda", "lea", text("salut, c'est Oda"), true);
    chat(ChatAsk::Share { to: person("malik"), uri: uri(3) });
    let asks = |state: &State, wanted| chats(state).iter().any(|chat| chat.name == "Oda" && chat.request == wanted);
    let state = lea.wait("demande", |state| asks(state, ChatRequest::Received));
    noticed(&lea, "Oda : salut");
    let id = chats(&state).iter().find(|chat| chat.name == "Oda").unwrap().id.clone();
    chat(ChatAsk::Answer { chat: id, accept: true });
    lea.wait("acceptée", |state| asks(state, ChatRequest::None));
}
