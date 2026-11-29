use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Map, Value};

use super::{Page, Source};
use crate::product::{Allergens, Nutrition, Product, Size, normalize_ean};

const SEARCH: &str = "https://search.openfoodfacts.org/search";
// Open Food Facts asks clients to name themselves.
const USER_AGENT: &str = "hylla/0.1";
const PAGE_SIZE: usize = 1000;
// Their main API allows 10 searches a minute.
const BETWEEN_SEARCHES: Duration = Duration::from_secs(6);
const FIELDS: &str = "code,product_name,product_name_nb,product_name_no,brands,\
    product_quantity,product_quantity_unit,ingredients_text,ingredients_text_nb,\
    ingredients_text_no,nutriments,allergens,traces,image_front_url";

// The names Meny and VetDuAt use
const ALLERGENS: [(&str, &str); 14] = [
    ("en:celery", "selleri"),
    ("en:crustaceans", "skalldyr"),
    ("en:eggs", "egg"),
    ("en:fish", "fisk"),
    ("en:gluten", "gluten"),
    ("en:lupin", "lupiner"),
    ("en:milk", "melk"),
    ("en:molluscs", "bløtdyr"),
    ("en:mustard", "sennep"),
    ("en:nuts", "nøtter"),
    ("en:peanuts", "peanøtter"),
    ("en:sesame-seeds", "sesam"),
    ("en:soybeans", "soya"),
    ("en:sulphur-dioxide-and-sulphites", "sulfitt"),
];

#[derive(Deserialize)]
struct SearchResponse {
    hits: Vec<Map<String, Value>>,
}

#[derive(Deserialize)]
struct Item {
    code: String,
    product_name: Option<String>,
    product_name_nb: Option<String>,
    product_name_no: Option<String>,
    #[serde(default)]
    brands: Vec<String>,
    product_quantity: Option<Value>,
    product_quantity_unit: Option<String>,
    ingredients_text: Option<String>,
    ingredients_text_nb: Option<String>,
    ingredients_text_no: Option<String>,
    #[serde(default)]
    nutriments: Map<String, Value>,
    #[serde(default)]
    allergens: Vec<String>,
    #[serde(default)]
    traces: Vec<String>,
    image_front_url: Option<String>,
}

// Product requests are limited to 15 a minute.
pub struct OpenFoodFacts {
    client: reqwest::Client,
    last_page: Mutex<HashMap<String, String>>,
}

impl OpenFoodFacts {
    pub fn new(client: reqwest::Client) -> Self {
        Self {
            client,
            last_page: Mutex::default(),
        }
    }
}

impl Source for OpenFoodFacts {
    fn name(&self) -> &'static str {
        "openfoodfacts"
    }

    // Paging by page number stops at 10,000 hits.
    async fn list(&self, cursor: Option<&str>) -> anyhow::Result<Page> {
        tokio::time::sleep(BETWEEN_SEARCHES).await;
        let mut query = r#"countries:"en:norway""#.to_string();
        if let Some(last) = cursor {
            query.push_str(&format!(" AND code:>{last}"));
        }
        let page_size = PAGE_SIZE.to_string();
        let res: SearchResponse = self
            .client
            .get(SEARCH)
            .header(reqwest::header::USER_AGENT, USER_AGENT)
            .query(&[
                ("q", query.as_str()),
                ("sort_by", "code"),
                ("page_size", &page_size),
                ("fields", FIELDS),
            ])
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        let mut last_page = HashMap::new();
        let mut ids = Vec::new();
        for hit in res.hits {
            let Some(code) = hit.get("code").and_then(Value::as_str) else {
                continue;
            };
            let code = code.to_string();
            let body = Value::Object(hit).to_string();
            if last_page.insert(code.clone(), body).is_none() {
                ids.push(code);
            }
        }
        *self.last_page.lock().unwrap() = last_page;
        let next = if ids.len() < PAGE_SIZE {
            None
        } else {
            ids.last().cloned()
        };
        Ok(Page { ids, next })
    }

    async fn fetch(&self, id: &str) -> anyhow::Result<Option<String>> {
        Ok(self.last_page.lock().unwrap().remove(id))
    }

    fn parse(&self, raw: &str) -> anyhow::Result<Vec<Product>> {
        Ok(parse(raw)?)
    }

    // `fetch` makes no request.
    fn delay(&self) -> Duration {
        Duration::ZERO
    }
}

