# Unisson

Un client Spotify pour Windows, écrit en Rust jusqu'à l'interface, fait pour écouter à plusieurs : jams synchronisés, activité des amis et messages privés.

![L'accueil, la bibliothèque et ce qu'écoutent les amis](docs/accueil.png)

![Un jam à trois, avec sa file commune](docs/jam.png)

> « Unisson » est un nom provisoire. Les règles de Spotify interdisent les noms qui commencent par « Spot ».

## Ce que fait l'application

- **Accueil** : raccourcis, reprise de l'écoute, mixes et radios, tendances, nouveautés de tes artistes, genres, humeurs, épisodes à finir.
- **Musique** : recherche complète (titres, artistes, albums, playlists, podcasts, livres audio), pages d'artiste avec discographie, écoutes, artistes proches et présentation, crédits des titres, paroles synchronisées, une page par titre.
- **Fichiers locaux** : les MP3, M4A, FLAC, OGG, Opus et WAV des dossiers Musique et Téléchargements, et de ceux que tu ajoutes. Ils se mêlent à la file, passent par l'égaliseur et ne quittent pas ton PC.
- **Bibliothèque** : épingles, dossiers d'Unisson et de l'appli Spotify, trois affichages, quatre tris, filtre.
- **Playlists** : création, nom, description, image, choix de plusieurs titres, tri, filtre, copier-coller, glisser-déposer pour ranger ou copier, titres recommandés, avertissement avant d'ajouter un doublon.
- **Podcasts et livres audio** : reprise là où l'écoute s'est arrêtée, épisodes gardés, tri et filtre des épisodes, une page par épisode.
- **Lecteur** : file qu'on réordonne, historique, radio d'un titre, lecture automatique quand la file se vide, lecture aléatoire simple ou intelligente (des suggestions s'y glissent), répétition, titres et artistes à ne plus jouer, minuteur de veille, autres appareils du compte, plein écran, mini-lecteur au-dessus des autres fenêtres, boutons dans l'aperçu de la barre des tâches, icône près de l'horloge.
- **Concerts** : ceux de ta ville ou d'une autre, par distance, date et genre, avec la fiche de chacun, ses billetteries et « Ça m'intéresse ». Les dates d'un artiste sont aussi sur sa page.
- **DJ** : Spotify choisit la musique par thèmes et une voix les présente. Un bouton lui fait choisir autre chose, un réglage coupe la voix.
- **Blend** : tes mélanges de goûts, ce qu'ils disent de vous, une invitation à créer ou à rejoindre, un nom à changer, une sortie.
- **Canvas** : la courte vidéo en boucle de certains titres, à la place de la pochette.
- **Son** : égaliseur à six bandes avec ses préréglages, fondu enchaîné jusqu'à 12 secondes, enchaînement sans blanc, même volume pour tous les titres, mono, qualité jusqu'à 256 kbit/s, vitesse des podcasts.
- **Ton profil et tes statistiques** : titres et artistes les plus écoutés, temps d'écoute, heures et jours. Les statistiques sont calculées sur ton PC et y restent.
- **Réglages** : accueil, son, lecture, affichage, notifications, vie privée et session privée, démarrage, stockage, proxy, avec une recherche. `Ctrl + K` mène à n'importe quelle page ou action.
- **Jams de Spotify** : en lancer un depuis la page Jam ou le menu d'un titre, inviter avec un lien Spotify, rejoindre celui d'un ami qui n'a que l'appli Spotify.
- **Discord** : le titre en cours sur ton profil, avec sa pochette et le temps qui défile. Rien à relier, il suffit que l'appli Discord soit ouverte sur le même PC. Se coupe dans les réglages.
- **Amis de Spotify** : ce que chacun a écouté en dernier, à lire d'un clic.
- **Messages de Spotify** : lire et écrire à des gens qui n'ont que l'appli Spotify, leur envoyer un titre. Spotify ne laisse écrire qu'à ceux avec qui tu as déjà partagé un Jam, un Blend ou une playlist.
- **Entre utilisateurs d'Unisson**, en option dans les réglages avancés : jams synchronisés, amis par code et messages privés, à travers un petit serveur fourni ici. Sans cette option, l'application ne le contacte pas.

Les Jams, amis et messages de Spotify s'activent par un accord explicite. Ils passent par des adresses internes de Spotify, ce que ses règles interdisent : le compte peut être suspendu, et la fonction peut cesser de marcher à tout moment. Ils demandent une seconde connexion, au nom de l'application de Spotify. Cette même connexion sert aussi à lire l'accueil, les mixes, les radios, les concerts, le DJ et les Canvas. Hors Jams et messages, elle n'écrit sur ton compte que lorsque tu cliques pour créer, rejoindre, renommer ou quitter un Blend, ou pour marquer un concert « Ça m'intéresse ». La ville des concerts reste sur ton PC. Le son reste celui du lecteur officiel. Les routes viennent de [Starless](https://github.com/baironvillar/Starless) (MIT). Le fonctionnement des messages a été compris grâce à [Myspoti](https://github.com/kota-zo/myspoti), dont aucun code n'est repris ici. Les concerts et le DJ suivent l'étude de [WaveeMusic](https://github.com/christosk92/WaveeMusic) (MIT, © Christos Karapasias), les Blends et les Canvas la documentation de [Melzo](https://github.com/cherifad/melzo), sans son code.

## Démarrer

Il faut Windows 10 ou 11 et un compte **Spotify Premium**.

1. Télécharge la [dernière version](https://github.com/ireptorr/Unisson/releases/latest/download/Unisson-windows.zip), décompresse le dossier et lance `unisson.exe`.
2. Suis les étapes à l'écran pour créer ta propre application dans le [tableau de bord Spotify](https://developer.spotify.com/dashboard), et colle son Client ID. C'est à faire une seule fois.
3. Connecte-toi avec Spotify.

Chacun a son Client ID, car Spotify limite les demandes de chaque compte développeur : avec un seul pour tous, un blocage toucherait tout le monde.

Le son demande Microsoft Edge WebView2, déjà présent sur Windows 11 et sur la plupart des Windows 10. Sinon, il s'installe [depuis le site de Microsoft](https://developer.microsoft.com/microsoft-edge/webview2/).

Si quelque chose ne va pas, le journal du dernier lancement est dans `%LOCALAPPDATA%\Unisson\unisson.log`.

### Livrer une version déjà réglée

Pour un groupe qui accepte de partager un même Client ID, et donc son quota. Les versions publiées ici n'en contiennent pas. Une seule personne le fait, une fois.

1. Dans le [tableau de bord Spotify](https://developer.spotify.com/dashboard), crée une application avec « Web API » et « Web Playback SDK » cochés, et l'adresse de retour `http://127.0.0.1:8974/callback`.
2. Dans « User Management », ajoute l'adresse e-mail Spotify de chaque ami. Spotify limite une application en développement à **toi et cinq autres personnes**.
3. Mets le serveur d'amis en ligne (voir plus bas).
4. Fabrique le zip depuis Linux, avec les deux valeurs :

```
UNISSON_CLIENT_ID=ton_client_id UNISSON_SERVER=https://amis.exemple.fr packaging/windows.sh
```

Sous Windows, les mêmes variables avec `cargo build --release -p unisson` donnent `target\release\unisson.exe`.

`WebView2Loader.dll` doit rester à côté de `unisson.exe`.

### Le serveur d'amis

Le même serveur existe sous deux formes, avec les mêmes règles (`crates/social`) :

- **Cloudflare Workers**, gratuit et sans machine à garder allumée : voir [crates/worker](crates/worker/README.md).
- **N'importe où ailleurs**, dans un conteneur :

```
docker build -t unisson-server .
docker run -d -p 8975:8975 -v unisson:/data unisson-server
```

Dans ce cas, place-le derrière un proxy HTTPS : l'application refuse `http://` hors de ta propre machine. Toutes les données tiennent dans un fichier SQLite, `/data/unisson.db`.

## Raccourcis

| Touche | Effet |
| --- | --- |
| Espace | Lecture ou pause |
| Ctrl + ← / → | Titre précédent ou suivant |
| Maj + ← / → | Reculer ou avancer de 5 s |
| Ctrl + ↑ / ↓, M | Volume, couper le son |
| Ctrl + S, Ctrl + R | Lecture aléatoire, répétition |
| Alt + Maj + B | Liker le titre en cours |
| Ctrl + K | Aller à une page ou une action |
| Ctrl + L | Rechercher |
| Ctrl + M, F11 | Mini-lecteur, plein écran |
| Ctrl + / | Toute la liste |

Les touches média du clavier marchent aussi, même fenêtre réduite.

## Comment c'est fait

| Dossier | Rôle |
| --- | --- |
| `crates/app` | L'interface, dessinée par la carte graphique avec [egui](https://github.com/emilk/egui) et wgpu |
| `crates/core` | Spotify, lecture, amis et jams, sans aucune interface |
| `crates/sound` | Égaliseur, fondu, volume égal : le traitement du son, compilé en WebAssembly pour le fil audio du lecteur |
| `crates/windows` | La barre de titre, l'icône près de l'horloge, les boutons de la barre des tâches et le lancement au démarrage. Seule caisse où `unsafe` est permis |
| `crates/social` | Les règles du serveur d'amis : comptes, messages, jams |
| `crates/server` | Ce serveur pour une machine ordinaire : axum et SQLite |
| `crates/worker` | Le même pour Cloudflare Workers |
| `crates/protocol` | Les messages échangés avec le serveur |
| `crates/testkit` | Un faux Spotify et de faux lecteurs pour les tests |

**Une seule exception au « tout Rust »** : Spotify ne fournit son lecteur officiel que pour le web. Une vue invisible d'un pixel le charge, [une petite page](crates/core/page/player.js) relaie ses événements au cœur en Rust, et [un script](crates/core/page/sound.js) branche `crates/sound` sur sa sortie, une fois le son déjà déchiffré par le navigateur. Tant qu'aucun réglage du son n'est touché, ce branchement n'a pas lieu. Unisson ne télécharge aucun titre et ne contourne aucune protection.

L'état appartient à une seule tâche, le [chef d'orchestre](crates/core/src/conductor.rs). L'interface en lit des instantanés et lui envoie des commandes : elle n'attend jamais le réseau. Elle ne redessine que lorsque quelque chose bouge.

Dans un jam, le serveur fait foi : il garde le titre, la position et la file, et passe au suivant. Chaque application corrige son propre lecteur dès qu'il s'écarte de plus de 0,6 seconde.

### Publier une version

Change `version` dans [Cargo.toml](Cargo.toml) et pousse sur `main`. GitHub vérifie le code, fabrique la version Windows et la publie dans les [versions du dépôt](https://github.com/ireptorr/Unisson/releases). Chaque Unisson ouvert la trouve dans les trois heures, l'installe à côté et propose de redémarrer. Sans changement de numéro, rien n'est publié.

Les versions publiées ne contiennent aucun Client ID. Celui que chacun a saisi reste dans ses réglages, d'une version à l'autre.

### Développer

```
rustup target add wasm32-unknown-unknown
cargo test --workspace
cargo run -p unisson-server
cargo run -p unisson
packaging/windows.sh essai
```

Le profil `essai` ne refait que ce qui a changé : quelques secondes au lieu d'une minute et demie, pour un programme deux fois plus gros.

`crates/windows` a un test à lancer sous Windows ou Wine : `cargo test -p unisson-windows`.

Sous Linux, la vue du lecteur n'existe pas : le terminal affiche l'adresse à ouvrir dans Chrome pour avoir le son.

`UNISSON_CAPTURES=dossier cargo test -p unisson` enregistre une image de chaque écran.

## Données et sécurité

- Les jetons Spotify restent sur ton PC, dans le Gestionnaire d'identifiants de Windows.
- À la première connexion, le serveur d'amis reçoit ton jeton Spotify, vérifie qui tu es, puis l'oublie. **N'utilise qu'un serveur de confiance.**
- Les messages sont chiffrés pendant le transport, pas sur le serveur : son hébergeur peut les lire.
- « Supprimer mon compte d'amis » efface tout du serveur.

## Limites connues

- Spotify ne montre pas aux autres applications ses recommandations, ses mixes ni le contenu des playlists qu'il compose lui-même (Découvertes de la semaine, Daily Mix…). Unisson les affiche une fois les Jams de Spotify activés. Sans eux, les suggestions viennent de bases ouvertes et de tes écoutes.
- Spotify limite le nombre de demandes d'une application en développement, pour l'ensemble d'un compte développeur. Unisson garde donc ses réponses sur ton PC : un changement fait sur ton téléphone peut mettre une demi-heure à apparaître. Si la limite est atteinte, l'accueil dit jusqu'à quand, et rien n'est redemandé avant.
- Seuls les titres ajoutés depuis Unisson se réordonnent dans la file. Spotify ne permet pas de toucher à la suite d'un album ou d'une playlist.
- L'usage doit rester personnel : les règles de Spotify interdisent tout service commercial bâti sur son lecteur, et elles ne tranchent pas clairement le cas de l'écoute synchronisée.
- Pas de clips musicaux : leur vidéo est protégée et ne se lit que dans l'application de Spotify.
- Le DJ n'est pas ouvert à tous les comptes ni dans tous les pays.
- Les fichiers locaux ne se rangent pas dans les playlists de Spotify et ne se lisent pas pendant un jam.
- Pas de téléchargement, et pas de son sans perte ni de 320 kbit/s : Spotify ne les donne qu'à ses propres applications.
- Les règles de Spotify pour les développeurs interdisent de superposer deux titres, donc le fondu enchaîné. Il est éteint d'origine.
- Le choix de la qualité passe par une fonction interne du lecteur officiel : s'il change, la qualité redevient automatique.

## Remerciements

L'idée vient de [SpotiRust](https://github.com/Codealuxz/SpotiRust) et de [rustify](https://github.com/Davidonchik/rustify), tous deux sous licence MIT. Le code d'Unisson est écrit de zéro. Deux clients libres ont montré ce qu'un client complet doit savoir faire : [spotifast](https://github.com/crmne/spotifast) (MIT, © 2026 Carmine Paolino) et [psst](https://github.com/jpochyla/psst) (MIT, © 2020 Jan Pochyla). Suggestions de [ListenBrainz](https://listenbrainz.org) et [MusicBrainz](https://musicbrainz.org), présentations d'artistes de [Wikipédia](https://fr.wikipedia.org) (CC BY-SA). Paroles de [LRCLIB](https://lrclib.net), pictogrammes [Lucide](https://lucide.dev), polices Instrument Sans et Bricolage Grotesque.

Projet indépendant, sans lien avec Spotify AB. Licence [MIT](LICENSE).
