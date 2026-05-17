mod api;
mod crawl;
mod db;
mod merge;
mod product;
mod search;
mod sources;

use std::sync::Arc;

use db::Db;
use search::Search;
use sources::{norgesgruppen::NorgesGruppen, vetduat::VetDuAt};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt::init();
    let db = Arc::new(Db::open("hylla.db")?);
    let client = reqwest::Client::new();
    let search = Arc::new(Search::new(client.clone(), "http://localhost:7700"));
    search.setup().await?;

    let ng = NorgesGruppen::new(client.clone());
    let vd = VetDuAt::new(client);
    let (crawl_db, crawl_search) = (db.clone(), search.clone());
    tokio::spawn(async move { crawl::run(ng, &crawl_db, &crawl_search).await });
    let (crawl_db, crawl_search) = (db.clone(), search.clone());
    tokio::spawn(async move { crawl::run(vd, &crawl_db, &crawl_search).await });

    let listener = tokio::net::TcpListener::bind("0.0.0.0:3000").await?;
    axum::serve(listener, api::router(db, search)).await?;
    Ok(())
}
