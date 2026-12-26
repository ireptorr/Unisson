//! Contrat entre l'application et le serveur social.
//!
//! Tout passe par une seule connexion WebSocket : l'application envoie des
//! [`ClientMessage`], le serveur répond et prévient par des [`ServerMessage`].
//! Les deux côtés partagent ces types, donc un changement incompatible ne
//! compile plus au lieu de casser à l'exécution.

mod client;
mod jam;
mod model;
mod server;

pub use client::{ClientMessage, JamAction};
pub use jam::{JamPlayback, JamState, QueueEntry};
pub use model::{Activity, Conversation, Friend, Message, MessageBody, Profile, Track};
pub use server::{ErrorCode, ServerMessage};

use serde::{Deserialize, Serialize};

/// Change quand un ancien client ne peut plus parler au serveur.
pub const PROTOCOL_VERSION: u32 = 1;

pub const LOGIN_PATH: &str = "/v1/session";
pub const SOCKET_PATH: &str = "/v1/socket";

/// Limites que le serveur impose et que l'interface peut annoncer.
pub mod limits {
    pub const MESSAGE_CHARS: usize = 2000;
    pub const FRAME_BYTES: usize = 16 * 1024;
    pub const HISTORY_PAGE: u32 = 50;
    pub const FRIENDS: usize = 200;
    pub const JAM_MEMBERS: usize = 16;
    pub const JAM_QUEUE: usize = 200;
    pub const CODE_CHARS: usize = 8;
    /// Sans I, O, 0 ni 1, que l'on confond en recopiant un code.
    pub const CODE_ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
}

/// Échange d'un jeton Spotify contre une session. Le jeton sert une fois, à
/// prouver l'identité, et le serveur ne le garde pas.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoginRequest {
    pub protocol: u32,
    pub spotify_token: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoginResponse {
    pub session: String,
}
