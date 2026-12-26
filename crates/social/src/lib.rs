//! Le serveur d'amis, sans réseau ni base imposés.
//!
//! - [`identity`] lit la réponse de Spotify sur le propriétaire d'un compte ;
//! - [`store`] garde comptes, amitiés, messages et jams en SQL ;
//! - [`jam`] contient les règles d'un jam ;
//! - [`hub`] relie le tout aux connexions ouvertes.
//!
//! `unisson-server` l'héberge sur un ordinateur, `unisson-worker` chez Cloudflare.

mod clock;
pub mod database;
mod hub;
mod identity;
mod jam;
mod limiter;
#[cfg(any(test, feature = "sqlite"))]
mod sqlite;
mod store;
mod token;

pub use hub::{Hub, Outbox};
pub use identity::{IdentityError, Verified};
pub use jam::ConnectionId;
#[cfg(any(test, feature = "sqlite"))]
pub use sqlite::Sqlite;
pub use store::Store;
