mod crawl;
mod db;
mod merge;
mod product;
mod sources;

use db::Db;
use sources::{norgesgruppen::NorgesGruppen, vetduat::VetDuAt};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt::init();
    let db = Db::open("hylla.db")?;
    let client = reqwest::Client::new();
    let ng = NorgesGruppen::new(client.clone());
    let vd = VetDuAt::new(client);
    let (ng, vd) = tokio::join!(crawl::pass(&ng, &db), crawl::pass(&vd, &db));
    ng.and(vd)
}
