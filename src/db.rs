use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use std::collections::BTreeMap;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Serialize, Serializer};

use crate::product::{Merged, Product};

#[derive(Debug, Default, Serialize)]
pub struct SourceStats {
    pub fetched: i64,
    pub products: i64,
    /// Unix seconds, written to JSON as UTC ISO 8601, like 2026-12-20T08:46:40Z.
    #[serde(serialize_with = "utc_iso8601")]
    pub last_pass_finished_at: Option<i64>,
}

fn utc_iso8601<S: Serializer>(at: &Option<i64>, s: S) -> Result<S::Ok, S::Error> {
    at.and_then(|t| jiff::Timestamp::from_second(t).ok())
        .map(|t| t.to_string())
        .serialize(s)
}

#[derive(Debug, Serialize)]
pub struct Stats {
    pub products: i64,
    pub discontinued: i64,
    pub sources: BTreeMap<String, SourceStats>,
}

pub struct Db {
    conn: Mutex<Connection>,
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
                seen_at INTEGER NOT NULL,
                -- 0 after a full pass that didn't list it
                listed INTEGER NOT NULL DEFAULT 1,
                PRIMARY KEY (source, id)
            );
            CREATE TABLE IF NOT EXISTS source_products (
                source TEXT NOT NULL,
                ean TEXT NOT NULL,
                id TEXT NOT NULL,
                data TEXT NOT NULL,
                PRIMARY KEY (source, ean)
            );
            CREATE INDEX IF NOT EXISTS source_products_id ON source_products (source, id);
            CREATE INDEX IF NOT EXISTS source_products_ean ON source_products (ean);
            CREATE TABLE IF NOT EXISTS passes (
                source TEXT PRIMARY KEY,
                cursor TEXT,
                started_at INTEGER,
                finished_at INTEGER
            );
            CREATE TABLE IF NOT EXISTS products (
                ean TEXT PRIMARY KEY,
                data TEXT NOT NULL,
                updated_at INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS pictures (
                ean TEXT PRIMARY KEY,
                -- NULL when none was found
                url TEXT,
                checked_at INTEGER NOT NULL
            );",
        )?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    fn conn(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock().unwrap()
    }

    pub fn save_raw(&self, source: &str, id: &str, body: &str) -> rusqlite::Result<()> {
        self.conn().execute(
            "INSERT INTO raw (source, id, body, fetched_at, seen_at) VALUES (?1, ?2, ?3, ?4, ?4)
            ON CONFLICT (source, id) DO UPDATE SET
                body = excluded.body, fetched_at = excluded.fetched_at, seen_at = excluded.seen_at",
            params![source, id, body, now()],
        )?;
        Ok(())
    }

    pub fn save_products(
        &self,
        source: &str,
        id: &str,
        products: &[Product],
    ) -> anyhow::Result<Vec<String>> {
        let conn = self.conn();
        let tx = conn.unchecked_transaction()?;
        let mut eans = delete_products(&tx, source, id)?;
        for p in products {
            tx.execute(
                "INSERT OR REPLACE INTO source_products (source, ean, id, data) VALUES (?1, ?2, ?3, ?4)",
                params![source, p.ean, id, serde_json::to_string(p)?],
            )?;
            eans.push(p.ean.clone());
        }
        tx.commit()?;
        eans.sort();
        eans.dedup();
        Ok(eans)
    }

    // Returns the barcodes of products that were unlisted and are back.
    pub fn mark_seen(&self, source: &str, ids: &[String]) -> rusqlite::Result<Vec<String>> {
        let conn = self.conn();
        let tx = conn.unchecked_transaction()?;
        let now = now();
        let mut relisted = Vec::new();
        for id in ids {
            let was_unlisted = tx.execute(
                "UPDATE raw SET listed = 1 WHERE source = ?1 AND id = ?2 AND listed = 0",
                params![source, id],
            )? > 0;
            if was_unlisted {
                relisted.extend(eans(&tx, source, id)?);
            }
            tx.execute(
                "UPDATE raw SET seen_at = ?1 WHERE source = ?2 AND id = ?3",
                params![now, source, id],
            )?;
        }
        tx.commit()?;
        Ok(relisted)
    }

    pub fn days_ago(&self, days: u32) -> rusqlite::Result<String> {
        self.conn()
            .query_row("SELECT date('now', ?1)", [format!("-{days} days")], |r| {
                r.get(0)
            })
    }

    pub fn set_listed(&self, source: &str, id: &str, listed: bool) -> rusqlite::Result<()> {
        self.conn().execute(
            "UPDATE raw SET listed = ?1 WHERE source = ?2 AND id = ?3",
            params![listed, source, id],
        )?;
        Ok(())
    }

    pub fn unlist_unseen(&self, source: &str, since: i64) -> rusqlite::Result<Vec<String>> {
        let conn = self.conn();
        let tx = conn.unchecked_transaction()?;
        let ids: Vec<String> = tx
            .prepare(
                "UPDATE raw SET listed = 0 WHERE source = ?1 AND listed = 1 AND seen_at < ?2
                RETURNING id",
            )?
            .query_map(params![source, since], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let mut unlisted = Vec::new();
        for id in ids {
            unlisted.extend(eans(&tx, source, &id)?);
        }
        tx.commit()?;
        Ok(unlisted)
    }

    // Kassalapp was imported once and never hears that a product is gone.
    pub fn listed(&self, ean: &str) -> rusqlite::Result<bool> {
        self.conn().query_row(
            "SELECT coalesce(max(r.listed) FILTER (WHERE s.source != 'kassalapp'), max(r.listed), 0)
            FROM source_products s JOIN raw r ON r.source = s.source AND r.id = s.id
            WHERE s.ean = ?1",
            [ean],
            |r| r.get(0),
        )
    }

    pub fn source_products(&self, ean: &str) -> anyhow::Result<Vec<(String, Product)>> {
        let conn = self.conn();
        let mut stmt = conn.prepare("SELECT source, data FROM source_products WHERE ean = ?1")?;
        let rows = stmt.query_map([ean], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (source, data) = row?;
            out.push((source, serde_json::from_str(&data)?));
        }
        Ok(out)
    }

    pub fn save_merged(&self, ean: &str, merged: Option<&Merged>) -> anyhow::Result<()> {
        match merged {
            Some(m) => self.conn().execute(
                "INSERT INTO products (ean, data, updated_at) VALUES (?1, ?2, ?3)
                ON CONFLICT (ean) DO UPDATE SET data = excluded.data, updated_at = excluded.updated_at",
                params![ean, serde_json::to_string(m)?, now()],
            )?,
            None => self.conn().execute("DELETE FROM products WHERE ean = ?1", [ean])?,
        };
        Ok(())
    }

    pub fn products_after(&self, ean: &str, limit: u32) -> anyhow::Result<Vec<Merged>> {
        let conn = self.conn();
        let mut stmt =
            conn.prepare("SELECT data FROM products WHERE ean > ?1 ORDER BY ean LIMIT ?2")?;
        let rows = stmt.query_map(params![ean, limit], |r| r.get::<_, String>(0))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(serde_json::from_str(&row?)?);
        }
        Ok(out)
    }

    pub fn product(&self, ean: &str) -> anyhow::Result<Option<Merged>> {
        let data: Option<String> = self
            .conn()
            .query_row("SELECT data FROM products WHERE ean = ?1", [ean], |r| {
                r.get(0)
            })
            .optional()?;
        Ok(data.map(|d| serde_json::from_str(&d)).transpose()?)
    }

    pub fn has_vetduat_image(&self, ean: &str, image: &str) -> rusqlite::Result<bool> {
        self.conn().query_row(
            "SELECT EXISTS (SELECT 1 FROM source_products
                WHERE source = 'vetduat' AND ean = ?1 AND json_extract(data, '$.image') = ?2)
                OR EXISTS (SELECT 1 FROM pictures WHERE ean = ?1 AND url = ?2)",
            params![ean, image],
            |r| r.get(0),
        )
    }

    pub fn picture(&self, ean: &str) -> rusqlite::Result<Option<String>> {
        self.conn()
            .query_row("SELECT url FROM pictures WHERE ean = ?1", [ean], |r| {
                r.get(0)
            })
            .optional()
            .map(Option::flatten)
    }

    pub fn save_picture(&self, ean: &str, url: Option<&str>) -> rusqlite::Result<()> {
        self.conn().execute(
            "INSERT OR REPLACE INTO pictures (ean, url, checked_at) VALUES (?1, ?2, ?3)",
            params![ean, url, now()],
        )?;
        Ok(())
    }

    pub fn without_picture(
        &self,
        after: &str,
        since: i64,
        limit: u32,
    ) -> rusqlite::Result<Vec<(String, Option<String>)>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT p.ean, json_extract(p.data, '$.brand') FROM products p
            LEFT JOIN pictures c ON c.ean = p.ean
            WHERE p.ean > ?1 AND json_extract(p.data, '$.image') IS NULL
                AND (c.ean IS NULL OR c.checked_at < ?2)
            ORDER BY p.ean LIMIT ?3",
        )?;
        stmt.query_map(params![after, since, limit], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect()
    }

    pub fn unfinished_pass(&self, source: &str) -> rusqlite::Result<Option<(String, i64)>> {
        self.conn()
            .query_row(
                "SELECT cursor, started_at FROM passes WHERE source = ?1 AND cursor IS NOT NULL",
                [source],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
    }

    pub fn save_pass(&self, source: &str, cursor: &str, started_at: i64) -> rusqlite::Result<()> {
        self.conn().execute(
            "INSERT INTO passes (source, cursor, started_at) VALUES (?1, ?2, ?3)
            ON CONFLICT (source) DO UPDATE SET cursor = excluded.cursor, started_at = excluded.started_at",
            params![source, cursor, started_at],
        )?;
        Ok(())
    }

    pub fn finish_pass(&self, source: &str) -> rusqlite::Result<()> {
        self.conn().execute(
            "INSERT INTO passes (source, finished_at) VALUES (?1, ?2)
            ON CONFLICT (source) DO UPDATE SET cursor = NULL, finished_at = excluded.finished_at",
            params![source, now()],
        )?;
        Ok(())
    }

    pub fn stats(&self) -> rusqlite::Result<Stats> {
        let conn = self.conn();
        let mut sources: BTreeMap<String, SourceStats> = BTreeMap::new();
        let mut stmt = conn.prepare("SELECT source, count(*) FROM raw GROUP BY source")?;
        for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get(1)?)))? {
            let (source, n) = row?;
            sources.entry(source).or_default().fetched = n;
        }
        let mut stmt =
            conn.prepare("SELECT source, count(*) FROM source_products GROUP BY source")?;
        for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get(1)?)))? {
            let (source, n) = row?;
            sources.entry(source).or_default().products = n;
        }
        let mut stmt = conn.prepare("SELECT source, finished_at FROM passes")?;
        for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get(1)?)))? {
            let (source, at) = row?;
            sources.entry(source).or_default().last_pass_finished_at = at;
        }
        let products = conn.query_row("SELECT count(*) FROM products", [], |r| r.get(0))?;
        let discontinued = conn.query_row(
            "SELECT count(*) FROM products WHERE json_extract(data, '$.discontinued')",
            [],
            |r| r.get(0),
        )?;
        Ok(Stats {
            products,
            discontinued,
            sources,
        })
    }

    pub fn fetched_at(&self, source: &str, id: &str) -> rusqlite::Result<Option<i64>> {
        self.conn()
            .query_row(
                "SELECT fetched_at FROM raw WHERE source = ?1 AND id = ?2",
                params![source, id],
                |row| row.get(0),
            )
            .optional()
    }
}