fn parse(raw: &str) -> serde_json::Result<Vec<Product>> {
    let p: Item = serde_json::from_str(raw)?;
    if p.code.is_empty() || !p.code.bytes().all(|b| b.is_ascii_digit()) {
        return Ok(Vec::new());
    }
    let Some(name) = first_text([p.product_name_nb, p.product_name_no, p.product_name]) else {
        return Ok(Vec::new());
    };
    let size = p
        .product_quantity
        .as_ref()
        .and_then(number)
        .zip(p.product_quantity_unit)
        .and_then(|(amount, unit)| Size::new(amount, &unit));
    // Allergens are marked like _melk_.
    let ingredients = first_text([
        p.ingredients_text_nb,
        p.ingredients_text_no,
        p.ingredients_text,
    ])
    .map(|i| i.replace('_', ""));
    let per_100g = |key: &str| p.nutriments.get(&format!("{key}_100g")).and_then(number);
    Ok(vec![Product {
        ean: normalize_ean(&p.code),
        name,
        brand: p.brands.first().map(|b| brand(b)),
        vendor: None,
        category: None,
        origin: None,
        size,
        ingredients,
        nutrition: Nutrition {
            kcal: per_100g("energy-kcal"),
            kj: per_100g("energy-kj"),
            fat: per_100g("fat"),
            saturated_fat: per_100g("saturated-fat"),
            carbs: per_100g("carbohydrates"),
            sugars: per_100g("sugars"),
            fiber: per_100g("fiber"),
            protein: per_100g("proteins"),
            salt: per_100g("salt"),
        },
        allergens: Allergens {
            contains: allergens(&p.allergens),
            may_contain: allergens(&p.traces),
        },
        image: p.image_front_url,
    }])
}

fn first_text<const N: usize>(texts: [Option<String>; N]) -> Option<String> {
    texts
        .into_iter()
        .flatten()
        .map(|t| t.trim().to_string())
        .find(|t| !t.is_empty())
}

// Search only has brands as tags, like "xx:rema-1000".
fn brand(tag: &str) -> String {
    let name = tag.split_once(':').map_or(tag, |(_, name)| name);
    name.split('-')
        .map(|word| {
            let mut chars = word.chars();
            chars.next().map_or(String::new(), |c| {
                c.to_uppercase().chain(chars).collect::<String>()
            })
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

fn allergens(tags: &[String]) -> Vec<String> {
    tags.iter()
        .filter_map(|t| ALLERGENS.iter().find(|(tag, _)| tag == t))
        .map(|(_, name)| name.to_string())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_open_food_facts_product() {
        let products = parse(include_str!(
            "../../fixtures/openfoodfacts-kokesjokolade.json"
        ))
        .unwrap();
        assert_eq!(products.len(), 1);
        let p = &products[0];
        assert_eq!(p.ean, "7032069719084");
        assert_eq!(p.name, "Mørk Kokesjokolade");
        assert_eq!(p.brand.as_deref(), Some("Rema 1000"));
        assert_eq!(p.size, Size::new(100.0, "g"));
        assert_eq!(p.nutrition.kcal, Some(500.0));
        assert_eq!(p.nutrition.saturated_fat, Some(16.0));
        assert_eq!(p.nutrition.salt, Some(0.08));
        assert_eq!(p.allergens.contains, ["melk", "soya"]);
        assert_eq!(p.allergens.may_contain, ["gluten", "nøtter"]);
        assert!(
            p.ingredients
                .as_deref()
                .unwrap()
                .contains("mysepulver av melk")
        );
        assert!(p.image.is_some());
    }

    #[test]
    fn skips_products_without_a_name() {
        let raw = r#"{"code": "7000000000017", "product_name": " "}"#;
        assert!(parse(raw).unwrap().is_empty());
    }
}
