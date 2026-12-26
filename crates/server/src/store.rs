use std::path::Path;

use rusqlite::{Connection, OptionalExtension, Row, params};
use unisson_protocol::limits::HISTORY_PAGE;
use unisson_protocol::{Activity, Conversation, Message, MessageBody, Profile};

use crate::clock::now_ms;
use crate::identity::Verified;
use crate::token;

/// Une session qui n'a pas servi depuis six mois est oubliée.
const SESSION_LIFETIME_MS: i64 = 180 * 24 * 60 * 60 * 1000;

pub type Result<T> = rusqlite::Result<T>;

#[derive(Debug, Clone)]
pub struct User {
    pub profile: Profile,
    pub friend_code: String,
    pub sharing: bool,
    pub activity: Option<Activity>,
}

#[derive(Debug, Default)]
pub struct Relations {
    pub friends: Vec<User>,
    pub incoming: Vec<Profile>,
    pub outgoing: Vec<Profile>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Link {
    Friends,
    /// La demande vient de l'autre personne.
    Incoming,
    Outgoing,
    None,
}

pub struct Store {
    db: Connection,
}

const USER_COLUMNS: &str = "u.id, u.name, u.image, u.friend_code, u.sharing, u.activity";

fn read_user(row: &Row<'_>) -> Result<User> {
    let activity: Option<String> = row.get(5)?;
    Ok(User {
        profile: Profile { id: row.get(0)?, name: row.get(1)?, image: row.get(2)? },
        friend_code: row.get(3)?,
        sharing: row.get(4)?,
        activity: activity.and_then(|json| serde_json::from_str(&json).ok()),
    })
}

fn to_json(value: &impl serde::Serialize) -> Result<String> {
    serde_json::to_string(value).map_err(|error| rusqlite::Error::ToSqlConversionFailure(error.into()))
}

fn read_message(row: &Row<'_>) -> Result<Message> {
    let body: String = row.get(3)?;
    let body: MessageBody = serde_json::from_str(&body)
        .map_err(|error| rusqlite::Error::FromSqlConversionFailure(3, rusqlite::types::Type::Text, error.into()))?;
    let at: i64 = row.get(4)?;
    Ok(Message { id: row.get(0)?, from: row.get(1)?, to: row.get(2)?, body, at: at.unsigned_abs() })
}

fn now() -> i64 {
    i64::try_from(now_ms()).unwrap_or(i64::MAX)
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        Self::prepare(Connection::open(path)?)
    }

    #[cfg(test)]
    pub fn in_memory() -> Result<Self> {
        Self::prepare(Connection::open_in_memory()?)
    }

    fn prepare(db: Connection) -> Result<Self> {
        db.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA foreign_keys = ON; PRAGMA secure_delete = ON;")?;
        db.execute_batch(include_str!("schema.sql"))?;
        Ok(Self { db })
    }

    /// Crée le compte au premier passage, sinon rafraîchit son nom et sa photo.
    pub fn sign_in(&mut self, verified: &Verified) -> Result<String> {
        let tx = self.db.transaction()?;
        let user: String = tx.query_row(
            "INSERT INTO users (id, account, name, image, friend_code) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (account) DO UPDATE SET name = excluded.name, image = excluded.image
             RETURNING id",
            params![token::user_id(), verified.account, verified.name, verified.image, token::code()],
            |row| row.get(0),
        )?;
        let session = token::secret();
        tx.execute("DELETE FROM sessions WHERE used_at < ?1", [now() - SESSION_LIFETIME_MS])?;
        // Seule l'empreinte est gardée : une copie de la base n'ouvre aucune session.
        tx.execute("INSERT INTO sessions (token, user_id, used_at) VALUES (?1, ?2, ?3)", params![token::digest(&session), user, now()])?;
        tx.commit()?;
        Ok(session)
    }

    pub fn resume(&self, session: &str) -> Result<Option<String>> {
        self.db
            .query_row(
                "UPDATE sessions SET used_at = ?2 WHERE token = ?1 RETURNING user_id",
                params![token::digest(session), now()],
                |row| row.get(0),
            )
            .optional()
    }

    pub fn user(&self, id: &str) -> Result<Option<User>> {
        self.db.query_row(&format!("SELECT {USER_COLUMNS} FROM users u WHERE u.id = ?1"), [id], read_user).optional()
    }

    pub fn user_by_code(&self, code: &str) -> Result<Option<String>> {
        self.db.query_row("SELECT id FROM users WHERE friend_code = ?1", [code], |row| row.get(0)).optional()
    }

    pub fn renew_code(&self, user: &str) -> Result<()> {
        self.db.execute("UPDATE users SET friend_code = ?2 WHERE id = ?1", params![user, token::code()]).map(drop)
    }

