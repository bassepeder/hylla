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
