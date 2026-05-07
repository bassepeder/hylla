mod api;
mod crawl;
mod db;
mod merge;
mod product;
mod sources;

use std::sync::Arc;

use db::Db;
use sources::{norgesgruppen::NorgesGruppen, vetduat::VetDuAt};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt::init();
    let db = Arc::new(Db::open("hylla.db")?);
    let client = reqwest::Client::new();

    let ng = NorgesGruppen::new(client.clone());
    let vd = VetDuAt::new(client);
    let crawl_db = db.clone();
    tokio::spawn(async move { crawl::run(ng, &crawl_db).await });
    let crawl_db = db.clone();
    tokio::spawn(async move { crawl::run(vd, &crawl_db).await });

    let listener = tokio::net::TcpListener::bind("0.0.0.0:3000").await?;
    axum::serve(listener, api::router(db)).await?;
    Ok(())
}
