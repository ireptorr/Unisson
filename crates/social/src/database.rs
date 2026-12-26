//! Le peu de SQL dont le serveur a besoin, pour qu'il tourne sur le SQLite
//! d'un ordinateur comme sur celui de Cloudflare.

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Integer(i64),
    Text(String),
}

#[derive(Debug, thiserror::Error)]
#[error("base de données : {0}")]
pub struct DatabaseError(pub String);

pub type Result<T> = std::result::Result<T, DatabaseError>;

pub trait Database {
    /// Exécute une requête et rend toutes ses lignes. Les paramètres s'écrivent `?1`, `?2`…
    fn query(&self, sql: &str, values: &[Value]) -> Result<Vec<Row>>;
    /// Exécute plusieurs instructions sans paramètre.
    fn run_script(&self, sql: &str) -> Result<()>;
}

pub struct Row(pub Vec<Value>);

impl Row {
    pub fn optional_text(&self, column: usize) -> Result<Option<String>> {
        match self.0.get(column) {
            Some(Value::Null) => Ok(None),
            Some(Value::Text(text)) => Ok(Some(text.clone())),
            other => Err(DatabaseError(format!("texte attendu en colonne {column}, reçu {other:?}"))),
        }
    }

    pub fn text(&self, column: usize) -> Result<String> {
        self.optional_text(column)?.ok_or_else(|| DatabaseError(format!("colonne {column} vide")))
    }

    pub fn integer(&self, column: usize) -> Result<i64> {
        match self.0.get(column) {
            Some(Value::Integer(number)) => Ok(*number),
            other => Err(DatabaseError(format!("nombre attendu en colonne {column}, reçu {other:?}"))),
        }
    }

    pub fn flag(&self, column: usize) -> Result<bool> {
        Ok(self.integer(column)? != 0)
    }
}

impl From<&str> for Value {
    fn from(text: &str) -> Self {
        Self::Text(text.to_owned())
    }
}

impl From<String> for Value {
    fn from(text: String) -> Self {
        Self::Text(text)
    }
}

impl From<Option<String>> for Value {
    fn from(text: Option<String>) -> Self {
        text.map_or(Self::Null, Self::Text)
    }
}

impl From<i64> for Value {
    fn from(number: i64) -> Self {
        Self::Integer(number)
    }
}

impl From<bool> for Value {
    fn from(flag: bool) -> Self {
        Self::Integer(flag.into())
    }
}
