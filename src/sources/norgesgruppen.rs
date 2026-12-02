use serde::{Deserialize, Serialize};

use super::{Page, Source};
use crate::product::{Allergens, Nutrition, Product, Size, normalize_ean};

const API: &str = "https://platform-rest-prod.ngdata.no/api";

pub struct Chain {
    name: &'static str,
    id: u32,
    // The chain's online store
    store: &'static str,
}

pub const MENY: Chain = Chain {
    name: "meny",
    id: 1300,
    store: "7080001150488",
};
pub const SPAR: Chain = Chain {
    name: "spar",
    id: 1210,
    store: "7080001278137",
};
pub const JOKER: Chain = Chain {
    name: "joker",
    id: 1220,
    store: "7080001215606",
};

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
    category_name: Option<String>,
    country_of_origin: Option<String>,
    measurement_type: Option<String>,
    measurement_value: Option<f64>,
    ingredients: Option<String>,
    #[serde(default)]
    nutritional_content: Vec<Nutrient>,
    #[serde(default)]
    allergens: Vec<Allergen>,
    image_path: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Allergen {
    code: String,
    display_name: String,
}

#[derive(Deserialize)]
struct Nutrient {
    name: String,
    amount: f64,
}

const PAGE_SIZE: u64 = 1000;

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

// The search returns at most 10,000 results.
#[derive(Serialize, Deserialize)]
struct Cursor {
    categories: Vec<String>,
    page: u64,
}

pub struct NorgesGruppen {
    client: reqwest::Client,
    chain: Chain,
}

impl NorgesGruppen {
    pub fn new(client: reqwest::Client, chain: Chain) -> Self {
        Self { client, chain }
    }

    async fn search(
        &self,
        page_size: u64,
        page: u64,
        category: Option<&str>,
    ) -> anyhow::Result<SearchResponse> {
        let mut query = vec![
            ("search", String::new()),
            ("page_size", page_size.to_string()),
            ("page", page.to_string()),
            ("store_id", self.chain.store.to_string()),
            ("full_response", "true".to_string()),
        ];
        if let Some(c) = category {
            query.push(("facet", format!("Categories:{c}")));
        }
        let url = format!("{API}/episearch/{}/products", self.chain.id);
        let res = self.client.get(url).query(&query).send().await?;
        Ok(res.error_for_status()?.json().await?)
    }

    async fn categories(&self) -> anyhow::Result<Vec<String>> {
        let res = self.search(0, 1, None).await?;
        let aggs = res
            .aggregations
            .ok_or_else(|| anyhow::anyhow!("no categories in the response"))?;
        Ok(aggs.categories.buckets.into_iter().map(|b| b.key).collect())
    }
}

impl Source for NorgesGruppen {
    fn name(&self) -> &'static str {
        self.chain.name
    }

    async fn list(&self, cursor: Option<&str>) -> anyhow::Result<Page> {
        let mut cursor = match cursor {
            Some(c) => serde_json::from_str(c)?,
            None => Cursor {
                categories: self.categories().await?,
                page: 1,
            },
        };
        let Some(category) = cursor.categories.first() else {
            return Ok(Page::default());
        };
        let res = self.search(PAGE_SIZE, cursor.page, Some(category)).await?;
        let ids: Vec<String> = res.hits.hits.into_iter().map(|h| h.content_id).collect();
        if ids.is_empty() || cursor.page * PAGE_SIZE >= res.hits.total {
            cursor.categories.remove(0);
            cursor.page = 1;
        } else {
            cursor.page += 1;
        }
        let next = if cursor.categories.is_empty() {
            None
        } else {
            Some(serde_json::to_string(&cursor)?)
        };
        Ok(Page { ids, next })
    }

    async fn fetch(&self, id: &str) -> anyhow::Result<Option<String>> {
        let Chain {
            id: chain, store, ..
        } = self.chain;
        let url = format!("{API}/products/{chain}/{store}/{id}?full_response=true");
        let res = self.client.get(url).send().await?;
        if res.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        Ok(Some(res.error_for_status()?.text().await?))
    }

    fn parse(&self, raw: &str) -> anyhow::Result<Vec<Product>> {
        Ok(vec![parse(raw)?])
    }
}

fn parse(raw: &str) -> serde_json::Result<Product> {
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
    let mut allergens = Allergens::default();
    for a in item.allergens {
        let name = a.display_name.to_lowercase();
        match a.code.as_str() {
            "JA" => allergens.contains.push(name),
            "KAN" => allergens.may_contain.push(name),
            _ => {}
        }
    }
    Ok(Product {
        ean: normalize_ean(&item.ean),
        name: item.title.trim().to_string(),
        brand: item.brand,
        vendor: item.vendor,
        category: item.category_name,
        origin: item.country_of_origin,
        size: item
            .measurement_value
            .zip(item.measurement_type)
            .and_then(|(amount, unit)| Size::new(amount, &unit)),
        ingredients: item.ingredients,
        nutrition,
        allergens,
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
        let p = parse(include_str!("../../fixtures/meny-lettmelk.json")).unwrap();
        assert_eq!(p.ean, "7048840000548");
        assert_eq!(p.name, "Lettmelk 1%");
        assert_eq!(p.brand.as_deref(), Some("Q"));
        assert_eq!(p.nutrition.kcal, Some(42.0));
        assert_eq!(p.nutrition.protein, Some(3.7));
        assert_eq!(p.nutrition.fiber, None);
        assert_eq!(p.allergens.contains, ["melk"]);
        assert!(p.allergens.may_contain.is_empty());
        assert_eq!(p.category.as_deref(), Some("Meieri & egg"));
        assert_eq!(p.origin.as_deref(), Some("Norge"));
        assert_eq!(p.size, Size::new(1750.0, "ml"));
        assert_eq!(
            p.image.as_deref(),
            Some("https://bilder.ngdata.no/7048840000548/meny/medium.jpg")
        );
    }
}
