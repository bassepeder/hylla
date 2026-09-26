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
use crawl::Crawler;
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

    let crawler = Crawler {
        db: db.clone(),
        search: search.clone(),
        client: client.clone(),
        healthcheck: config.healthcheck,
    };
    crawler.spawn(NorgesGruppen::new(client.clone()));
    crawler.spawn(VetDuAt::new(client.clone()));

    let listener = tokio::net::TcpListener::bind(&config.listen).await?;
    axum::serve(listener, api::router(db, search, client)).await?;
    Ok(())
}
