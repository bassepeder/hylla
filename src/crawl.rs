use std::time::Duration;

use tracing::{error, info, warn};

use crate::db::{self, Db};
use crate::merge::merge;
use crate::product::Merged;
use crate::search::Search;
use crate::sources::Source;

const REFRESH_AFTER: i64 = 14 * 24 * 60 * 60;
const DELAY: Duration = Duration::from_millis(300);
const BETWEEN_PASSES: Duration = Duration::from_secs(60 * 60);

pub async fn run(source: impl Source, db: &Db, search: &Search) {
    loop {
        if let Err(e) = pass(&source, db, search).await {
            error!(source = source.name(), "pass failed: {e:#}");
        }
        tokio::time::sleep(BETWEEN_PASSES).await;
    }
}

async fn retry<T, F>(what: &str, mut attempt: impl FnMut() -> F) -> anyhow::Result<T>
where
    F: Future<Output = anyhow::Result<T>>,
{
    let mut wait = Duration::from_secs(5);
    for _ in 0..5 {
        match attempt().await {
            Ok(v) => return Ok(v),
            Err(e) => {
                warn!("{what} failed, trying again in {}s: {e:#}", wait.as_secs());
                tokio::time::sleep(wait).await;
                wait *= 3;
            }
        }
    }
    attempt().await
}

#[derive(Default)]
struct Changes {
    index: Vec<Merged>,
    remove: Vec<String>,
}

impl Changes {
    fn remerge(&mut self, db: &Db, eans: Vec<String>) -> anyhow::Result<()> {
        for ean in eans {
            let merged = merge(db.source_products(&ean)?);
            db.save_merged(&ean, merged.as_ref())?;
            match merged {
                Some(m) => self.index.push(m),
                None => self.remove.push(ean),
            }
        }
        Ok(())
    }

    async fn flush(&mut self, search: &Search) -> anyhow::Result<()> {
        search.index(&self.index).await?;
        search.remove(&self.remove).await?;
        *self = Self::default();
        Ok(())
    }
}

pub async fn pass(source: &impl Source, db: &Db, search: &Search) -> anyhow::Result<()> {
    let name = source.name();
    let (mut cursor, started) = match db.unfinished_pass(name)? {
        Some((cursor, started)) => {
            info!(source = name, "continuing the last pass");
            (Some(cursor), started)
        }
        None => (None, db::now()),
    };
    let mut changes = Changes::default();
    loop {
        let page = retry(&format!("{name} list"), || source.list(cursor.as_deref())).await?;
        db.mark_seen(name, &page.ids)?;
        for id in &page.ids {
            if let Some(at) = db.fetched_at(name, id)?
                && db::now() - at < REFRESH_AFTER
            {
                continue;
            }
            tokio::time::sleep(DELAY).await;
            match retry(&format!("{name} {id}"), || source.fetch(id)).await? {
                Some(raw) => {
                    match source.parse(&raw) {
                        Ok(products) => {
                            let eans = db.save_products(name, id, &products)?;
                            changes.remerge(db, eans)?;
                        }
                        Err(e) => warn!(source = name, id, "can't read: {e}"),
                    }
                    db.save_raw(name, id, &raw)?;
                }
                None => {
                    info!(source = name, id, "gone");
                    changes.remerge(db, db.remove(name, id)?)?;
                }
            }
        }
        changes.flush(search).await?;
        info!(source = name, listed = page.ids.len(), "page done");
        match page.next {
            Some(next) => {
                db.save_pass(name, &next, started)?;
                cursor = Some(next);
            }
            None => break,
        }
    }

    let unseen = db.unseen_since(name, started)?;
    info!(source = name, removed = unseen.len(), "pass done");
    for id in unseen {
        changes.remerge(db, db.remove(name, &id)?)?;
    }
    changes.flush(search).await?;
    db.finish_pass(name)?;
    Ok(())
}
