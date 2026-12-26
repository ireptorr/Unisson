use unisson_social::database::{Database, DatabaseError, Result, Row, Value};
use worker::{SqlStorage, SqlStorageValue};

/// La base SQLite du Durable Object.
pub struct CloudSql {
    sql: SqlStorage,
}

impl CloudSql {
    pub fn new(sql: SqlStorage) -> Self {
        Self { sql }
    }
}

fn failed(error: impl std::fmt::Display) -> DatabaseError {
    DatabaseError(error.to_string())
}

fn read(value: SqlStorageValue) -> Result<Value> {
    match value {
        SqlStorageValue::Null => Ok(Value::Null),
        SqlStorageValue::Integer(number) => Ok(Value::Integer(number)),
        SqlStorageValue::String(text) => Ok(Value::Text(text)),
        other => Err(DatabaseError(format!("type inattendu : {other:?}"))),
    }
}

impl Database for CloudSql {
    fn query(&self, sql: &str, values: &[Value]) -> Result<Vec<Row>> {
        let values: Vec<_> = values
            .iter()
            .map(|value| match value {
                Value::Null => SqlStorageValue::Null,
                Value::Integer(number) => SqlStorageValue::Integer(*number),
                Value::Text(text) => SqlStorageValue::String(text.clone()),
            })
            .collect();
        let cursor = self.sql.exec(sql, values).map_err(failed)?;
        cursor.raw().map(|row| row.map_err(failed)?.into_iter().map(read).collect::<Result<_>>().map(Row)).collect()
    }

    fn run_script(&self, sql: &str) -> Result<()> {
        self.sql.exec(sql, None).map(drop).map_err(failed)
    }
}
