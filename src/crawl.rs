use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;
use tracing::{debug, error, info, warn};

use crate::config;
use crate::db::{self, Db};
use crate::merge::merge;
use crate::product::Merged;
use crate::search::Search;
use crate::sources::{Source, kassalapp, vetduat};

const REFRESH_AFTER: i64 = 14 * 24 * 60 * 60;
const BETWEEN_PASSES: Duration = Duration::from_secs(60 * 60);
const PROGRESS_EVERY: Duration = Duration::from_secs(5 * 60);
const RECHECK_PICTURE_AFTER: i64 = 30 * 24 * 60 * 60;

#[derive(Clone, Copy, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    #[default]
    NotRunning,
    Running,
    Waiting,
    Failed,
}

#[derive(Clone, Default, Serialize)]
pub struct Activity {
    pub state: State,
    #[serde(serialize_with = "db::utc_iso8601")]
    pub state_since: Option<i64>,
    pub error: Option<String>,
}

pub type Activities = Arc<Mutex<BTreeMap<&'static str, Activity>>>;

#[derive(Clone)]
pub struct Crawler {
    pub db: Arc<Db>,
    pub search: Arc<Search>,
    pub client: reqwest::Client,
    // https://hc-ping.com/<ping key>, one check per source
    pub healthcheck: Option<String>,
    pub activities: Activities,
}

impl Crawler {
    pub fn spawn(&self, source: impl Source + 'static) {
        let crawler = self.clone();
        tokio::spawn(async move { crawler.run(source).await });
    }

    async fn run(&self, source: impl Source) {
        let name = source.name();
        loop {
            self.set(name, State::Running, None);
            let result = pass(&source, &self.db, &self.search).await;
            if let Err(e) = &result {
                error!(source = name, "pass failed: {e:#}");
            }
            match &result {
                Ok(()) => self.set(name, State::Waiting, None),
                Err(e) => self.set(name, State::Failed, Some(format!("{e:#}"))),
            }
            self.report(name, result).await;
            tokio::time::sleep(BETWEEN_PASSES).await;
        }
    }

    fn set(&self, name: &'static str, state: State, error: Option<String>) {
        let activity = Activity {
            state,
            state_since: Some(db::now()),
            error,
        };
        self.activities.lock().unwrap().insert(name, activity);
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
            let mut merged = merge(db.source_products(&ean)?);
            if let Some(m) = &mut merged {
                m.discontinued = !db.listed(&ean)?;
                if m.product.image.is_none() {
                    m.product.image = db.picture(&ean)?;
                }
            }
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

async fn pass(source: &impl Source, db: &Db, search: &Search) -> anyhow::Result<()> {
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
        changes.remerge(db, db.mark_seen(name, &page.ids)?)?;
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
            tokio::time::sleep(source.delay()).await;
            fetched += 1;
            match retry(&format!("{name} {id}"), || source.fetch(id)).await? {
                Some(raw) => {
                    // Merging reads the listed flag from this row.
                    db.save_raw(name, id, &raw)?;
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
                }
                // People still scan things bought before they left the shelves.
                None => {
                    gone += 1;
                    debug!(source = name, id, "gone");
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

    // An empty listing means the source broke, not that every product left.
    if listed == 0 {
        anyhow::bail!("listed nothing");
    }
    let unlisted = db.unlist_unseen(name, started)?;
    let unlisted_count = unlisted.len();
    changes.remerge(db, unlisted)?;
    changes.flush(search).await?;
    db.finish_pass(name)?;

    info!(
        source = name,
        listed,
        fetched,
        unreadable,
        gone,
        unlisted = unlisted_count,
        "pass done"
    );
    Ok(())
}

// Kassalapp keeps products the stores have dropped.
pub async fn import_kassalapp(
    db: &Db,
    search: &Search,
    client: &reqwest::Client,
    key: &str,
) -> anyhow::Result<()> {
    const NAME: &str = "kassalapp";
    // Kassalapp's own rule is that a price is out of date after two weeks.
    let since = db.days_ago(14)?;
    let mut page = 1;
    // The same barcode comes once per store.
    let mut seen: HashMap<String, (usize, bool)> = HashMap::new();
    let mut changes = Changes::default();
    loop {
        tokio::time::sleep(Duration::from_millis(1100)).await;
        let what = format!("{NAME} page {page}");
        let Some(found) = retry(&what, || kassalapp::page(client, key, page, &since)).await? else {
            break;
        };
        for f in found {
            let ean = f.product.ean.clone();
            let (detail, sold) = seen.get(&ean).copied().unwrap_or((0, false));
            if f.detail > detail {
                db.save_raw(NAME, &ean, &f.raw)?;
                db.save_products(NAME, &ean, &[f.product])?;
            }
            seen.insert(ean.clone(), (detail.max(f.detail), sold || f.sold));
            db.set_listed(NAME, &ean, sold || f.sold)?;
            changes.remerge(db, vec![ean])?;
        }
        changes.flush(search).await?;
        if page % 50 == 0 {
            info!(page, products = seen.len(), "kassalapp import");
        }
        page += 1;
    }
    db.finish_pass(NAME)?;
    info!(products = seen.len(), "kassalapp import done");
    Ok(())
}

pub async fn pictures(db: Arc<Db>, search: Arc<Search>, client: reqwest::Client) {
    loop {
        match find_pictures(&db, &search, &client).await {
            Ok(found) => info!(found, "picture pass done"),
            Err(e) => error!("picture pass failed: {e:#}"),
        }
        tokio::time::sleep(BETWEEN_PASSES).await;
    }
}

async fn find_pictures(db: &Db, search: &Search, client: &reqwest::Client) -> anyhow::Result<u32> {
    let delay = config::delay("pictures");
    // VetDuAt answers 200 with this picture for a product it doesn't have.
    let placeholder = vetduat_picture(client, "unknown").await?.len();
    let since = db::now() - RECHECK_PICTURE_AFTER;
    let mut changes = Changes::default();
    let mut after = String::new();
    let mut found = 0;
    loop {
        let products = db.without_picture(&after, since, 200)?;
        let Some((last, _)) = products.last() else {
            break;
        };
        after = last.clone();
        for (ean, brand) in products {
            tokio::time::sleep(delay).await;
            let rema = ean.starts_with("703206")
                || brand.is_some_and(|b| b.to_lowercase().contains("rema"));
            let mut url = None;
            if rema {
                let path = format!("{ean}/{}", vetduat::REMA_GLN);
                if vetduat_picture(client, &path).await?.len() != placeholder {
                    url = Some(format!("/images/vetduat/{path}"));
                }
            }
            if url.is_none() && ean.len() == 13 {
                let coop = format!("https://cdcimg.coop.no/rte/RTE1{ean}.png");
                if client.head(&coop).send().await?.status().is_success() {
                    url = Some(coop);
                }
            }
            db.save_picture(&ean, url.as_deref())?;
            if url.is_some() {
                found += 1;
                changes.remerge(db, vec![ean])?;
            }
        }
        changes.flush(search).await?;
    }
    Ok(found)
}

async fn vetduat_picture(client: &reqwest::Client, path: &str) -> anyhow::Result<Vec<u8>> {
    let res = client
        .get(format!("{}/images/medium/{path}", vetduat::API))
        .header("Origin", vetduat::ORIGIN)
        .send()
        .await?
        .error_for_status()?;
    Ok(res.bytes().await?.to_vec())
}
