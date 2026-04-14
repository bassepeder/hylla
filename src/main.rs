mod norgesgruppen;
mod product;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let ean = std::env::args().nth(1).expect("usage: hylla <ean>");
    let client = reqwest::Client::new();
    match norgesgruppen::fetch(&client, &ean).await? {
        Some(raw) => {
            let product = norgesgruppen::parse(&raw)?;
            println!("{}", serde_json::to_string_pretty(&product)?);
        }
        None => println!("Meny doesn't have {ean}"),
    }
    Ok(())
}
