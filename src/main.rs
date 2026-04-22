mod crawl;
mod db;
mod product;
mod sources;

use db::Db;
use sources::norgesgruppen::NorgesGruppen;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt::init();
    let db = Db::open("hylla.db")?;
    let client = reqwest::Client::new();
    crawl::pass(&NorgesGruppen::new(client), &db).await
}
