use std::time::Duration;

use tracing::{error, info, warn};

use crate::db::{self, Db};
use crate::merge::merge;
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

pub async fn pass(source: &impl Source, db: &Db, search: &Search) -> anyhow::Result<()> {
    let name = source.name();
    let mut cursor = None;
    loop {
        let page = retry(&format!("{name} list"), || source.list(cursor.as_deref())).await?;
        let mut changed = Vec::new();
        let mut gone = Vec::new();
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
                            db.save_products(name, id, &products)?;
                            for p in &products {
                                let merged = merge(db.source_products(&p.ean)?);
                                db.save_merged(&p.ean, merged.as_ref())?;
                                match merged {
                                    Some(m) => changed.push(m),
                                    None => gone.push(p.ean.clone()),
                                }
                            }
                        }
                        Err(e) => warn!(source = name, id, "can't read: {e}"),
                    }
                    db.save_raw(name, id, &raw)?;
                }
                None => warn!(source = name, id, "listed but not found"),
            }
        }
        search.index(&changed).await?;
        search.remove(&gone).await?;
        info!(source = name, listed = page.ids.len(), "page done");
        match page.next {
            Some(next) => cursor = Some(next),
            None => return Ok(()),
        }
    }
}