    /// Couper le partage efface aussi la dernière écoute connue.
    pub fn set_sharing(&self, user: &str, enabled: bool) -> Result<()> {
        self.db
            .execute("UPDATE users SET sharing = ?2, activity = CASE WHEN ?2 THEN activity END WHERE id = ?1", params![user, enabled])
            .map(drop)
    }

    pub fn set_activity(&self, user: &str, activity: &Activity) -> Result<()> {
        self.db.execute("UPDATE users SET activity = ?2 WHERE id = ?1", params![user, to_json(activity)?]).map(drop)
    }

    pub fn delete_user(&self, user: &str) -> Result<()> {
        self.db.execute("DELETE FROM users WHERE id = ?1", [user]).map(drop)
    }

    pub fn relations(&self, user: &str) -> Result<Relations> {
        let mut query = self.db.prepare_cached(&format!(
            "SELECT {USER_COLUMNS}, f.accepted, f.requester = ?1 FROM friendships f
             JOIN users u ON u.id = CASE WHEN f.requester = ?1 THEN f.recipient ELSE f.requester END
             WHERE f.requester = ?1 OR f.recipient = ?1 ORDER BY u.name COLLATE NOCASE"
        ))?;
        let mut relations = Relations::default();
        for row in query.query_map([user], |row| Ok((read_user(row)?, row.get::<_, bool>(6)?, row.get::<_, bool>(7)?)))? {
            match row? {
                (friend, true, _) => relations.friends.push(friend),
                (other, false, true) => relations.outgoing.push(other.profile),
                (other, false, false) => relations.incoming.push(other.profile),
            }
        }
        Ok(relations)
    }

    pub fn friend_ids(&self, user: &str) -> Result<Vec<String>> {
        self.db
            .prepare_cached(
                "SELECT CASE WHEN requester = ?1 THEN recipient ELSE requester END FROM friendships
                 WHERE accepted AND (requester = ?1 OR recipient = ?1)",
            )?
            .query_map([user], |row| row.get(0))?
            .collect()
    }

    pub fn relation_count(&self, user: &str) -> Result<usize> {
        self.db.query_row("SELECT count(*) FROM friendships WHERE requester = ?1 OR recipient = ?1", [user], |row| row.get(0))
    }

    pub fn link(&self, user: &str, other: &str) -> Result<Link> {
        let found = self
            .db
            .query_row(
                "SELECT accepted, requester = ?1 FROM friendships
                 WHERE (requester = ?1 AND recipient = ?2) OR (requester = ?2 AND recipient = ?1)",
                [user, other],
                |row| Ok((row.get::<_, bool>(0)?, row.get::<_, bool>(1)?)),
            )
            .optional()?;
        Ok(match found {
            Some((true, _)) => Link::Friends,
            Some((false, true)) => Link::Outgoing,
            Some((false, false)) => Link::Incoming,
            None => Link::None,
        })
    }

    pub fn request_friend(&self, user: &str, other: &str) -> Result<()> {
        self.db.execute("INSERT INTO friendships (requester, recipient) VALUES (?1, ?2)", [user, other]).map(drop)
    }

    /// Faux s'il n'y avait aucune demande de cette personne.
    pub fn accept_friend(&self, user: &str, requester: &str) -> Result<bool> {
        let changed = self
            .db
            .execute("UPDATE friendships SET accepted = 1 WHERE requester = ?2 AND recipient = ?1 AND NOT accepted", [user, requester])?;
        Ok(changed > 0)
    }

    pub fn remove_friend(&self, user: &str, other: &str) -> Result<bool> {
        let changed = self.db.execute(
            "DELETE FROM friendships WHERE (requester = ?1 AND recipient = ?2) OR (requester = ?2 AND recipient = ?1)",
            [user, other],
        )?;
        Ok(changed > 0)
    }

    pub fn add_message(&self, from: &str, to: &str, body: MessageBody) -> Result<Message> {
        let at = now();
        self.db.execute(
            "INSERT INTO messages (sender, recipient, body, sent_at) VALUES (?1, ?2, ?3, ?4)",
            params![from, to, to_json(&body)?, at],
        )?;
        Ok(Message { id: self.db.last_insert_rowid(), from: from.to_owned(), to: to.to_owned(), body, at: at.unsigned_abs() })
    }

    /// Une page, du plus ancien au plus récent, et s'il en reste avant.
    pub fn history(&self, user: &str, friend: &str, before: Option<i64>) -> Result<(Vec<Message>, bool)> {
        let mut messages = self
            .db
            .prepare_cached(
                "SELECT id, sender, recipient, body, sent_at FROM messages
                 WHERE ((sender = ?1 AND recipient = ?2) OR (sender = ?2 AND recipient = ?1)) AND id < ?3
                 ORDER BY id DESC LIMIT ?4",
            )?
            .query_map(params![user, friend, before.unwrap_or(i64::MAX), HISTORY_PAGE + 1], read_message)?
            .collect::<Result<Vec<_>>>()?;
        let more = messages.len() > HISTORY_PAGE as usize;
        messages.truncate(HISTORY_PAGE as usize);
        messages.reverse();
        Ok((messages, more))
    }

