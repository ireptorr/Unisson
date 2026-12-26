use unisson_protocol::limits::HISTORY_PAGE;
use unisson_protocol::{Activity, Conversation, Message, MessageBody, Profile};

use crate::clock::now_ms;
use crate::database::{Database, DatabaseError, Result, Row, Value};
use crate::identity::Verified;
use crate::jam::Jam;
use crate::token;

/// Une session qui n'a pas servi depuis six mois est oubliée.
const SESSION_LIFETIME_MS: i64 = 180 * 24 * 60 * 60 * 1000;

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

pub struct Store<D> {
    db: D,
}

/// Le plus grand entier que JavaScript, donc Cloudflare, garde exact.
const LARGEST: i64 = (1 << 53) - 1;
const USER_COLUMNS: &str = "u.id, u.name, u.image, u.friend_code, u.sharing, u.activity";
const MESSAGE_COLUMNS: &str = "id, sender, recipient, body, sent_at";

fn read_user(row: &Row) -> Result<User> {
    Ok(User {
        profile: Profile { id: row.text(0)?, name: row.text(1)?, image: row.optional_text(2)? },
        friend_code: row.text(3)?,
        sharing: row.flag(4)?,
        activity: row.optional_text(5)?.and_then(|json| serde_json::from_str(&json).ok()),
    })
}

fn read_message(row: &Row) -> Result<Message> {
    let body: MessageBody = serde_json::from_str(&row.text(3)?).map_err(|error| DatabaseError(error.to_string()))?;
    Ok(Message { id: row.integer(0)?, from: row.text(1)?, to: row.text(2)?, body, at: row.integer(4)?.unsigned_abs() })
}

fn to_json(value: &impl serde::Serialize) -> Result<String> {
    serde_json::to_string(value).map_err(|error| DatabaseError(error.to_string()))
}

fn now() -> i64 {
    i64::try_from(now_ms()).unwrap_or(LARGEST)
}

/// `values![a, b]` convertit chaque paramètre en [`Value`].
macro_rules! values {
    ($($value:expr),* $(,)?) => { &[$(Value::from($value)),*] };
}

impl<D: Database> Store<D> {
    pub fn open(db: D) -> Result<Self> {
        db.run_script(include_str!("schema.sql"))?;
        Ok(Self { db })
    }

    fn first(&self, sql: &str, values: &[Value]) -> Result<Option<Row>> {
        Ok(self.db.query(sql, values)?.into_iter().next())
    }

    /// Exécute une écriture qui se termine par `RETURNING` ; vrai si elle a touché une ligne.
    fn touches(&self, sql: &str, values: &[Value]) -> Result<bool> {
        Ok(!self.db.query(sql, values)?.is_empty())
    }

    fn write(&self, sql: &str, values: &[Value]) -> Result<()> {
        self.db.query(sql, values).map(drop)
    }

    /// Crée le compte au premier passage, sinon rafraîchit son nom et sa photo.
    pub fn sign_in(&self, verified: &Verified) -> Result<String> {
        let row = self.first(
            "INSERT INTO users (id, account, name, image, friend_code) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (account) DO UPDATE SET name = excluded.name, image = excluded.image
             RETURNING id",
            values![token::user_id(), verified.account.as_str(), verified.name.as_str(), verified.image.clone(), token::code()],
        )?;
        let user = row.ok_or_else(|| DatabaseError("compte non enregistré".to_owned()))?.text(0)?;
        let session = token::secret();
        self.write("DELETE FROM sessions WHERE used_at < ?1", values![now() - SESSION_LIFETIME_MS])?;
        // Seule l'empreinte est gardée : une copie de la base n'ouvre aucune session.
        self.write("INSERT INTO sessions (token, user_id, used_at) VALUES (?1, ?2, ?3)", values![token::digest(&session), user, now()])?;
        Ok(session)
    }

    pub fn resume(&self, session: &str) -> Result<Option<String>> {
        self.first("UPDATE sessions SET used_at = ?2 WHERE token = ?1 RETURNING user_id", values![token::digest(session), now()])?
            .map(|row| row.text(0))
            .transpose()
    }

    pub fn user(&self, id: &str) -> Result<Option<User>> {
        self.first(&format!("SELECT {USER_COLUMNS} FROM users u WHERE u.id = ?1"), values![id])?.as_ref().map(read_user).transpose()
    }

    pub fn user_by_code(&self, code: &str) -> Result<Option<String>> {
        self.first("SELECT id FROM users WHERE friend_code = ?1", values![code])?.map(|row| row.text(0)).transpose()
    }

    pub fn renew_code(&self, user: &str) -> Result<()> {
        self.write("UPDATE users SET friend_code = ?2 WHERE id = ?1", values![user, token::code()])
    }

