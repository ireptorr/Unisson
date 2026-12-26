# Le serveur d'amis sur Cloudflare

Il tient dans l'offre gratuite de Cloudflare Workers et n'a besoin d'aucune machine. Un seul objet durable, `Social`, garde tout le groupe : ses données SQLite et ses connexions WebSocket. Les règles sont celles de [`crates/social`](../social), partagées avec le serveur ordinaire.

## Mettre en ligne

Il faut Node.js, un compte Cloudflare, et la cible WebAssembly de Rust :

```
rustup target add wasm32-unknown-unknown
cargo install worker-build
npm install -g wrangler
cd crates/worker
wrangler login
wrangler deploy
```

La dernière commande affiche l'adresse, `https://unisson.….workers.dev`. Elle ne change plus : c'est celle à donner à `UNISSON_SERVER` en compilant l'application.

Vérifier : `https://unisson.….workers.dev/health` répond.

## Mettre à jour

`wrangler deploy` à nouveau. Les comptes et les messages restent. Les connexions se coupent un instant, et les applications reviennent d'elles-mêmes.

## Essayer sans rien publier

`wrangler dev` lance le même serveur sur ta machine.
