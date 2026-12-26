# Unisson

Un client Spotify pour Windows, écrit en Rust jusqu'à l'interface, fait pour écouter à plusieurs : jams synchronisés, activité des amis et messages privés.

![Un jam à trois, avec sa file commune](docs/jam.png)

> « Unisson » est un nom provisoire. Les règles de Spotify interdisent les noms qui commencent par « Spot ».

## Ce que fait l'application

- **Musique** : bibliothèque à gauche, recherche complète (titres, artistes, albums, playlists, podcasts, livres audio), pages d'artiste avec discographie, nouveautés de tes artistes, titres et artistes les plus écoutés, paroles synchronisées.
- **Playlists** : création, nom, description, image, choix de plusieurs titres, tri, filtre, et glisser-déposer pour ranger ou copier.
- **Podcasts et livres audio** : reprise là où l'écoute s'est arrêtée, épisodes gardés.
- **Lecteur** : file d'attente, historique, lecture aléatoire, répétition, minuteur de veille, autres appareils du compte, plein écran, mini-lecteur au-dessus des autres fenêtres, boutons dans l'aperçu de la barre des tâches.
- **Jams de Spotify** : en lancer un depuis la page Jam ou le menu d'un titre, inviter avec un lien Spotify, rejoindre celui d'un ami qui n'a que l'appli Spotify.
- **Amis de Spotify** : ce que chacun a écouté en dernier, à lire d'un clic.
- **Messages de Spotify** : lire et écrire à des gens qui n'ont que l'appli Spotify, leur envoyer un titre. Spotify ne laisse écrire qu'à ceux avec qui tu as déjà partagé un Jam, un Blend ou une playlist.
- **Entre utilisateurs d'Unisson**, en option dans les réglages avancés : jams synchronisés, amis par code et messages privés, à travers un petit serveur fourni ici. Sans cette option, l'application ne le contacte pas.

Les Jams, amis et messages de Spotify s'activent par un accord explicite. Ils passent par des adresses internes de Spotify, ce que ses règles interdisent : le compte peut être suspendu, et la fonction peut cesser de marcher à tout moment. Ils demandent une seconde connexion, au nom de l'application de Spotify. Le son reste celui du lecteur officiel. Les routes viennent de [Starless](https://github.com/baironvillar/Starless) (MIT). Le fonctionnement des messages a été compris grâce à [Myspoti](https://github.com/kota-zo/myspoti), dont aucun code n'est repris ici.

## Démarrer

Il faut Windows 10 ou 11 et un compte **Spotify Premium**.

1. Télécharge la [dernière version](https://github.com/ireptorr/Unisson/releases/latest/download/Unisson-windows.zip), décompresse le dossier et lance `unisson.exe`.
2. Connecte-toi avec Spotify.

C'est tout, si l'application a été [livrée déjà réglée](#livrer-une-version-déjà-réglée). Sinon, elle demande un Client ID au premier lancement.

Le son demande Microsoft Edge WebView2, déjà présent sur Windows 11 et sur la plupart des Windows 10. Sinon, il s'installe [depuis le site de Microsoft](https://developer.microsoft.com/microsoft-edge/webview2/).

Si quelque chose ne va pas, le journal du dernier lancement est dans `%LOCALAPPDATA%\Unisson\unisson.log`.

### Livrer une version déjà réglée

Une seule personne du groupe le fait, une fois.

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
| Ctrl + K | Rechercher |
| Ctrl + M, F11 | Mini-lecteur, plein écran |
| Ctrl + / | Toute la liste |

Les touches média du clavier marchent aussi, même fenêtre réduite.

## Comment c'est fait

| Dossier | Rôle |
| --- | --- |
| `crates/app` | L'interface, dessinée par la carte graphique avec [egui](https://github.com/emilk/egui) et wgpu |
| `crates/core` | Spotify, lecture, amis et jams, sans aucune interface |
| `crates/windows` | Les boutons de la barre des tâches et le lancement au démarrage. Seule caisse où `unsafe` est permis |
| `crates/social` | Les règles du serveur d'amis : comptes, messages, jams |
| `crates/server` | Ce serveur pour une machine ordinaire : axum et SQLite |
| `crates/worker` | Le même pour Cloudflare Workers |
| `crates/protocol` | Les messages échangés avec le serveur |
| `crates/testkit` | Un faux Spotify et de faux lecteurs pour les tests |

**Une seule exception au « tout Rust »** : Spotify ne fournit son lecteur officiel que pour le web. Une vue invisible d'un pixel le charge, et [une page de moins de cent lignes](crates/core/page/player.js) relaie ses événements au cœur en Rust. Unisson ne télécharge aucun titre et ne contourne aucune protection.

L'état appartient à une seule tâche, le [chef d'orchestre](crates/core/src/conductor.rs). L'interface en lit des instantanés et lui envoie des commandes : elle n'attend jamais le réseau. Elle ne redessine que lorsque quelque chose bouge.

Dans un jam, le serveur fait foi : il garde le titre, la position et la file, et passe au suivant. Chaque application corrige son propre lecteur dès qu'il s'écarte de plus de 0,6 seconde.

### Publier une version

Change `version` dans [Cargo.toml](Cargo.toml) et pousse sur `main`. GitHub vérifie le code, fabrique la version Windows et la publie dans les [versions du dépôt](https://github.com/ireptorr/Unisson/releases). Chaque Unisson ouvert la trouve dans les trois heures, l'installe à côté et propose de redémarrer. Sans changement de numéro, rien n'est publié.

Le Client ID n'est pas dans le code : GitHub le reprend dans la version précédente. Pour en changer, ajoute le secret `UNISSON_CLIENT_ID` dans les réglages du dépôt.

### Développer

```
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

- Spotify ne montre pas aux autres applications le contenu des playlists qu'il compose lui-même (Découvertes de la semaine, Daily Mix…). Elles se lisent quand même.
- Il n'ouvre pas non plus ses recommandations ni ses classements.
- Des titres s'ajoutent à la file, mais Spotify ne permet ni de la réordonner ni d'en retirer. Dans un jam, la file est la nôtre et s'ouvre à tout.
- L'usage doit rester personnel : les règles de Spotify interdisent tout service commercial bâti sur son lecteur, et elles ne tranchent pas clairement le cas de l'écoute synchronisée.
- Pas de téléchargement, d'égaliseur, de fondu, de qualité au choix ni de vitesse de lecture : le lecteur officiel n'en laisse pas la possibilité.

## Remerciements

L'idée vient de [SpotiRust](https://github.com/Codealuxz/SpotiRust) et de [rustify](https://github.com/Davidonchik/rustify), tous deux sous licence MIT. Le code d'Unisson est écrit de zéro. Paroles de [LRCLIB](https://lrclib.net), pictogrammes [Lucide](https://lucide.dev), polices Instrument Sans et Bricolage Grotesque.

Projet indépendant, sans lien avec Spotify AB. Licence [MIT](LICENSE).
