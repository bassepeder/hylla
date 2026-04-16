mod db;
mod norgesgruppen;
mod product;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let ean = std::env::args().nth(1).expect("usage: hylla <ean>");
    let db = db::Db::open("hylla.db")?;
    let client = reqwest::Client::new();
    match norgesgruppen::fetch(&client, &ean).await? {
        Some(raw) => {
            db.save_raw("meny", &ean, &raw)?;
            let product = norgesgruppen::parse(&raw)?;
            println!("{}", serde_json::to_string_pretty(&product)?);
        }
        None => println!("Meny doesn't have {ean}"),
    }
    Ok(())
}
