use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{Page, Source};
use crate::product::{Allergens, Nutrition, Product, Size, normalize_ean};

pub const API: &str = "https://vetduatbffapi.tradesolution.no/api";
// The API refuses requests from other origins.
pub const ORIGIN: &str = "https://vetduat.no";
// REMA 1000's supplier number
pub const REMA_GLN: &str = "7080004500624";
const PAGE_SIZE: u64 = 1000;
// Paging past this many hits returns nothing.
const MAX_HITS: u64 = 40_000;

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
    gln: Option<Value>,
    #[serde(default)]
    har_bilde: bool,
    #[serde(default)]
    er_storhusholdningsprodukt: bool,
    markedsnavn: Option<String>,
    varemerke: Option<String>,
    firma_navn: Option<String>,
    varegruppenavn: Option<String>,
    produksjonsland: Option<String>,
    mengde: Option<f64>,
    mengdetypeenhet: Option<String>,
    ingredienser: Option<String>,
    #[serde(default)]
    deklarasjon_liste: Vec<String>,
    #[serde(default)]
    allergener_inneholder: Vec<String>,
    #[serde(default)]
    allergener_kan_inneholde: Vec<String>,
}

// Paging stops at MAX_HITS.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Cursor {
    prefixes: Vec<String>,
    skip: u64,
}

impl Default for Cursor {
    fn default() -> Self {
        Self {
            prefixes: (0..10).map(|d| d.to_string()).collect(),
            skip: 0,
        }
    }
}

impl Cursor {
    fn split(&mut self, hits: u64) -> bool {
        if self.skip > 0 || hits <= MAX_HITS {
            return false;
        }
        let prefix = self.prefixes.remove(0);
        for d in (0..10).rev() {
            self.prefixes.insert(0, format!("{prefix}{d}"));
        }
        true
    }

    fn advance(&mut self, hits: u64, listed: usize) {
        self.skip += PAGE_SIZE;
        if listed == 0 || self.skip >= hits {
            self.prefixes.remove(0);
            self.skip = 0;
        }
    }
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
        let mut cursor: Cursor = cursor
            .map(serde_json::from_str)
            .transpose()?
            .unwrap_or_default();
        let Some(prefix) = cursor.prefixes.first() else {
            return Ok(Page::default());
        };
        let body = json!({
            "search": format!("{prefix}*"),
            "top": PAGE_SIZE,
            "skip": cursor.skip,
            "count": true,
        });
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
        let mut ids: Vec<String> = res
            .products
            .into_iter()
            .map(|p| p.variant_identity_guid)
            .collect();
        if cursor.split(res.metadata.count) {
            ids.clear();
        } else {
            cursor.advance(res.metadata.count, ids.len());
        }
        let next = if cursor.prefixes.is_empty() {
            None
        } else {
            Some(serde_json::to_string(&cursor)?)
        };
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
        if p.er_storhusholdningsprodukt {
            continue;
        }
        let Some(gtin) = text(&p.gtin) else {
            continue;
        };
        // Hylla's own route fetches these with the Origin header VetDuAt requires.
        let image = match p.gln.as_ref().and_then(text) {
            Some(gln) if p.har_bilde => Some(format!("/images/vetduat/{gtin}/{gln}")),
            _ => None,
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
            ean: normalize_ean(&gtin),
            name,
            brand: p.varemerke,
            vendor: p.firma_navn,
            category: p.varegruppenavn,
            origin: p.produksjonsland,
            size: p
                .mengde
                .zip(p.mengdetypeenhet)
                .and_then(|(amount, unit)| Size::new(amount, &unit)),
            ingredients: p.ingredienser.map(|i| i.trim().to_string()),
            nutrition: nutrition(&p.deklarasjon_liste),
            allergens: Allergens {
                contains: lowercase(p.allergener_inneholder),
                may_contain: lowercase(p.allergener_kan_inneholde),
            },
            image,
        });
    }
    Ok(products)
}

fn text(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn lowercase(names: Vec<String>) -> Vec<String> {
    names.into_iter().map(|n| n.to_lowercase()).collect()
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
    fn splits_a_prefix_with_too_many_hits() {
        let mut c = Cursor::default();
        assert!(c.split(97_000));
        assert_eq!(&c.prefixes[..3], ["00", "01", "02"]);
        assert_eq!(c.prefixes.len(), 19);

        assert!(!c.split(2500));
        c.advance(2500, 1000);
        c.advance(2500, 1000);
        assert_eq!((c.prefixes[0].as_str(), c.skip), ("00", 2000));
        assert!(!c.split(2500));
        c.advance(2500, 500);
        assert_eq!((c.prefixes[0].as_str(), c.skip), ("01", 0));
    }

    #[test]
    fn leaves_out_catering_packs() {
        let raw = r#"{"pakninger": [
            {"gtin": 1, "markedsnavn": "Kakao 250 g", "erStorhusholdningsprodukt": false},
            {"gtin": 2, "markedsnavn": "Kakao 5 kg", "erStorhusholdningsprodukt": true}
        ]}"#;
        let products = parse(raw).unwrap();
        assert_eq!(products.len(), 1);
        assert_eq!(products[0].ean, "1");
    }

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
        assert_eq!(p.allergens.contains, ["melk"]);
        assert_eq!(p.category.as_deref(), Some("Fløte"));
        assert_eq!(p.origin.as_deref(), Some("Norge"));
        assert_eq!(p.size, Size::new(300.0, "ml"));
        assert_eq!(
            p.image.as_deref(),
            Some("/images/vetduat/7025110172716/7080001438623")
        );
    }
}
