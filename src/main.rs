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
use crawl::{Activities, Crawler};
use db::Db;
use search::Search;
use sources::norgesgruppen::{self, NorgesGruppen};
use sources::{openfoodfacts::OpenFoodFacts, vetduat::VetDuAt};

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
    if std::env::args().nth(1).as_deref() == Some("import-kassalapp") {
        let key = std::env::var("KASSAL_API_KEY")?;
        return crawl::import_kassalapp(&db, &search, &client, &key).await;
    }
    if search.count().await? == 0 {
        let (db, search) = (db.clone(), search.clone());
        tokio::spawn(async move {
            if let Err(e) = reindex(&db, &search).await {
                tracing::error!("reindexing failed: {e:#}");
            }
        });
    }

    let crawler = Crawler {
        db: db.clone(),
        search: search.clone(),
        client: client.clone(),
        healthcheck: config.healthcheck,
        activities: Activities::default(),
    };

    let serve_only = std::env::args().nth(1).as_deref() == Some("serve");
    if serve_only {
        tracing::info!("serving the API only, not crawling");
    } else {
        for chain in [
            norgesgruppen::MENY,
            norgesgruppen::SPAR,
            norgesgruppen::JOKER,
        ] {
            crawler.spawn(NorgesGruppen::new(client.clone(), chain));
        }
        crawler.spawn(VetDuAt::new(client.clone()));
        crawler.spawn(OpenFoodFacts::new(client.clone()));
        tokio::spawn(crawl::pictures(db.clone(), search.clone(), client.clone()));
    }

    let listener = tokio::net::TcpListener::bind(&config.listen).await?;
    let api = api::router(db, search, client, crawler.activities.clone());
    axum::serve(listener, api)
        .with_graceful_shutdown(shutdown())
        .await?;
    Ok(())
}

// As PID 1 in a container, nothing stops the process on SIGTERM unless it handles it.
async fn shutdown() {
    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        .expect("can't listen for SIGTERM");
    tokio::select! {
        _ = term.recv() => {}
        _ = tokio::signal::ctrl_c() => {}
    }
    tracing::info!("shutting down");
}

async fn reindex(db: &Db, search: &Search) -> anyhow::Result<()> {
    let mut last = String::new();
    let mut count = 0;
    loop {
        let products = db.products_after(&last, 1000)?;
        let Some(p) = products.last() else {
            break;
        };
        last = p.product.ean.clone();
        count += products.len();
        search.index(&products).await?;
    }
    tracing::info!(count, "search index filled from the database");
    Ok(())
}
