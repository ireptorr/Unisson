# Unisson

Un client Spotify pour Windows, écrit en Rust jusqu'à l'interface, fait pour écouter à plusieurs : jams synchronisés, activité des amis et messages privés.

![Un jam à trois, avec sa file commune](docs/jam.png)

> « Unisson » est un nom provisoire. Les règles de Spotify interdisent les noms qui commencent par « Spot ».

## Ce que fait l'application

- **Musique** : playlists, titres likés, albums, artistes, recherche, file d'attente, paroles synchronisées.
- **Jams** : jusqu'à 16 personnes entendent le même titre au même moment, chacune avec son compte. File commune, rôle d'hôte, contrôle ouvert à tous ou réservé à l'hôte.
- **Amis** : ajout par code, titre en cours de chacun en direct, partage désactivable.
- **Messages** : texte, titres à lire d'un clic, invitations à un jam.

Les jams, l'activité et les messages ne marchent qu'entre utilisateurs d'Unisson. Spotify n'ouvre ces fonctions à aucune autre application, donc elles passent par un petit serveur, fourni ici.

Rejoindre un **Jam créé dans l'appli Spotify** est possible en option, à activer dans les réglages. Cette option utilise des adresses internes de Spotify, ce que ses règles interdisent : le compte peut être suspendu, et la fonction peut cesser de marcher à tout moment. Elle demande une seconde connexion, au nom de l'application de Spotify. Le son reste celui du lecteur officiel. Les routes viennent de [Starless](https://github.com/baironvillar/Starless) (MIT).

## Démarrer

Il faut Windows 10 ou 11 et un compte **Spotify Premium**.

1. Ouvre le [tableau de bord Spotify](https://developer.spotify.com/dashboard) et crée une application avec « Web API » et « Web Playback SDK » cochés.
2. Ajoute-lui l'adresse de retour `http://127.0.0.1:8974/callback`.
3. Lance `unisson.exe`, colle le Client ID et connecte-toi.

Pour tes amis, ajoute leur adresse e-mail Spotify dans « User Management » : ils utilisent le même Client ID. Spotify limite une application en développement à **cinq personnes**.

Le son demande Microsoft Edge WebView2, déjà présent sur Windows 11 et sur la plupart des Windows 10. Sinon, il s'installe [depuis le site de Microsoft](https://developer.microsoft.com/microsoft-edge/webview2/).

Si quelque chose ne va pas, le journal du dernier lancement est dans `%LOCALAPPDATA%\Unisson\unisson.log`.

### Le serveur d'amis

Une seule personne du groupe l'héberge, les autres collent son adresse dans les réglages.

**Pour essayer**, lance `unisson-server.exe` sur ton PC, puis donne-lui une adresse publique avec [cloudflared](https://developers.cloudflare.com/cloudflare-one/connections/connect-networks/do-more-with-tunnels/trycloudflare/) :

```
cloudflared tunnel --url http://localhost:8975
```

L'adresse `https://….trycloudflare.com` affichée est celle à donner. Elle change à chaque lancement.

**Pour de bon**, sur n'importe quel hébergeur qui accepte un conteneur :

```
docker build -t unisson-server .
docker run -d -p 8975:8975 -v unisson:/data unisson-server
```

Place-le derrière un proxy HTTPS : l'application refuse `http://` hors de ta propre machine. Toutes les données tiennent dans un fichier SQLite, `/data/unisson.db`.

### Livrer une version déjà réglée

```
set UNISSON_CLIENT_ID=ton_client_id
set UNISSON_SERVER=https://amis.exemple.fr
cargo build --release -p unisson
```

Tes amis n'ont plus qu'à se connecter.

## Raccourcis

| Touche | Effet |
| --- | --- |
| Espace | Lecture ou pause |
| Ctrl + ← / → | Titre précédent ou suivant |
| Ctrl + ↑ / ↓ | Volume |
| Ctrl + K | Rechercher |
| Alt + ← / → | Page précédente ou suivante |

Les touches média du clavier marchent aussi, même fenêtre réduite.

## Comment c'est fait

| Dossier | Rôle |
| --- | --- |
| `crates/app` | L'interface, dessinée par la carte graphique avec [egui](https://github.com/emilk/egui) et wgpu |
| `crates/core` | Spotify, lecture, amis et jams, sans aucune interface |
| `crates/server` | Le serveur d'amis : axum et SQLite |
| `crates/protocol` | Les messages échangés entre les deux |
| `crates/testkit` | Un faux Spotify et de faux lecteurs pour les tests |

**Une seule exception au « tout Rust »** : Spotify ne fournit son lecteur officiel que pour le web. Une vue invisible d'un pixel le charge, et [une page de moins de cent lignes](crates/core/page/player.js) relaie ses événements au cœur en Rust. Unisson ne télécharge aucun titre et ne contourne aucune protection.

L'état appartient à une seule tâche, le [chef d'orchestre](crates/core/src/conductor.rs). L'interface en lit des instantanés et lui envoie des commandes : elle n'attend jamais le réseau. Elle ne redessine que lorsque quelque chose bouge.

Dans un jam, le serveur fait foi : il garde le titre, la position et la file, et passe au suivant. Chaque application corrige son propre lecteur dès qu'il s'écarte de plus de 0,6 seconde.

### Développer

```
cargo test --workspace
cargo run -p unisson-server
cargo run -p unisson
```

Sous Linux, la vue du lecteur n'existe pas : le terminal affiche l'adresse à ouvrir dans Chrome pour avoir le son.

`UNISSON_CAPTURES=dossier cargo test -p unisson` enregistre une image de chaque écran.

## Données et sécurité

- Les jetons Spotify restent sur ton PC, dans le Gestionnaire d'identifiants de Windows.
- À la première connexion, le serveur d'amis reçoit ton jeton Spotify, vérifie qui tu es, puis l'oublie. **N'utilise qu'un serveur de confiance.**
- Les messages sont chiffrés pendant le transport, pas sur le serveur : son hébergeur peut les lire.
- « Supprimer mon compte d'amis » efface tout du serveur.

## Limites connues

- Spotify ne donne aux applications tierces que le contenu de tes propres playlists. Les autres se lisent, mais leur liste reste cachée.
- L'usage doit rester personnel : les règles de Spotify interdisent tout service commercial bâti sur son lecteur, et elles ne tranchent pas clairement le cas de l'écoute synchronisée.
- Pas d'égaliseur, de téléchargement ni d'extensions : le lecteur officiel n'en laisse pas la possibilité.

## Remerciements

L'idée vient de [SpotiRust](https://github.com/Codealuxz/SpotiRust) et de [rustify](https://github.com/Davidonchik/rustify), tous deux sous licence MIT. Le code d'Unisson est écrit de zéro. Paroles de [LRCLIB](https://lrclib.net), pictogrammes [Lucide](https://lucide.dev), polices Instrument Sans et Bricolage Grotesque.

Projet indépendant, sans lien avec Spotify AB. Licence [MIT](LICENSE).
