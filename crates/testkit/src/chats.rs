//! La messagerie du faux Spotify.

use std::collections::HashSet;
use std::sync::Mutex;

use axum::http::StatusCode;
use prost::Message as _;
use unisson_core::spotify_jam::wire::{self, Id};

/// Quelqu'un à qui Spotify ne laisse pas écrire.
pub const UNREACHABLE: &str = "zoé";

struct Chat {
    id: String,
    users: Vec<String>,
    /// Qui a écrit en premier, tant que l'autre n'a pas accepté.
    asked_by: Option<String>,
    refused: bool,
    nodes: Vec<wire::Node>,
    seen: HashSet<String>,
}

#[derive(Default)]
pub struct Chats(Mutex<Vec<Chat>>);

fn id(value: &str) -> Option<Id> {
    Some(Id { value: value.to_owned() })
}

fn find<'a>(chats: &'a mut [Chat], me: &str, wanted: &str) -> Result<&'a mut Chat, StatusCode> {
    let found = chats.iter_mut().find(|chat| chat.id == wanted && chat.users.iter().any(|user| user == me));
    found.ok_or(StatusCode::NOT_FOUND)
}

impl Chat {
    fn add(&mut self, author: &str, content: wire::Content) {
        let now = std::time::UNIX_EPOCH.elapsed().unwrap();
        self.nodes.push(wire::Node {
            id: id(&format!("{}-{}", self.id, self.nodes.len())),
            origin: Some(wire::Origin {
                author: author.to_owned(),
                moment: Some(wire::Moment { time: Some(wire::Time { seconds: now.as_secs(), nanos: now.subsec_nanos().into() }) }),
            }),
            payload: Some(wire::Payload { content: Some(content), activity: None }),
            ..Default::default()
        });
        self.seen = HashSet::from([author.to_owned()]);
    }

    fn describe(&self, me: &str) -> wire::Chat {
        let phase = |by: &String| wire::Phase { value: if by == me { wire::ASKED_BY_ME } else { wire::ASKED_BY_THEM } };
        wire::Chat {
            id: id(&self.id),
            people: Some(wire::People { users: self.users.clone() }),
            seen: Some(wire::Seen { all: u64::from(self.seen.contains(me)) }),
            about: Some(wire::About {
                status: if self.refused { wire::REJECT } else { 1 },
                mine: 1,
                kind: wire::DIRECT,
                request: self.asked_by.as_ref().map(phase),
            }),
            group: None,
        }
    }
}

impl Chats {
    fn with<T>(&self, one: &str, other: &str, act: impl FnOnce(&mut Chat) -> T) -> T {
        let mut chats = self.0.lock().unwrap();
        let place = chats.iter().position(|chat| chat.users.iter().any(|user| user == one) && chat.users.iter().any(|user| user == other));
        let place = place.unwrap_or_else(|| {
            let id = format!("conversation{}", chats.len());
            chats.push(Chat {
                id,
                users: vec![one.to_owned(), other.to_owned()],
                asked_by: None,
                refused: false,
                nodes: Vec::new(),
                seen: HashSet::new(),
            });
            chats.len() - 1
        });
        act(&mut chats[place])
    }

    pub fn write(&self, from: &str, to: &str, content: wire::Content, request: bool) {
        self.with(from, to, |chat| {
            if request {
                chat.asked_by = Some(from.to_owned());
            }
            chat.add(from, content);
        });
    }

    pub fn react(&self, one: &str, other: &str, emoji: &str) {
        self.with(one, other, |chat| {
            let reaction = wire::Activity { reaction: Some(wire::Reaction { emoji: emoji.to_owned() }) };
            let payload = Some(wire::Payload { content: None, activity: Some(reaction) });
            chat.nodes.last_mut().unwrap().children.push(wire::Node { payload, ..Default::default() });
        });
    }

