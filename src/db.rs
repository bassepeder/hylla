use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, params};

pub struct Db {
    conn: Connection,
}

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

impl Db {
    pub fn open(path: &str) -> rusqlite::Result<Self> {
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
            CREATE TABLE IF NOT EXISTS raw (
                source TEXT NOT NULL,
                id TEXT NOT NULL,
                body TEXT NOT NULL,
                fetched_at INTEGER NOT NULL,
                PRIMARY KEY (source, id)
            );",
        )?;
        Ok(Self { conn })
    }

    pub fn save_raw(&self, source: &str, id: &str, body: &str) -> rusqlite::Result<()> {
        self.conn.execute(
            "INSERT INTO raw (source, id, body, fetched_at) VALUES (?1, ?2, ?3, ?4)
            ON CONFLICT (source, id) DO UPDATE SET body = excluded.body, fetched_at = excluded.fetched_at",
            params![source, id, body, now()],
        )?;
        Ok(())
    }

    pub fn fetched_at(&self, source: &str, id: &str) -> rusqlite::Result<Option<i64>> {
        self.conn
            .query_row(
                "SELECT fetched_at FROM raw WHERE source = ?1 AND id = ?2",
                params![source, id],
                |row| row.get(0),
            )
            .optional()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saving_twice_keeps_the_newest() {
        let db = Db::open(":memory:").unwrap();
        db.save_raw("meny", "1", "old").unwrap();
        db.save_raw("meny", "1", "new").unwrap();
        let body: String = db
            .conn
            .query_row("SELECT body FROM raw WHERE id = '1'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(body, "new");
    }
}
