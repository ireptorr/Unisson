use serde::{Deserialize, Serialize};

use crate::model::is_code;
use crate::{MessageBody, Track};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMessage {
    /// Mesure l'écart d'horloge avec le serveur ; `at` revient tel quel.
    Ping {
        at: u64,
    },
    /// `None` quand plus rien n'est chargé dans le lecteur.
    SetActivity {
        track: Option<Track>,
        playing: bool,
    },
    SetSharing {
        enabled: bool,
    },
    AddFriend {
        code: String,
    },
    AcceptFriend {
        user: String,
    },
    /// Refuse ou annule une demande, ou retire un ami.
    RemoveFriend {
        user: String,
    },
    RenewFriendCode,
    SendMessage {
        to: String,
        body: MessageBody,
    },
    MarkRead {
        friend: String,
        up_to: i64,
    },
    /// Page de messages plus anciens que `before`, ou les derniers.
    History {
        friend: String,
        before: Option<i64>,
    },
    CreateJam {
        track: Option<Track>,
        position_ms: u64,
        paused: bool,
    },
    JoinJam {
        code: String,
    },
    LeaveJam,
    Jam {
        action: JamAction,
    },
    /// Efface le compte, les amitiés et les messages.
    DeleteAccount,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum JamAction {
    Play { track: Track },
    Pause,
    Resume,
    Seek { position_ms: u64 },
    Next,
    Enqueue { track: Track },
    Dequeue { entry: u64 },
    GuestsControl { enabled: bool },
    Kick { user: String },
}

impl ClientMessage {
    /// Contrôle de forme, fait par le serveur avant tout traitement.
    pub fn is_valid(&self) -> bool {
        match self {
            Self::SetActivity { track, .. } | Self::CreateJam { track, .. } => track.as_ref().is_none_or(Track::is_valid),
            Self::SendMessage { body, .. } => body.is_valid(),
            Self::AddFriend { code } | Self::JoinJam { code } => is_code(code),
            Self::Jam { action: JamAction::Play { track } | JamAction::Enqueue { track } } => track.is_valid(),
            _ => true,
        }
    }
}
