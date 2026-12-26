use serde::{Deserialize, Serialize};

use crate::{Conversation, Friend, JamState, Message, Profile};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
// `Ready` est gros mais n'est envoyé qu'une fois par connexion.
#[allow(clippy::large_enum_variant)]
pub enum ServerMessage {
    /// Premier message de la connexion : tout l'état social d'un coup.
    Ready {
        me: Profile,
        friend_code: String,
        sharing: bool,
        friends: Vec<Friend>,
        /// Demandes reçues, à accepter ou refuser.
        incoming: Vec<Profile>,
        /// Demandes envoyées, en attente.
        outgoing: Vec<Profile>,
        conversations: Vec<Conversation>,
        jam: Option<JamState>,
        now: u64,
    },
    Pong {
        at: u64,
        now: u64,
    },
    Settings {
        friend_code: String,
        sharing: bool,
    },
    /// Listes complètes après une demande, une acceptation ou un retrait.
    Friends {
        friends: Vec<Friend>,
        incoming: Vec<Profile>,
        outgoing: Vec<Profile>,
    },
    /// Un seul ami a changé : présence ou écoute.
    FriendUpdate {
        friend: Friend,
    },
    Message {
        message: Message,
    },
    Read {
        friend: String,
        up_to: i64,
    },
    History {
        friend: String,
        messages: Vec<Message>,
        more: bool,
    },
    /// `None` quand on n'est plus dans un jam.
    Jam {
        jam: Option<JamState>,
    },
    Deleted,
    Error {
        code: ErrorCode,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    Invalid,
    TooFast,
    Unauthorized,
    OutdatedClient,
    SpotifyUnreachable,
    UnknownCode,
    OwnCode,
    AlreadyFriends,
    NotFriends,
    TooManyFriends,
    NotInJam,
    JamFull,
    QueueFull,
    HostOnly,
    Internal,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_forme_json_est_stable() {
        let json = |message: &ServerMessage| serde_json::to_string(message).unwrap();
        assert_eq!(json(&ServerMessage::Error { code: ErrorCode::HostOnly }), r#"{"type":"error","code":"host_only"}"#);
        assert_eq!(json(&ServerMessage::Pong { at: 1, now: 2 }), r#"{"type":"pong","at":1,"now":2}"#);
        let action: crate::ClientMessage = serde_json::from_str(r#"{"type":"jam","action":{"do":"seek","position_ms":5}}"#).unwrap();
        assert_eq!(action, crate::ClientMessage::Jam { action: crate::JamAction::Seek { position_ms: 5 } });
    }
}