    /// Couper le partage efface aussi la dernière écoute connue.
    pub fn set_sharing(&self, user: &str, enabled: bool) -> Result<()> {
        self.write("UPDATE users SET sharing = ?2, activity = CASE WHEN ?2 THEN activity END WHERE id = ?1", values![user, enabled])
    }

    pub fn set_activity(&self, user: &str, activity: &Activity) -> Result<()> {
        self.write("UPDATE users SET activity = ?2 WHERE id = ?1", values![user, to_json(activity)?])
    }

    pub fn delete_user(&self, user: &str) -> Result<()> {
        self.write("DELETE FROM users WHERE id = ?1", values![user])
    }

    pub fn relations(&self, user: &str) -> Result<Relations> {
        let rows = self.db.query(
            &format!(
                "SELECT {USER_COLUMNS}, f.accepted, f.requester = ?1 FROM friendships f
                 JOIN users u ON u.id = CASE WHEN f.requester = ?1 THEN f.recipient ELSE f.requester END
                 WHERE f.requester = ?1 OR f.recipient = ?1 ORDER BY u.name COLLATE NOCASE"
            ),
            values![user],
        )?;
        let mut relations = Relations::default();
        for row in &rows {
            let other = read_user(row)?;
            match (row.flag(6)?, row.flag(7)?) {
                (true, _) => relations.friends.push(other),
                (false, true) => relations.outgoing.push(other.profile),
                (false, false) => relations.incoming.push(other.profile),
            }
        }
        Ok(relations)
    }

    pub fn friend_ids(&self, user: &str) -> Result<Vec<String>> {
        self.db
            .query(
                "SELECT CASE WHEN requester = ?1 THEN recipient ELSE requester END FROM friendships
                 WHERE accepted AND (requester = ?1 OR recipient = ?1)",
                values![user],
            )?
            .iter()
            .map(|row| row.text(0))
            .collect()
    }

    pub fn relation_count(&self, user: &str) -> Result<usize> {
        Ok(self.db.query("SELECT 1 FROM friendships WHERE requester = ?1 OR recipient = ?1", values![user])?.len())
    }

    pub fn link(&self, user: &str, other: &str) -> Result<Link> {
        let found = self.first(
            "SELECT accepted, requester = ?1 FROM friendships
             WHERE (requester = ?1 AND recipient = ?2) OR (requester = ?2 AND recipient = ?1)",
            values![user, other],
        )?;
        let Some(row) = found else { return Ok(Link::None) };
        Ok(match (row.flag(0)?, row.flag(1)?) {
            (true, _) => Link::Friends,
            (false, true) => Link::Outgoing,
            (false, false) => Link::Incoming,
        })
    }

    pub fn request_friend(&self, user: &str, other: &str) -> Result<()> {
        self.write("INSERT INTO friendships (requester, recipient) VALUES (?1, ?2)", values![user, other])
    }

    /// Faux s'il n'y avait aucune demande de cette personne.
    pub fn accept_friend(&self, user: &str, requester: &str) -> Result<bool> {
        self.touches(
            "UPDATE friendships SET accepted = 1 WHERE requester = ?2 AND recipient = ?1 AND NOT accepted RETURNING 1",
            values![user, requester],
        )
    }

    pub fn remove_friend(&self, user: &str, other: &str) -> Result<bool> {
        self.touches(
            "DELETE FROM friendships WHERE (requester = ?1 AND recipient = ?2) OR (requester = ?2 AND recipient = ?1) RETURNING 1",
            values![user, other],
        )
    }

    pub fn add_message(&self, from: &str, to: &str, body: MessageBody) -> Result<Message> {
        let at = now();
        let row = self.first(
            "INSERT INTO messages (sender, recipient, body, sent_at) VALUES (?1, ?2, ?3, ?4) RETURNING id",
            values![from, to, to_json(&body)?, at],
        )?;
        let id = row.ok_or_else(|| DatabaseError("message non enregistré".to_owned()))?.integer(0)?;
        Ok(Message { id, from: from.to_owned(), to: to.to_owned(), body, at: at.unsigned_abs() })
    }

    /// Une page, du plus ancien au plus récent, et s'il en reste avant.
    pub fn history(&self, user: &str, friend: &str, before: Option<i64>) -> Result<(Vec<Message>, bool)> {
        let rows = self.db.query(
            &format!(
                "SELECT {MESSAGE_COLUMNS} FROM messages
                 WHERE ((sender = ?1 AND recipient = ?2) OR (sender = ?2 AND recipient = ?1)) AND id < ?3
                 ORDER BY id DESC LIMIT ?4"
            ),
            values![user, friend, before.unwrap_or(LARGEST).clamp(0, LARGEST), i64::from(HISTORY_PAGE) + 1],
        )?;
        let more = rows.len() > HISTORY_PAGE as usize;
        let mut messages = rows.iter().take(HISTORY_PAGE as usize).map(read_message).collect::<Result<Vec<_>>>()?;
        messages.reverse();
        Ok((messages, more))
    }

