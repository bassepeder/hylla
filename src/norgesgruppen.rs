use serde::Deserialize;

use crate::product::{Nutrition, Product};

const API: &str = "https://platform-rest-prod.ngdata.no/api";
const MENY: u32 = 1300;
// Meny's online store
const STORE: &str = "7080001150488";

#[derive(Deserialize)]
struct Response {
    #[serde(rename = "_source")]
    source: Item,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Item {
    ean: String,
    title: String,
    brand: Option<String>,
    vendor: Option<String>,
    ingredients: Option<String>,
    #[serde(default)]
    nutritional_content: Vec<Nutrient>,
    image_path: Option<String>,
}

#[derive(Deserialize)]
struct Nutrient {
    name: String,
    amount: f64,
}

pub const PAGE_SIZE: u64 = 1000;

#[derive(Deserialize)]
struct SearchResponse {
    hits: Hits,
    aggregations: Option<Aggregations>,
}

#[derive(Deserialize)]
struct Hits {
    total: u64,
    hits: Vec<Hit>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Hit {
    content_id: String,
}

#[derive(Deserialize)]
struct Aggregations {
    #[serde(rename = "Categories")]
    categories: Buckets,
}

#[derive(Deserialize)]
struct Buckets {
    buckets: Vec<Bucket>,
}

#[derive(Deserialize)]
struct Bucket {
    key: String,
}

async fn search(
    client: &reqwest::Client,
    page_size: u64,
    page: u64,
    category: Option<&str>,
) -> anyhow::Result<SearchResponse> {
    let mut query = vec![
        ("search", String::new()),
        ("page_size", page_size.to_string()),
        ("page", page.to_string()),
        ("store_id", STORE.to_string()),
        ("full_response", "true".to_string()),
    ];
    if let Some(c) = category {
        query.push(("facet", format!("Categories:{c}")));
    }
    let url = format!("{API}/episearch/{MENY}/products");
    let res = client.get(url).query(&query).send().await?;
    Ok(res.error_for_status()?.json().await?)
}

// The search returns at most 10,000 results.
pub async fn categories(client: &reqwest::Client) -> anyhow::Result<Vec<String>> {
    let res = search(client, 0, 1, None).await?;
    let aggs = res
        .aggregations
        .ok_or_else(|| anyhow::anyhow!("no categories in the response"))?;
    Ok(aggs.categories.buckets.into_iter().map(|b| b.key).collect())
}

// Pages start at 1.
pub async fn list(
    client: &reqwest::Client,
    category: &str,
    page: u64,
) -> anyhow::Result<(Vec<String>, u64)> {
    let res = search(client, PAGE_SIZE, page, Some(category)).await?;
    let eans = res.hits.hits.into_iter().map(|h| h.content_id).collect();
    Ok((eans, res.hits.total))
}

pub async fn fetch(client: &reqwest::Client, ean: &str) -> anyhow::Result<Option<String>> {
    let url = format!("{API}/products/{MENY}/{STORE}/{ean}?full_response=true");
    let res = client.get(url).send().await?;
    if res.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    Ok(Some(res.error_for_status()?.text().await?))
}

pub fn parse(raw: &str) -> serde_json::Result<Product> {
    let item = serde_json::from_str::<Response>(raw)?.source;
    let mut nutrition = Nutrition::default();
    for n in item.nutritional_content {
        let field = match n.name.as_str() {
            "energi_kcal" => &mut nutrition.kcal,
            "energi_kj" => &mut nutrition.kj,
            "fett_totalt" => &mut nutrition.fat,
            "mettet_fett" => &mut nutrition.saturated_fat,
            "karbohydrater" => &mut nutrition.carbs,
            "sukkerarter" => &mut nutrition.sugars,
            "kostfiber" => &mut nutrition.fiber,
            "protein" => &mut nutrition.protein,
            "salt" => &mut nutrition.salt,
            _ => continue,
        };
        *field = Some(n.amount);
    }
    Ok(Product {
        ean: item.ean,
        name: item.title.trim().to_string(),
        brand: item.brand,
        vendor: item.vendor,
        ingredients: item.ingredients,
        nutrition,
        image: item
            .image_path
            .map(|p| format!("https://bilder.ngdata.no/{p}/medium.jpg")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_meny_product() {
        let p = parse(include_str!("../fixtures/meny-lettmelk.json")).unwrap();
        assert_eq!(p.ean, "7048840000548");
        assert_eq!(p.name, "Lettmelk 1%");
        assert_eq!(p.brand.as_deref(), Some("Q"));
        assert_eq!(p.nutrition.kcal, Some(42.0));
        assert_eq!(p.nutrition.protein, Some(3.7));
        assert_eq!(p.nutrition.fiber, None);
        assert_eq!(
            p.image.as_deref(),
            Some("https://bilder.ngdata.no/7048840000548/meny/medium.jpg")
        );
    }
}