    pub fn conversations(&self, user: &str) -> Result<Vec<Conversation>> {
        let mut conversations = Vec::new();
        let mut last = self.db.prepare_cached(
            "SELECT id, sender, recipient, body, sent_at FROM messages
             WHERE id = (SELECT max(id) FROM (
                 SELECT max(id) AS id FROM messages WHERE sender = ?1 AND recipient = ?2
                 UNION ALL SELECT max(id) FROM messages WHERE sender = ?2 AND recipient = ?1))",
        )?;
        let mut unread = self.db.prepare_cached(
            "SELECT count(*) FROM messages WHERE sender = ?2 AND recipient = ?1
             AND id > coalesce((SELECT up_to FROM reads WHERE reader = ?1 AND friend = ?2), 0)",
        )?;
        for friend in self.friend_ids(user)? {
            if let Some(message) = last.query_row([user, &friend], read_message).optional()? {
                let count = unread.query_row([user, &friend], |row| row.get(0))?;
                conversations.push(Conversation { friend, last: message, unread: count });
            }
        }
        conversations.sort_by_key(|conversation| std::cmp::Reverse(conversation.last.id));
        Ok(conversations)
    }

    pub fn mark_read(&self, user: &str, friend: &str, up_to: i64) -> Result<()> {
        self.db
            .execute(
                "INSERT INTO reads (reader, friend, up_to) VALUES (?1, ?2, ?3)
                 ON CONFLICT DO UPDATE SET up_to = max(up_to, excluded.up_to)",
                params![user, friend, up_to],
            )
            .map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(store: &mut Store, name: &str) -> String {
        let session = store.sign_in(&Verified { account: token::digest(name), name: name.into(), image: None }).unwrap();
        store.resume(&session).unwrap().unwrap()
    }

    fn text(text: &str) -> MessageBody {
        MessageBody::Text { text: text.into() }
    }

    #[test]
    fn se_reconnecter_garde_le_meme_compte() {
        let mut store = Store::in_memory().unwrap();
        assert_eq!(account(&mut store, "lea"), account(&mut store, "lea"));
        assert_eq!(store.resume("inconnu").unwrap(), None);
    }

    #[test]
    fn une_demande_doit_etre_acceptee_par_l_autre() {
        let mut store = Store::in_memory().unwrap();
        let (lea, tom) = (account(&mut store, "lea"), account(&mut store, "tom"));
        store.request_friend(&lea, &tom).unwrap();
        assert_eq!(store.link(&lea, &tom).unwrap(), Link::Outgoing);
        assert!(!store.accept_friend(&lea, &tom).unwrap(), "on n'accepte pas sa propre demande");
        assert!(store.accept_friend(&tom, &lea).unwrap());
        assert_eq!(store.link(&lea, &tom).unwrap(), Link::Friends);
        assert!(store.request_friend(&tom, &lea).is_err(), "une seule ligne par paire");
    }

    #[test]
    fn messages_non_lus_et_pages() {
        let mut store = Store::in_memory().unwrap();
        let (lea, tom) = (account(&mut store, "lea"), account(&mut store, "tom"));
        store.request_friend(&lea, &tom).unwrap();
        store.accept_friend(&tom, &lea).unwrap();
        let total = HISTORY_PAGE + 5;
        let ids: Vec<i64> = (0..total).map(|n| store.add_message(&lea, &tom, text(&n.to_string())).unwrap().id).collect();

        assert_eq!(store.conversations(&tom).unwrap()[0].unread, total);
        assert_eq!(store.conversations(&lea).unwrap()[0].unread, 0);
        store.mark_read(&tom, &lea, ids[9]).unwrap();
        store.mark_read(&tom, &lea, ids[2]).unwrap();
        assert_eq!(store.conversations(&tom).unwrap()[0].unread, total - 10);

        let (page, more) = store.history(&tom, &lea, None).unwrap();
        assert!(more && page.len() == HISTORY_PAGE as usize && page.last().unwrap().id == *ids.last().unwrap());
        let (rest, more) = store.history(&tom, &lea, Some(page[0].id)).unwrap();
        assert!(!more && rest.len() == 5);
    }

    #[test]
    fn supprimer_un_compte_efface_ses_traces() {
        let mut store = Store::in_memory().unwrap();
        let (lea, tom) = (account(&mut store, "lea"), account(&mut store, "tom"));
        store.request_friend(&lea, &tom).unwrap();
        store.accept_friend(&tom, &lea).unwrap();
        store.add_message(&lea, &tom, text("salut")).unwrap();
        store.delete_user(&lea).unwrap();
        assert!(store.relations(&tom).unwrap().friends.is_empty());
        assert!(store.history(&tom, &lea, None).unwrap().0.is_empty());
    }
}
