mod api;
mod config;
mod crawl;
mod db;
mod merge;
mod product;
mod search;
mod sources;

use std::sync::Arc;

use config::Config;
use db::Db;
use search::Search;
use sources::{norgesgruppen::NorgesGruppen, vetduat::VetDuAt};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt::init();
    let config = Config::from_env();
    let db = Arc::new(Db::open(&config.database)?);
    let client = reqwest::Client::new();
    let search = Arc::new(Search::new(
        client.clone(),
        &config.meili_url,
        config.meili_key,
    ));
    search.setup().await?;

    let ng = NorgesGruppen::new(client.clone());
    let vd = VetDuAt::new(client);
    let (crawl_db, crawl_search) = (db.clone(), search.clone());
    tokio::spawn(async move { crawl::run(ng, &crawl_db, &crawl_search).await });
    let (crawl_db, crawl_search) = (db.clone(), search.clone());
    tokio::spawn(async move { crawl::run(vd, &crawl_db, &crawl_search).await });

    let listener = tokio::net::TcpListener::bind(&config.listen).await?;
    axum::serve(listener, api::router(db, search)).await?;
    Ok(())
}
