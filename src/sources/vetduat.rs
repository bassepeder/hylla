use serde::Deserialize;
use serde_json::{Value, json};

use super::{Page, Source};
use crate::product::{Nutrition, Product};

const API: &str = "https://vetduatbffapi.tradesolution.no/api";
// The API refuses requests from other origins.
const ORIGIN: &str = "https://vetduat.no";
const PAGE_SIZE: u64 = 1000;

#[derive(Deserialize)]
struct SearchResponse {
    products: Vec<SearchHit>,
    #[serde(rename = "searchMetadata")]
    metadata: SearchMetadata,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SearchHit {
    variant_identity_guid: String,
}

#[derive(Deserialize)]
struct SearchMetadata {
    count: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Response {
    felles_produktnavn: Option<String>,
    #[serde(default)]
    pakninger: Vec<Package>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Package {
    gtin: Value,
    markedsnavn: Option<String>,
    varemerke: Option<String>,
    firma_navn: Option<String>,
    ingredienser: Option<String>,
    #[serde(default)]
    deklarasjon_liste: Vec<String>,
}

pub struct VetDuAt {
    client: reqwest::Client,
}

impl VetDuAt {
    pub fn new(client: reqwest::Client) -> Self {
        Self { client }
    }
}

impl Source for VetDuAt {
    fn name(&self) -> &'static str {
        "vetduat"
    }

    async fn list(&self, cursor: Option<&str>) -> anyhow::Result<Page> {
        let skip: u64 = cursor.map(str::parse).transpose()?.unwrap_or(0);
        let body = json!({ "search": "*", "top": PAGE_SIZE, "skip": skip, "count": true });
        let res: SearchResponse = self
            .client
            .post(format!("{API}/products/search"))
            .header("Origin", ORIGIN)
            .json(&body)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        let ids: Vec<String> = res
            .products
            .into_iter()
            .map(|p| p.variant_identity_guid)
            .collect();
        let skip = skip + PAGE_SIZE;
        let next = (!ids.is_empty() && skip < res.metadata.count).then(|| skip.to_string());
        Ok(Page { ids, next })
    }

    async fn fetch(&self, id: &str) -> anyhow::Result<Option<String>> {
        let res = self
            .client
            .get(format!("{API}/products/{id}"))
            .header("Origin", ORIGIN)
            .send()
            .await?;
        if res.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        Ok(Some(res.error_for_status()?.text().await?))
    }

    fn parse(&self, raw: &str) -> anyhow::Result<Vec<Product>> {
        Ok(parse(raw)?)
    }
}

// A multipack has its own barcode.
fn parse(raw: &str) -> serde_json::Result<Vec<Product>> {
    let res: Response = serde_json::from_str(raw)?;
    let mut products = Vec::new();
    for p in res.pakninger {
        let ean = match &p.gtin {
            Value::String(s) => s.clone(),
            Value::Number(n) => n.to_string(),
            _ => continue,
        };
        let Some(name) = p
            .markedsnavn
            .or(res.felles_produktnavn.clone())
            .map(|n| n.trim().to_string())
            .filter(|n| !n.is_empty())
        else {
            continue;
        };
        products.push(Product {
            ean,
            name,
            brand: p.varemerke,
            vendor: p.firma_navn,
            ingredients: p.ingredienser.map(|i| i.trim().to_string()),
            nutrition: nutrition(&p.deklarasjon_liste),
            image: None,
        });
    }
    Ok(products)
}

// Lines look like "Energi kcal pr 100=362.0000".
fn nutrition(lines: &[String]) -> Nutrition {
    let mut n = Nutrition::default();
    for line in lines {
        let Some((label, value)) = line.split_once('=') else {
            continue;
        };
        let Ok(value) = value.trim().parse::<f64>() else {
            continue;
        };
        let label = label.to_lowercase();
        let field = if label.starts_with("energi kj") {
            &mut n.kj
        } else if label.starts_with("energi kcal") {
            &mut n.kcal
        } else if label.starts_with("fett (totalt)") {
            &mut n.fat
        } else if label.starts_with("mettede fettsyrer") {
            &mut n.saturated_fat
        } else if label.starts_with("karbohydrater") {
            &mut n.carbs
        } else if label.starts_with("sukkerarter") {
            &mut n.sugars
        } else if label.starts_with("kostfiber") {
            &mut n.fiber
        } else if label.starts_with("protein") {
            &mut n.protein
        } else if label.starts_with("salt") {
            &mut n.salt
        } else {
            continue;
        };
        *field = Some(value);
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_vetduat_product() {
        let products = parse(include_str!("../../fixtures/vetduat-flote.json")).unwrap();
        assert_eq!(products.len(), 1);
        let p = &products[0];
        assert_eq!(p.ean, "7025110172716");
        assert_eq!(p.name, "Änglamark Øko Fløte 38% Fett");
        assert_eq!(p.brand.as_deref(), Some("Änglamark"));
        assert_eq!(p.nutrition.kcal, Some(362.0));
        assert_eq!(p.nutrition.saturated_fat, Some(25.0));
        assert_eq!(p.nutrition.salt, Some(0.1));
    }
}