    /// Ce que deux personnes se sont écrit : textes et adresses partagées, avec leur auteur.
    pub fn between(&self, one: &str, other: &str) -> Vec<(String, String)> {
        let chats = self.0.lock().unwrap();
        let chat = chats.iter().find(|chat| [one, other].iter().all(|user| chat.users.iter().any(|known| known == user)));
        let line = |node: &wire::Node| {
            let content = node.payload.clone().unwrap().content.unwrap();
            (node.origin.clone().unwrap().author, content.text.or(content.share).unwrap().value)
        };
        chat.map(|chat| chat.nodes.iter().map(line).collect()).unwrap_or_default()
    }

    pub fn count(&self) -> usize {
        self.0.lock().unwrap().len()
    }

    pub fn seen_by(&self, one: &str, other: &str) -> bool {
        self.with(one, other, |chat| chat.seen.contains(one))
    }

    pub fn answer(&self, me: &str, path: &str, body: &[u8]) -> Result<Vec<u8>, StatusCode> {
        const BAD: StatusCode = StatusCode::BAD_REQUEST;
        let mine = |chat: &&mut Chat| chat.users.iter().any(|user| user == me);
        let mut chats = self.0.lock().unwrap();
        match path {
            wire::LATEST => {
                let latest = |chat: &mut Chat| wire::LatestChat { chat: Some(chat.describe(me)), last: chat.nodes.last().cloned() };
                Ok(wire::LatestAnswer { chats: chats.iter_mut().filter(mine).map(latest).collect() }.encode_to_vec())
            }
            wire::HISTORY => {
                let ask = wire::HistoryAsk::decode(body).map_err(|_| BAD)?;
                let chat = chats.iter_mut().filter(mine).find(|chat| chat.id == ask.chat).ok_or(StatusCode::NOT_FOUND)?;
                Ok(wire::HistoryAnswer { nodes: chat.nodes.iter().rev().cloned().collect() }.encode_to_vec())
            }
            wire::REACHABLE => {
                let ask = wire::ReachableAsk::decode(body).map_err(|_| BAD)?;
                let known = |user: &String| {
                    let chats = chats.iter().filter(|chat| chat.users.contains(user) && chat.users.iter().any(|user| user == me));
                    let chats = chats.map(|chat| wire::KnownChat { id: id(&chat.id), kind: wire::DIRECT }).collect();
                    wire::Reachable { user: user.clone(), known: Some(wire::KnownChats { chats }) }
                };
                Ok(wire::ReachableAnswer { users: ask.users.iter().map(known).collect() }.encode_to_vec())
            }
            wire::SUBMIT => {
                let order = wire::Submit::decode(body).map_err(|_| BAD)?.order.ok_or(BAD)?;
                if let Some(create) = order.chat.as_ref().and_then(|chat| chat.create.as_ref()) {
                    let other = create.users.first().ok_or(BAD)?;
                    if other == UNREACHABLE {
                        return Err(StatusCode::FORBIDDEN);
                    }
                    drop(chats);
                    let chat = self.with(me, other, |chat| {
                        chat.asked_by = Some(me.to_owned());
                        chat.describe(me)
                    });
                    return Ok(wire::Created { chat: Some(chat) }.encode_to_vec());
                }
                if let Some(answer) = order.chat.and_then(|chat| chat.answer) {
                    let chat = find(&mut chats, me, &answer.chat)?;
                    chat.asked_by = None;
                    chat.refused = answer.choice == wire::REJECT;
                } else if let Some(add) = order.message.and_then(|message| message.add) {
                    find(&mut chats, me, &add.chat)?.add(me, add.content.ok_or(BAD)?);
                } else if let Some(read) = order.reading.and_then(|reading| reading.read) {
                    find(&mut chats, me, &read.chat)?.seen.insert(me.to_owned());
                } else {
                    return Err(BAD);
                }
                Ok(Vec::new())
            }
            _ => Err(StatusCode::NOT_FOUND),
        }
    }
}
