//! Les messages privés de Spotify : on y écrit à des gens qui n'ont que son application.

use std::collections::HashSet;

use tokio::time::{Duration, Instant};

use super::wire::{self, Id};
use super::{Jams, friends};
use crate::conductor::Input;
use crate::spotify::{Error, Result};

const REFRESH_CHATS: Duration = Duration::from_secs(30);
/// Seulement pour la conversation affichée.
const REFRESH_OPEN: Duration = Duration::from_secs(6);
const MOST_CHATS: u64 = 50;
const HISTORY: u64 = 60;
/// Supprimée, annulée, refusée ou bloquée.
const CLOSED: std::ops::RangeInclusive<u64> = 3..=6;
/// Effacée ou quittée par nous.
const GONE: std::ops::RangeInclusive<u64> = 6..=7;

#[derive(Debug, Clone, Default, PartialEq)]
pub enum Chats {
    #[default]
    Loading,
    Failed,
    /// La plus récente d'abord.
    Known(Vec<Chat>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chat {
    pub id: String,
    /// Nom de la personne, ou du groupe.
    pub name: String,
    pub image: Option<String>,
    /// La personne en face. `None` pour un groupe.
    pub user: Option<String>,
    pub unread: bool,
    pub request: Request,
    pub last: Option<ChatMessage>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Request {
    #[default]
    None,
    /// Quelqu'un attend notre accord pour nous écrire.
    Received,
    Sent,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatMessage {
    pub id: String,
    pub author: String,
    pub mine: bool,
    /// En millisecondes depuis 1970.
    pub at: u64,
    pub body: ChatBody,
    pub reactions: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatBody {
    Text(String),
    /// Titre, album, playlist… `name` est vide quand Spotify ne l'a pas donné.
    Share {
        uri: String,
        name: String,
        detail: String,
    },
    /// Image, événement ou carte : se voit dans l'application de Spotify.
    Elsewhere,
    Deleted,
}

/// La conversation affichée.
#[derive(Debug, Clone, PartialEq)]
pub struct OpenChat {
    pub target: ChatTarget,
    /// Connu dès que la conversation existe chez Spotify.
    pub id: Option<String>,
    pub name: String,
    pub image: Option<String>,
    /// La plus ancienne d'abord. `None` tant qu'elle charge.
    pub messages: Option<Vec<ChatMessage>>,
    pub failed: bool,
    /// Texte que Spotify n'a pas pris, à remettre dans le champ. Le numéro distingue deux échecs de suite.
    pub unsent: Option<(u64, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatTarget {
    Chat(String),
    /// Quelqu'un à qui l'on n'a peut-être jamais écrit.
    Person(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatAsk {
    Show(ChatTarget),
    Close,
    Say(String),
    /// Envoie un titre sans ouvrir la conversation.
    Share {
        to: ChatTarget,
        uri: String,
    },
    /// La conversation affichée est vraiment regardée.
    Seen,
    Answer {
        chat: String,
        accept: bool,
    },
}

/// Ce que garde la tâche entre deux lectures.
pub(super) struct Reading {
    pub next_list: Instant,
    pub next_open: Instant,
    failures: u64,
    /// Rien n'est annoncé à la première lecture.
    announced: Option<u64>,
}

impl Reading {
    pub fn new() -> Self {
        Self { next_list: Instant::now(), next_open: Instant::now(), failures: 0, announced: None }
    }

    pub fn reset(&mut self) {
        *self = Self::new();
    }
}

fn text_of(id: Option<Id>) -> Option<String> {
    id.map(|id| id.value).filter(|text| !text.trim().is_empty())
}

/// Un message affichable. Les accusés de lecture et ce qui a été masqué donnent `None`.
fn message(node: wire::Node, me: &str) -> Option<ChatMessage> {
    let id = text_of(node.id)?;
    let origin = node.origin.unwrap_or_default();
    let time = origin.moment.and_then(|moment| moment.time).unwrap_or_default();
    let moderation = node.moderation.as_deref().map(wire::fields).unwrap_or_default();
    let body = if moderation.iter().any(|field| (4..=5).contains(field)) {
        ChatBody::Deleted
    } else if moderation.iter().any(|field| (2..=3).contains(field)) {
        return None;
    } else {
        let content = node.payload?.content?;
        let share = text_of(content.share).or_else(|| text_of(content.other_share)).filter(|uri| uri.starts_with("spotify:"));
        if let Some(text) = text_of(content.text) {
            ChatBody::Text(text)
        } else if let Some(uri) = share {
            // Le reste de l'adresse ne sert qu'aux statistiques de Spotify.
            let uri = uri.split('?').next().unwrap_or_default().to_owned();
            ChatBody::Share { uri, name: String::new(), detail: String::new() }
        } else if [content.invitation, content.event, content.media, content.card].iter().any(Option::is_some) {
            ChatBody::Elsewhere
        } else {
            return None;
        }
    };
    let emoji = |child: wire::Node| {
        let gone = child.moderation.as_deref().map(wire::fields).is_some_and(|fields| fields.iter().any(|field| (2..=5).contains(field)));
        let reaction = child.payload?.activity?.reaction?.emoji;
        (!gone && !reaction.is_empty()).then_some(reaction)
    };
    Some(ChatMessage {
        id,
        mine: origin.author == me,
        author: origin.author,
        at: time.seconds.saturating_mul(1000).saturating_add(time.nanos / 1_000_000),
        body,
        reactions: node.children.into_iter().filter_map(emoji).collect(),
    })
}

/// Une conversation, avec les identifiants des autres à la place de leurs noms.
fn chat(entry: wire::LatestChat, me: &str) -> Option<(Chat, Vec<String>)> {
    let raw = entry.chat?;
    let about = raw.about.unwrap_or_default();
    if CLOSED.contains(&about.status) || GONE.contains(&about.mine) {
        return None;
    }
    let group = raw.group.unwrap_or_default();
    let mut others: Vec<String> = group.members.into_iter().map(|member| member.value).collect();
    if others.is_empty() {
        others = raw.people.unwrap_or_default().users;
    }
    others.retain(|user| user != me && !user.is_empty());
    let last = entry.last.and_then(|node| message(node, me));
    let chat = Chat {
        id: text_of(raw.id)?,
        name: group.name.trim().to_owned(),
        image: None,
        user: if about.kind == wire::GROUP { None } else { others.first().cloned() },
        // Notre propre message n'est jamais à lire.
        unread: raw.seen.unwrap_or_default().all != 1 && last.as_ref().is_some_and(|last| !last.mine),
        request: match about.request.unwrap_or_default().value {
            wire::ASKED_BY_THEM => Request::Received,
            wire::ASKED_BY_ME => Request::Sent,
            _ => Request::None,
        },
        last,
    };
    Some((chat, others))
}

pub fn preview(message: &ChatMessage) -> String {
    let words = match &message.body {
        ChatBody::Text(text) => text.replace('\n', " "),
        ChatBody::Share { name, .. } if name.is_empty() => "A partagé de la musique".to_owned(),
        ChatBody::Share { name, .. } => format!("A partagé « {name} »"),
        ChatBody::Elsewhere => "À voir dans l'appli Spotify".to_owned(),
        ChatBody::Deleted => "Message supprimé".to_owned(),
    };
    if message.mine { format!("Toi : {words}") } else { words }
}

fn order(order: wire::Order) -> wire::Submit {
    wire::Submit { order: Some(order) }
}

fn add(chat: &str, content: wire::Content) -> wire::Submit {
    let add = wire::Add { chat: chat.to_owned(), content: Some(content) };
    order(wire::Order { message: Some(wire::MessageOrder { add: Some(add) }), ..Default::default() })
}

/// Pourquoi un message n'est pas parti.
fn refusal(error: &Error) -> &'static str {
    match error {
        Error::Forbidden | Error::Refused | Error::NotFound | Error::Unexpected(400..500) => {
            "Spotify refuse : partage d'abord un Jam ou une playlist avec cette personne."
        }
        Error::RateLimited(_) => "Spotify demande une pause. Réessaie dans une minute.",
        Error::Network(_) => "Connexion impossible. Regarde si ton message est parti avant de le renvoyer.",
        _ => "Spotify n'a pas pris ton message.",
    }
}

impl Jams {
    pub(super) async fn chat(&mut self, ask: ChatAsk) -> Result<()> {
        match ask {
            ChatAsk::Show(target) => self.show_chat(target).await,
            ChatAsk::Close => {
                self.publish(super::SpotifyJam { chat: None, ..self.shown.clone() });
                Ok(())
            }
            ChatAsk::Say(text) => self.say(text).await,
            ChatAsk::Share { to, uri } => {
                let sent = match self.reach(&to).await {
                    Ok(chat) => {
                        let content = wire::Content { share: Some(Id { value: uri }), ..Default::default() };
                        self.door.post_proto(wire::SUBMIT, &add(&chat, content)).await.map(drop)
                    }
                    Err(error) => Err(error),
                };
                if let Err(error) = sent {
                    return self.not_sent(error);
                }
                self.notify("Titre envoyé.");
                self.reading.next_open = Instant::now();
                self.reading.next_list = Instant::now();
                Ok(())
            }
            ChatAsk::Seen => self.seen().await,
            ChatAsk::Answer { chat, accept } => {
                let answer = wire::Answer { chat, choice: if accept { wire::ACCEPT } else { wire::REJECT } };
                let request = wire::Order { chat: Some(wire::ChatOrder { answer: Some(answer), create: None }), ..Default::default() };
                if let Err(error) = self.door.post_proto(wire::SUBMIT, &order(request)).await {
                    tracing::warn!(%error, "demande de conversation sans réponse");
                    self.notify("Spotify n'a pas enregistré ta réponse.");
                }
                self.refresh_chats().await
            }
        }
    }

    async fn show_chat(&mut self, target: ChatTarget) -> Result<()> {
        let known = match &self.shown.chats {
            Chats::Known(chats) => chats.iter().find(|chat| match &target {
                ChatTarget::Chat(id) => chat.id == *id,
                ChatTarget::Person(user) => chat.user.as_ref() == Some(user),
            }),
            _ => None,
        }
        .cloned();
        let mut open = OpenChat {
            id: known.as_ref().map(|chat| chat.id.clone()),
            name: known.as_ref().map(|chat| chat.name.clone()).unwrap_or_default(),
            image: known.and_then(|chat| chat.image),
            target: target.clone(),
            messages: None,
            failed: false,
            unsent: None,
        };
        if let ChatTarget::Person(user) = &target
            && open.id.is_none()
        {
            let person = self.person(user).await;
            open.name = person.name.unwrap_or_else(|| user.clone());
            open.image = person.image_url.filter(|url| url.starts_with("https://"));
            self.publish(super::SpotifyJam { chat: Some(open.clone()), ..self.shown.clone() });
            match self.existing(user).await {
                Ok(Some(id)) => open.id = Some(id),
                // Rien n'est créé avant le premier message : ouvrir cette page n'écrit à personne.
                Ok(None) => open.messages = Some(Vec::new()),
                Err(Error::LoggedOut) => return Err(Error::LoggedOut),
                Err(error) => {
                    tracing::warn!(%error, "conversation non trouvée");
                    open.failed = true;
                }
            }
        }
        self.publish(super::SpotifyJam { chat: Some(open), ..self.shown.clone() });
        self.refresh_open().await
    }

    /// La conversation déjà ouverte avec quelqu'un, même vide.
    async fn existing(&mut self, user: &str) -> Result<Option<String>> {
        let ask = wire::ReachableAsk { users: vec![user.to_owned()], direct_only: 1 };
        let answer: wire::ReachableAnswer = decode(&self.door.post_proto(wire::REACHABLE, &ask).await?)?;
        let chats =
            answer.users.into_iter().filter(|entry| entry.user == user).filter_map(|entry| entry.known).flat_map(|known| known.chats);
        Ok(chats.filter(|chat| chat.kind == wire::DIRECT).find_map(|chat| text_of(chat.id)))
    }

    /// L'identifiant d'une conversation où écrire, créée s'il le faut.
    async fn reach(&mut self, target: &ChatTarget) -> Result<String> {
        let user = match target {
            ChatTarget::Chat(id) => return Ok(id.clone()),
            ChatTarget::Person(user) => user,
        };
        if let Some(id) = self.existing(user).await? {
            return Ok(id);
        }
        let create = wire::Create { kind: wire::DIRECT, users: vec![user.clone()] };
        let request = wire::Order { chat: Some(wire::ChatOrder { create: Some(create), answer: None }), ..Default::default() };
        let created: wire::Created = decode(&self.door.post_proto(wire::SUBMIT, &order(request)).await?)?;
        created.chat.and_then(|chat| text_of(chat.id)).ok_or(Error::Unexpected(200))
    }

    async fn say(&mut self, text: String) -> Result<()> {
        let Some(open) = self.shown.chat.clone() else { return Ok(()) };
        let sent = match open.id.clone() {
            Some(id) => Ok(id),
            None => self.reach(&open.target).await,
        };
        let sent = match sent {
            Ok(chat) => {
                // Un second essai ne doit pas ouvrir une seconde conversation.
                self.change_open(|open| open.id = Some(chat.clone()));
                let content = wire::Content { text: Some(Id { value: text.clone() }), ..Default::default() };
                self.door.post_proto(wire::SUBMIT, &add(&chat, content)).await.map(drop)
            }
            Err(error) => Err(error),
        };
        if let Err(error) = sent {
            self.reading.failures += 1;
            let number = self.reading.failures;
            self.change_open(|open| open.unsent = Some((number, text)));
            return self.not_sent(error);
        }
        self.reading.next_list = Instant::now();
        self.refresh_open().await
    }

    fn not_sent(&self, error: Error) -> Result<()> {
        tracing::warn!(%error, "message non envoyé");
        if matches!(error, Error::LoggedOut) {
            return Err(error);
        }
        self.notify(refusal(&error));
        Ok(())
    }

    async fn seen(&mut self) -> Result<()> {
        let Some(id) = self.shown.chat.as_ref().and_then(|open| open.id.clone()) else { return Ok(()) };
        if !matches!(&self.shown.chats, Chats::Known(chats) if chats.iter().any(|chat| chat.id == id && chat.unread)) {
            return Ok(());
        }
        let read = wire::Read { chat: id.clone(), mark: Some(wire::Mark { seen: 1 }) };
        let request = wire::Order { reading: Some(wire::ReadingOrder { read: Some(read) }), ..Default::default() };
        if let Err(error) = self.door.post_proto(wire::SUBMIT, &order(request)).await {
            tracing::warn!(%error, "lecture non signalée");
        }
        let mut next = self.shown.clone();
        if let Chats::Known(chats) = &mut next.chats {
            chats.iter_mut().filter(|chat| chat.id == id).for_each(|chat| chat.unread = false);
        }
        self.publish(next);
        Ok(())
    }

    fn change_open(&mut self, change: impl FnOnce(&mut OpenChat)) {
        let mut next = self.shown.clone();
        if let Some(open) = &mut next.chat {
            change(open);
            self.publish(next);
        }
    }

    pub(super) async fn refresh_open(&mut self) -> Result<()> {
        self.reading.next_open = Instant::now() + REFRESH_OPEN;
        let Some(id) = self.shown.chat.as_ref().and_then(|open| open.id.clone()) else { return Ok(()) };
        let me = self.door.me().await?;
        let ask = wire::HistoryAsk { chat: id, limit: HISTORY, order: wire::NEWEST_FIRST };
        let answer = self.door.post_proto(wire::HISTORY, &ask).await.and_then(|bytes| decode::<wire::HistoryAnswer>(&bytes));
        let nodes = match answer {
            Ok(answer) => answer.nodes,
            Err(Error::LoggedOut) => return Err(Error::LoggedOut),
            Err(error) => {
                tracing::warn!(%error, "conversation non lue");
                self.change_open(|open| open.failed = open.messages.is_none());
                return Ok(());
            }
        };
        let mut messages: Vec<ChatMessage> = nodes.into_iter().rev().filter_map(|node| message(node, &me)).collect();
        messages.sort_by_key(|message| message.at);
        self.learn(authors(&messages), shares(&messages)).await;
        for message in &mut messages {
            self.name_message(message).await;
        }
        self.change_open(|open| {
            open.failed = false;
            open.messages = Some(messages);
        });
        Ok(())
    }

    /// Remplace les identifiants par des noms.
    async fn name_message(&mut self, message: &mut ChatMessage) {
        if !message.mine && !message.author.is_empty() {
            message.author = self.person(&message.author.clone()).await.name.unwrap_or_else(|| message.author.clone());
        }
        if let ChatBody::Share { uri, name, detail } = &mut message.body
            && friends::song_path(uri).is_some()
        {
            let song = self.song(uri).await;
            *name = song.name.clone();
            *detail = song.artists();
        }
    }

    pub(super) async fn refresh_chats(&mut self) -> Result<()> {
        self.reading.next_list = Instant::now() + REFRESH_CHATS;
        let me = self.door.me().await?;
        let ask = wire::LatestAsk { order: wire::NEWEST_FIRST, limit: MOST_CHATS };
        let answer = self.door.post_proto(wire::LATEST, &ask).await.and_then(|bytes| decode::<wire::LatestAnswer>(&bytes));
        let raw = match answer {
            Ok(answer) => answer.chats,
            Err(Error::LoggedOut) => return Err(Error::LoggedOut),
            Err(error) => {
                tracing::warn!(%error, "messages Spotify non lus");
                if !matches!(self.shown.chats, Chats::Known(_)) {
                    self.publish(super::SpotifyJam { chats: Chats::Failed, ..self.shown.clone() });
                }
                return Ok(());
            }
        };
        let raw: Vec<_> = raw.into_iter().filter_map(|entry| chat(entry, &me)).collect();
        let last = || raw.iter().filter_map(|(chat, _)| chat.last.as_ref());
        let people = raw.iter().flat_map(|(_, others)| others.iter().take(4).cloned()).chain(authors(last())).collect();
        self.learn(people, shares(last())).await;
        let mut chats = Vec::new();
        for (mut chat, others) in raw {
            let mut names = Vec::new();
            for user in others.iter().take(4) {
                let person = self.person(user).await;
                if chat.user.is_some() {
                    chat.image = person.image_url.filter(|url| url.starts_with("https://"));
                }
                names.push(person.name.unwrap_or_else(|| user.clone()));
            }
            if chat.name.is_empty() {
                chat.name = if names.is_empty() { "Conversation".to_owned() } else { names.join(", ") };
            }
            if let Some(last) = &mut chat.last {
                self.name_message(last).await;
            }
            chats.push(chat);
        }
        chats.sort_by_key(|chat| std::cmp::Reverse(chat.last.as_ref().map_or(0, |last| last.at)));
        if self.reading.announced.is_none() {
            tracing::info!(count = chats.len(), "messages Spotify lus");
        }
        self.announce(&chats);
        self.publish(super::SpotifyJam { chats: Chats::Known(chats), ..self.shown.clone() });
        Ok(())
    }

    /// Annonce ce qui vient d'arriver ailleurs que dans la conversation affichée.
    fn announce(&mut self, chats: &[Chat]) {
        let open = self.shown.chat.as_ref().and_then(|open| open.id.as_ref());
        let newest = chats.iter().filter_map(|chat| chat.last.as_ref()).map(|last| last.at).max().unwrap_or(0);
        if let Some(before) = self.reading.announced {
            for chat in chats.iter().filter(|chat| chat.unread && Some(&chat.id) != open) {
                if let Some(last) = chat.last.as_ref().filter(|last| last.at > before) {
                    let _ = self.inputs.send(Input::Notice(format!("{} : {}", chat.name, preview(last))));
                }
            }
        }
        self.reading.announced = Some(newest.max(self.reading.announced.unwrap_or(0)));
    }
}

fn authors<'a>(messages: impl IntoIterator<Item = &'a ChatMessage>) -> HashSet<String> {
    messages.into_iter().filter(|message| !message.mine && !message.author.is_empty()).map(|message| message.author.clone()).collect()
}

fn shares<'a>(messages: impl IntoIterator<Item = &'a ChatMessage>) -> HashSet<String> {
    let share = |message: &ChatMessage| match &message.body {
        ChatBody::Share { uri, .. } => Some(uri.clone()),
        _ => None,
    };
    messages.into_iter().filter_map(share).collect()
}

fn decode<T: prost::Message + Default>(bytes: &[u8]) -> Result<T> {
    T::decode(bytes).map_err(|error| {
        tracing::warn!(%error, "message Spotify illisible");
        Error::Unexpected(200)
    })
}

#[cfg(test)]
mod tests {
    use prost::Message as _;

    use super::*;

    /// Écrit à la main, pour ne pas vérifier nos numéros de champs avec eux-mêmes.
    #[test]
    fn un_message_part_dans_la_forme_attendue() {
        let content = wire::Content { text: Some(Id { value: "yo".to_owned() }), ..Default::default() };
        let expected = [
            0x0a, 0x0f, // ordre
            0x12, 0x0d, // message
            0x0a, 0x0b, // ajout
            0x0a, 0x01, b'c', // conversation
            0x12, 0x06, // contenu
            0x0a, 0x04, // texte
            0x0a, 0x02, b'y', b'o',
        ];
        assert_eq!(add("c", content).encode_to_vec(), expected);
    }

    #[test]
    fn lit_un_message_supprime_masque_ou_inconnu() {
        let node = |moderation: Option<&[u8]>, content| wire::Node {
            id: Some(Id { value: "1".to_owned() }),
            moderation: moderation.map(<[u8]>::to_vec),
            origin: Some(wire::Origin { author: "tom".to_owned(), moment: None }),
            payload: Some(wire::Payload { content, activity: None }),
            children: Vec::new(),
        };
        let text = Some(wire::Content { text: Some(Id { value: "salut".to_owned() }), ..Default::default() });
        let body = |moderation, content| message(node(moderation, content), "lea").map(|message| message.body);
        assert_eq!(body(None, text.clone()), Some(ChatBody::Text("salut".to_owned())));
        // Champ 5 présent, en message vide puis en nombre.
        assert_eq!(body(Some(&[0x2a, 0x00]), text.clone()), Some(ChatBody::Deleted));
        assert_eq!(body(Some(&[0x28, 0x01]), text.clone()), Some(ChatBody::Deleted));
        assert_eq!(body(Some(&[0x12, 0x00]), text), None);
        assert_eq!(body(None, Some(wire::Content { media: Some(vec![]), ..Default::default() })), Some(ChatBody::Elsewhere));
        assert_eq!(body(None, None), None);
    }
}
