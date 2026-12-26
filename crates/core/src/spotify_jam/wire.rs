//! Les messages de Spotify tels qu'ils circulent : du protobuf, dont Spotify ne publie pas la description.
//!
//! Les numéros de champs viennent de l'étude de [Myspoti](https://github.com/kota-zo/myspoti), sans son code.
//! Seuls les champs utiles sont déclarés. Ceux dont seule la présence compte restent en octets bruts.

use prost::Message;

pub const LATEST: &str = "/speechless/v1/retrieve/chats-share-set/latest";
pub const HISTORY: &str = "/speechless/v1/retrieve/hierarchy";
pub const REACHABLE: &str = "/speechless/v1/can-message-users";
pub const SUBMIT: &str = "/speechless/v1/submit/request";

/// Conversation entre deux personnes, par opposition à un groupe.
pub const DIRECT: u64 = 1;
pub const GROUP: u64 = 2;
pub const NEWEST_FIRST: u64 = 2;
/// Demande de conversation reçue, pas encore acceptée.
pub const ASKED_BY_THEM: u64 = 2;
pub const ASKED_BY_ME: u64 = 3;
pub const ACCEPT: u64 = 2;
pub const REJECT: u64 = 4;

#[derive(Clone, PartialEq, Message)]
pub struct Id {
    #[prost(string, tag = "1")]
    pub value: String,
}

#[derive(Clone, PartialEq, Message)]
pub struct LatestAsk {
    #[prost(uint64, tag = "1")]
    pub order: u64,
    #[prost(uint64, tag = "2")]
    pub limit: u64,
}

#[derive(Clone, PartialEq, Message)]
pub struct LatestAnswer {
    #[prost(message, repeated, tag = "1")]
    pub chats: Vec<LatestChat>,
}

