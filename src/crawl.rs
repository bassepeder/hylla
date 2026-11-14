use std::sync::Arc;
use std::time::{Duration, Instant};

use tracing::{debug, error, info, warn};

use crate::config;
use crate::db::{self, Db};
use crate::merge::merge;
use crate::product::Merged;
use crate::search::Search;
use crate::sources::Source;

const REFRESH_AFTER: i64 = 14 * 24 * 60 * 60;
const BETWEEN_PASSES: Duration = Duration::from_secs(60 * 60);
const PROGRESS_EVERY: Duration = Duration::from_secs(5 * 60);
// Missing more than this is more likely a broken listing than products leaving the shelves.
const MAX_REMOVED: f64 = 0.1;

#[derive(Clone)]
pub struct Crawler {
    pub db: Arc<Db>,
    pub search: Arc<Search>,
    pub client: reqwest::Client,
    // https://hc-ping.com/<ping key>, one check per source
    pub healthcheck: Option<String>,
}

impl Crawler {
    pub fn spawn(&self, source: impl Source + 'static) {
        let crawler = self.clone();
        tokio::spawn(async move { crawler.run(source).await });
    }

    async fn run(&self, source: impl Source) {
        loop {
            let delay = config::delay(source.name());
            let result = pass(&source, &self.db, &self.search, delay).await;
            if let Err(e) = &result {
                error!(source = source.name(), "pass failed: {e:#}");
            }
            self.report(source.name(), result).await;
            tokio::time::sleep(BETWEEN_PASSES).await;
        }
    }

    async fn report(&self, name: &str, result: anyhow::Result<()>) {
        let Some(base) = &self.healthcheck else {
            return;
        };
        let (url, body) = match result {
            Ok(()) => (format!("{base}/{name}?create=1"), String::new()),
            Err(e) => (format!("{base}/{name}/fail?create=1"), format!("{e:#}")),
        };
        if let Err(e) = self.client.post(url).body(body).send().await {
            warn!(source = name, "healthcheck ping failed: {e}");
        }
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

pub async fn pass(
    source: &impl Source,
    db: &Db,
    search: &Search,
    delay: Duration,
) -> anyhow::Result<()> {
    let name = source.name();
    let (mut cursor, started) = match db.unfinished_pass(name)? {
        Some((cursor, started)) => {
            info!(source = name, "continuing the last pass");
            (Some(cursor), started)
        }
        None => (None, db::now()),
    };
    let mut changes = Changes::default();
    let (mut listed, mut fetched, mut unreadable, mut gone) = (0, 0, 0, 0);
    let mut logged = Instant::now();
    loop {
        let page = retry(&format!("{name} list"), || source.list(cursor.as_deref())).await?;
        db.mark_seen(name, &page.ids)?;
        listed += page.ids.len();
        for id in &page.ids {
            if logged.elapsed() > PROGRESS_EVERY {
                info!(source = name, listed, fetched, unreadable, gone, "progress");
                logged = Instant::now();
            }
            if let Some(at) = db.fetched_at(name, id)?
                && db::now() - at < REFRESH_AFTER
            {
                continue;
            }
            tokio::time::sleep(delay).await;
            fetched += 1;
            match retry(&format!("{name} {id}"), || source.fetch(id)).await? {
                Some(raw) => {
                    match source.parse(&raw) {
                        Ok(products) => {
                            let eans = db.save_products(name, id, &products)?;
                            changes.remerge(db, eans)?;
                        }
                        Err(e) => {
                            unreadable += 1;
                            warn!(source = name, id, "can't read: {e}");
                        }
                    }
                    db.save_raw(name, id, &raw)?;
                }
                None => {
                    gone += 1;
                    debug!(source = name, id, "gone");
                    changes.remerge(db, db.remove(name, id)?)?;
                }
            }
        }
        changes.flush(search).await?;
        debug!(source = name, page = page.ids.len(), "page done");
        match page.next {
            Some(next) => {
                db.save_pass(name, &next, started)?;
                cursor = Some(next);
            }
            None => break,
        }
    }

    changes.flush(search).await?;
    db.finish_pass(name)?;

    let unseen = db.unseen_since(name, started)?;
    let total = db.fetched_count(name)?;
    if unseen.len() as f64 > total as f64 * MAX_REMOVED {
        anyhow::bail!(
            "{} of {total} products weren't listed, keeping them",
            unseen.len()
        );
    }
    info!(
        source = name,
        listed,
        fetched,
        unreadable,
        gone,
        removed = unseen.len(),
        "pass done"
    );
    for id in unseen {
        changes.remerge(db, db.remove(name, &id)?)?;
    }
    changes.flush(search).await
}
