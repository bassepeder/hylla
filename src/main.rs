mod db;
mod norgesgruppen;
mod product;

use std::time::Duration;

use db::Db;
use tracing::{info, warn};

const REFRESH_AFTER: i64 = 14 * 24 * 60 * 60;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt::init();
    let db = Db::open("hylla.db")?;
    let client = reqwest::Client::new();
    match std::env::args().nth(1).as_deref() {
        Some("crawl") => crawl(&db, &client).await,
        Some(ean) => lookup(&db, &client, ean).await,
        None => anyhow::bail!("usage: hylla crawl | hylla <ean>"),
    }
}

async fn lookup(db: &Db, client: &reqwest::Client, ean: &str) -> anyhow::Result<()> {
    match norgesgruppen::fetch(client, ean).await? {
        Some(raw) => {
            db.save_raw("meny", ean, &raw)?;
            let product = norgesgruppen::parse(&raw)?;
            println!("{}", serde_json::to_string_pretty(&product)?);
        }
        None => println!("Meny doesn't have {ean}"),
    }
    Ok(())
}

async fn crawl(db: &Db, client: &reqwest::Client) -> anyhow::Result<()> {
    for category in norgesgruppen::categories(client).await? {
        let mut page = 1;
        loop {
            let (eans, total) = norgesgruppen::list(client, &category, page).await?;
            for ean in &eans {
                if let Some(at) = db.fetched_at("meny", ean)?
                    && db::now() - at < REFRESH_AFTER
                {
                    continue;
                }
                tokio::time::sleep(Duration::from_millis(300)).await;
                match norgesgruppen::fetch(client, ean).await? {
                    Some(raw) => db.save_raw("meny", ean, &raw)?,
                    None => warn!(ean, "listed but not found"),
                }
            }
            info!(category, page, total, "page done");
            if eans.is_empty() || page * norgesgruppen::PAGE_SIZE >= total {
                break;
            }
            page += 1;
        }
    }
    Ok(())
}