#[derive(Clone, PartialEq, Message)]
pub struct LatestChat {
    #[prost(message, optional, tag = "1")]
    pub chat: Option<Chat>,
    #[prost(message, optional, tag = "2")]
    pub last: Option<Node>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Chat {
    #[prost(message, optional, tag = "1")]
    pub id: Option<Id>,
    #[prost(message, optional, tag = "2")]
    pub people: Option<People>,
    #[prost(message, optional, tag = "3")]
    pub seen: Option<Seen>,
    #[prost(message, optional, tag = "4")]
    pub about: Option<About>,
    #[prost(message, optional, tag = "5")]
    pub group: Option<Group>,
}

#[derive(Clone, PartialEq, Message)]
pub struct People {
    #[prost(string, repeated, tag = "2")]
    pub users: Vec<String>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Seen {
    #[prost(uint64, tag = "2")]
    pub all: u64,
}

#[derive(Clone, PartialEq, Message)]
pub struct About {
    #[prost(uint64, tag = "2")]
    pub status: u64,
    #[prost(uint64, tag = "3")]
    pub mine: u64,
    #[prost(uint64, tag = "5")]
    pub kind: u64,
    #[prost(message, optional, tag = "9")]
    pub request: Option<Phase>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Phase {
    #[prost(uint64, tag = "1")]
    pub value: u64,
}

#[derive(Clone, PartialEq, Message)]
pub struct Group {
    #[prost(string, tag = "1")]
    pub name: String,
    #[prost(message, repeated, tag = "2")]
    pub members: Vec<Id>,
}

/// Un message, une réaction ou un événement.
#[derive(Clone, PartialEq, Message)]
pub struct Node {
    #[prost(message, optional, tag = "1")]
    pub id: Option<Id>,
    #[prost(message, repeated, tag = "3")]
    pub children: Vec<Node>,
    #[prost(bytes = "vec", optional, tag = "5")]
    pub moderation: Option<Vec<u8>>,
    #[prost(message, optional, tag = "6")]
    pub origin: Option<Origin>,
    #[prost(message, optional, tag = "8")]
    pub payload: Option<Payload>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Origin {
    #[prost(string, tag = "1")]
    pub author: String,
    #[prost(message, optional, tag = "2")]
    pub moment: Option<Moment>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Moment {
    #[prost(message, optional, tag = "1")]
    pub time: Option<Time>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Time {
    #[prost(uint64, tag = "1")]
    pub seconds: u64,
    #[prost(uint64, tag = "2")]
    pub nanos: u64,
}

#[derive(Clone, PartialEq, Message)]
pub struct Payload {
    #[prost(message, optional, tag = "1")]
    pub content: Option<Content>,
    #[prost(message, optional, tag = "2")]
    pub activity: Option<Activity>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Content {
    #[prost(message, optional, tag = "1")]
    pub text: Option<Id>,
    #[prost(message, optional, tag = "2")]
    pub share: Option<Id>,
    #[prost(message, optional, tag = "3")]
    pub other_share: Option<Id>,
    #[prost(bytes = "vec", optional, tag = "4")]
    pub invitation: Option<Vec<u8>>,
    #[prost(bytes = "vec", optional, tag = "5")]
    pub event: Option<Vec<u8>>,
    #[prost(bytes = "vec", optional, tag = "6")]
    pub media: Option<Vec<u8>>,
    #[prost(bytes = "vec", optional, tag = "8")]
    pub card: Option<Vec<u8>>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Activity {
    #[prost(message, optional, tag = "1")]
    pub reaction: Option<Reaction>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Reaction {
    #[prost(string, tag = "3")]
    pub emoji: String,
}

#[derive(Clone, PartialEq, Message)]
pub struct HistoryAsk {
    #[prost(string, tag = "1")]
    pub chat: String,
    #[prost(uint64, tag = "3")]
    pub limit: u64,
    #[prost(uint64, tag = "5")]
    pub order: u64,
}

#[derive(Clone, PartialEq, Message)]
pub struct HistoryAnswer {
    #[prost(message, repeated, tag = "2")]
    pub nodes: Vec<Node>,
}

#[derive(Clone, PartialEq, Message)]
pub struct ReachableAsk {
    #[prost(string, repeated, tag = "1")]
    pub users: Vec<String>,
    #[prost(uint64, tag = "2")]
    pub direct_only: u64,
}

#[derive(Clone, PartialEq, Message)]
pub struct ReachableAnswer {
    #[prost(message, repeated, tag = "2")]
    pub users: Vec<Reachable>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Reachable {
    #[prost(string, tag = "1")]
    pub user: String,
    #[prost(message, optional, tag = "2")]
    pub known: Option<KnownChats>,
}

#[derive(Clone, PartialEq, Message)]
pub struct KnownChats {
    #[prost(message, repeated, tag = "1")]
    pub chats: Vec<KnownChat>,
}

#[derive(Clone, PartialEq, Message)]
pub struct KnownChat {
    #[prost(message, optional, tag = "1")]
    pub id: Option<Id>,
    #[prost(uint64, tag = "2")]
    pub kind: u64,
}

/// L'enveloppe de tout ce qui change quelque chose. Un seul des trois champs d'[`Order`] à la fois.
#[derive(Clone, PartialEq, Message)]
pub struct Submit {
    #[prost(message, optional, tag = "1")]
    pub order: Option<Order>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Order {
    #[prost(message, optional, tag = "1")]
    pub chat: Option<ChatOrder>,
    #[prost(message, optional, tag = "2")]
    pub message: Option<MessageOrder>,
    #[prost(message, optional, tag = "3")]
    pub reading: Option<ReadingOrder>,
}

#[derive(Clone, PartialEq, Message)]
pub struct ChatOrder {
    #[prost(message, optional, tag = "4")]
    pub answer: Option<Answer>,
    #[prost(message, optional, tag = "8")]
    pub create: Option<Create>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Answer {
    #[prost(string, tag = "1")]
    pub chat: String,
    #[prost(uint64, tag = "2")]
    pub choice: u64,
}

#[derive(Clone, PartialEq, Message)]
pub struct Create {
    #[prost(uint64, tag = "1")]
    pub kind: u64,
    #[prost(string, repeated, tag = "2")]
    pub users: Vec<String>,
}

#[derive(Clone, PartialEq, Message)]
pub struct MessageOrder {
    #[prost(message, optional, tag = "1")]
    pub add: Option<Add>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Add {
    #[prost(string, tag = "1")]
    pub chat: String,
    #[prost(message, optional, tag = "2")]
    pub content: Option<Content>,
}

#[derive(Clone, PartialEq, Message)]
pub struct ReadingOrder {
    #[prost(message, optional, tag = "2")]
    pub read: Option<Read>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Read {
    #[prost(string, tag = "1")]
    pub chat: String,
    #[prost(message, optional, tag = "2")]
    pub mark: Option<Mark>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Mark {
    #[prost(uint64, tag = "3")]
    pub seen: u64,
}

/// Réponse à une création : la conversation ouverte.
#[derive(Clone, PartialEq, Message)]
pub struct Created {
    #[prost(message, optional, tag = "1")]
    pub chat: Option<Chat>,
}

/// Numéros des champs présents dans un message laissé brut.
pub fn fields(mut raw: &[u8]) -> Vec<u32> {
    use prost::encoding::{DecodeContext, decode_key, skip_field};
    let mut found = Vec::new();
    while !raw.is_empty() {
        let Ok((tag, kind)) = decode_key(&mut raw) else { break };
        found.push(tag);
        if skip_field(kind, tag, &mut raw, DecodeContext::default()).is_err() {
            break;
        }
    }
    found
}