fn eans(conn: &Connection, source: &str, id: &str) -> rusqlite::Result<Vec<String>> {
    let mut stmt = conn.prepare("SELECT ean FROM source_products WHERE source = ?1 AND id = ?2")?;
    stmt.query_map(params![source, id], |r| r.get(0))?.collect()
}

fn delete_products(conn: &Connection, source: &str, id: &str) -> rusqlite::Result<Vec<String>> {
    let mut stmt =
        conn.prepare("DELETE FROM source_products WHERE source = ?1 AND id = ?2 RETURNING ean")?;
    stmt.query_map(params![source, id], |r| r.get(0))?.collect()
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
            .conn()
            .query_row("SELECT body FROM raw WHERE id = '1'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(body, "new");
    }

    #[test]
    fn refetching_replaces_the_products() {
        let db = Db::open(":memory:").unwrap();
        let product = |ean: &str| Product {
            ean: ean.into(),
            ..Default::default()
        };
        db.save_products("vetduat", "a", &[product("1"), product("2")])
            .unwrap();
        let changed = db.save_products("vetduat", "a", &[product("1")]).unwrap();
        assert_eq!(changed, ["1", "2"]);
        let count: i64 = db
            .conn()
            .query_row("SELECT count(*) FROM source_products", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 1);
    }

    #[test]
    fn unlists_what_a_pass_did_not_list_until_it_comes_back() {
        let db = Db::open(":memory:").unwrap();
        let product = |ean: &str| Product {
            ean: ean.into(),
            ..Default::default()
        };
        for (id, ean) in [("1", "100"), ("2", "200")] {
            db.save_raw("meny", id, "{}").unwrap();
            db.save_products("meny", id, &[product(ean)]).unwrap();
        }
        db.conn().execute("UPDATE raw SET seen_at = 0", []).unwrap();

        assert!(db.mark_seen("meny", &["1".to_string()]).unwrap().is_empty());
        assert_eq!(db.unlist_unseen("meny", 1).unwrap(), ["200"]);
        assert!(db.listed("100").unwrap());
        assert!(!db.listed("200").unwrap());

        assert_eq!(db.mark_seen("meny", &["2".to_string()]).unwrap(), ["200"]);
        assert!(db.listed("200").unwrap());
    }

    #[test]
    fn a_crawled_source_decides_over_kassalapp() {
        let db = Db::open(":memory:").unwrap();
        let product = Product {
            ean: "100".into(),
            ..Default::default()
        };
        db.save_raw("kassalapp", "100", "{}").unwrap();
        db.save_products("kassalapp", "100", std::slice::from_ref(&product))
            .unwrap();
        assert!(db.listed("100").unwrap());

        db.save_raw("meny", "100", "{}").unwrap();
        db.save_products("meny", "100", &[product]).unwrap();
        db.set_listed("meny", "100", false).unwrap();
        assert!(!db.listed("100").unwrap());
        assert!(!db.listed("no such barcode").unwrap());
    }

    #[test]
    fn lists_products_without_a_picture_once() {
        let db = Db::open(":memory:").unwrap();
        for (ean, image) in [("100", None), ("200", Some("https://example.com/200.jpg"))] {
            let merged = Merged {
                product: Product {
                    ean: ean.into(),
                    image: image.map(String::from),
                    ..Default::default()
                },
                sources: Vec::new(),
                discontinued: false,
            };
            db.save_merged(ean, Some(&merged)).unwrap();
        }
        let eans = |db: &Db| -> Vec<String> {
            let rows = db.without_picture("", now() - 60, 10).unwrap();
            rows.into_iter().map(|(ean, _)| ean).collect()
        };
        assert_eq!(eans(&db), ["100"]);

        db.save_picture("100", Some("/images/vetduat/100/7080004500624"))
            .unwrap();
        assert!(eans(&db).is_empty());
        assert!(
            db.has_vetduat_image("100", "/images/vetduat/100/7080004500624")
                .unwrap()
        );
        assert_eq!(db.picture("200").unwrap(), None);
    }

    #[test]
    fn a_finished_pass_has_no_cursor() {
        let db = Db::open(":memory:").unwrap();
        db.save_pass("meny", "{}", 5).unwrap();
        assert_eq!(
            db.unfinished_pass("meny").unwrap(),
            Some(("{}".to_string(), 5))
        );
        db.finish_pass("meny").unwrap();
        assert_eq!(db.unfinished_pass("meny").unwrap(), None);
    }

    #[test]
    fn stats_show_when_a_pass_finished_in_utc() {
        let finished = SourceStats {
            last_pass_finished_at: Some(1_797_754_000),
            ..Default::default()
        };
        let json = serde_json::to_value(&finished).unwrap();
        assert_eq!(json["last_pass_finished_at"], "2026-12-20T08:06:40Z");

        let json = serde_json::to_value(SourceStats::default()).unwrap();
        assert!(json["last_pass_finished_at"].is_null());
    }
}