    pub fn conversations(&self, user: &str) -> Result<Vec<Conversation>> {
        let mut conversations = Vec::new();
        for friend in self.friend_ids(user)? {
            let last = self.first(
                &format!(
                    "SELECT {MESSAGE_COLUMNS} FROM messages
                     WHERE id = (SELECT max(id) FROM (
                         SELECT max(id) AS id FROM messages WHERE sender = ?1 AND recipient = ?2
                         UNION ALL SELECT max(id) FROM messages WHERE sender = ?2 AND recipient = ?1))"
                ),
                values![user, friend.as_str()],
            )?;
            let Some(last) = last else { continue };
            let unread = self.first(
                "SELECT count(*) FROM messages WHERE sender = ?2 AND recipient = ?1
                 AND id > coalesce((SELECT up_to FROM reads WHERE reader = ?1 AND friend = ?2), 0)",
                values![user, friend.as_str()],
            )?;
            let unread = unread.map_or(Ok(0), |row| row.integer(0))?;
            conversations.push(Conversation { friend, last: read_message(&last)?, unread: u32::try_from(unread).unwrap_or(u32::MAX) });
        }
        conversations.sort_by_key(|conversation| std::cmp::Reverse(conversation.last.id));
        Ok(conversations)
    }

    pub fn mark_read(&self, user: &str, friend: &str, up_to: i64) -> Result<()> {
        self.write(
            "INSERT INTO reads (reader, friend, up_to) VALUES (?1, ?2, ?3)
             ON CONFLICT DO UPDATE SET up_to = max(up_to, excluded.up_to)",
            values![user, friend, up_to.clamp(0, LARGEST)],
        )
    }

    pub fn save_jam(&self, code: &str, jam: &Jam) -> Result<()> {
        self.write(
            "INSERT INTO jams (code, state) VALUES (?1, ?2) ON CONFLICT DO UPDATE SET state = excluded.state",
            values![code, to_json(jam)?],
        )
    }

    pub fn forget_jam(&self, code: &str) -> Result<()> {
        self.write("DELETE FROM jams WHERE code = ?1", values![code])
    }

    /// Un jam écrit par une autre version du serveur, illisible, est ignoré.
    pub fn jams(&self) -> Result<Vec<(String, Jam)>> {
        let rows = self.db.query("SELECT code, state FROM jams", &[])?;
        let mut jams = Vec::new();
        for row in &rows {
            if let Ok(jam) = serde_json::from_str(&row.text(1)?) {
                jams.push((row.text(0)?, jam));
            }
        }
        Ok(jams)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Sqlite;

    fn in_memory() -> Store<Sqlite> {
        Store::open(Sqlite::open(":memory:".as_ref()).unwrap()).unwrap()
    }

    fn account(store: &Store<Sqlite>, name: &str) -> String {
        let session = store.sign_in(&Verified { account: token::digest(name), name: name.into(), image: None }).unwrap();
        store.resume(&session).unwrap().unwrap()
    }

    fn text(text: &str) -> MessageBody {
        MessageBody::Text { text: text.into() }
    }

    #[test]
    fn se_reconnecter_garde_le_meme_compte() {
        let store = in_memory();
        assert_eq!(account(&store, "lea"), account(&store, "lea"));
        assert_eq!(store.resume("inconnu").unwrap(), None);
    }

    #[test]
    fn une_demande_doit_etre_acceptee_par_l_autre() {
        let store = in_memory();
        let (lea, tom) = (account(&store, "lea"), account(&store, "tom"));
        store.request_friend(&lea, &tom).unwrap();
        assert_eq!(store.link(&lea, &tom).unwrap(), Link::Outgoing);
        assert!(!store.accept_friend(&lea, &tom).unwrap(), "on n'accepte pas sa propre demande");
        assert!(store.accept_friend(&tom, &lea).unwrap());
        assert_eq!(store.link(&lea, &tom).unwrap(), Link::Friends);
        assert!(store.request_friend(&tom, &lea).is_err(), "une seule ligne par paire");
    }

    #[test]
    fn messages_non_lus_et_pages() {
        let store = in_memory();
        let (lea, tom) = (account(&store, "lea"), account(&store, "tom"));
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
        let store = in_memory();
        let (lea, tom) = (account(&store, "lea"), account(&store, "tom"));
        store.request_friend(&lea, &tom).unwrap();
        store.accept_friend(&tom, &lea).unwrap();
        store.add_message(&lea, &tom, text("salut")).unwrap();
        store.delete_user(&lea).unwrap();
        assert!(store.relations(&tom).unwrap().friends.is_empty());
        assert!(store.history(&tom, &lea, None).unwrap().0.is_empty());
    }
}
