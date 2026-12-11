use serde::Deserialize;
use serde_json::Value;

use crate::product::{Allergens, Nutrition, Product, Size, normalize_ean};

const API: &str = "https://kassal.app/api/v1";
const PAGE_SIZE: u32 = 100;

#[derive(Deserialize)]
struct Response {
    data: Vec<Value>,
}

#[derive(Deserialize)]
struct Row {
    ean: Option<String>,
    name: Option<String>,
    brand: Option<String>,
    vendor: Option<String>,
    #[serde(default)]
    category: Option<Vec<Category>>,
    ingredients: Option<String>,
    weight: Option<f64>,
    weight_unit: Option<String>,
    image: Option<String>,
    #[serde(default)]
    nutrition: Vec<Nutrient>,
    #[serde(default)]
    allergens: Vec<Allergen>,
    #[serde(default)]
    price_history: Vec<Price>,
}

#[derive(Deserialize)]
struct Category {
    name: String,
}

#[derive(Deserialize)]
struct Nutrient {
    code: String,
    amount: Option<f64>,
}

#[derive(Deserialize)]
struct Allergen {
    display_name: String,
    contains: String,
}

#[derive(Deserialize)]
struct Price {
    date: Option<String>,
}

pub struct Found {
    pub raw: String,
    pub product: Product,
    pub sold: bool,
    // More is better when two stores have the same barcode.
    pub detail: usize,
}

// One row per store and barcode, and an empty page at the end.
pub async fn page(
    client: &reqwest::Client,
    key: &str,
    page: u32,
    since: &str,
) -> anyhow::Result<Option<Vec<Found>>> {
    let res: Response = client
        .get(format!("{API}/products"))
        .bearer_auth(key)
        .query(&[
            ("size", PAGE_SIZE.to_string()),
            ("page", page.to_string()),
            ("sort", "date_asc".to_string()),
            ("exclude_without_ean", "1".to_string()),
        ])
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    if res.data.is_empty() {
        return Ok(None);
    }
    let found = res.data.iter().filter_map(|row| read(row, since)).collect();
    Ok(Some(found))
}

fn read(value: &Value, since: &str) -> Option<Found> {
    let row: Row = serde_json::from_value(value.clone()).ok()?;
    let ean = row.ean.filter(|e| is_product_code(e))?;
    let name = row
        .name
        .map(|n| n.trim().to_string())
        .filter(|n| !n.is_empty())?;
    let nutrition = nutrition(&row.nutrition);
    // Without energy it's most likely not food.
    if !nutrition.has_energy() {
        return None;
    }
    let size = row
        .weight
        .zip(row.weight_unit)
        .and_then(|(amount, unit)| Size::new(amount, if unit == "piece" { "stk" } else { &unit }));
    let mut allergens = Allergens::default();
    for a in row.allergens {
        let name = a.display_name.to_lowercase();
        match a.contains.as_str() {
            "YES" => allergens.contains.push(name),
            "CAN_CONTAIN_TRACES" => allergens.may_contain.push(name),
            _ => {}
        }
    }
    let sold = row
        .price_history
        .iter()
        .any(|p| p.date.as_deref().is_some_and(|date| date >= since));
    let product = Product {
        ean: normalize_ean(&ean),
        name,
        // Some brands come as "Toro¤Orkla".
        brand: row
            .brand
            .and_then(|b| b.split('¤').next().map(|b| b.trim().to_string()))
            .filter(|b| !b.is_empty()),
        vendor: row.vendor,
        category: row
            .category
            .and_then(|c| c.into_iter().next())
            .map(|c| c.name),
        origin: None,
        size,
        ingredients: row.ingredients.map(|i| plain(&i)).filter(|i| !i.is_empty()),
        nutrition,
        allergens,
        // Kassalapp's links to VetDuAt's pictures are dead.
        image: row.image.filter(|i| !i.contains("vetduat.no")),
    };
    let detail = row.nutrition.len() + product.ingredients.as_ref().map_or(0, |i| i.len());
    Some(Found {
        raw: value.to_string(),
        product,
        sold,
        detail,
    })
}

// Leaves out weighed goods priced in the barcode (2...), books and magazines (977-979)
// and the 14-digit codes on whole cases.
fn is_product_code(ean: &str) -> bool {
    let digits = ean.bytes().all(|b| b.is_ascii_digit());
    let weighed = ean.len() == 13 && ean.starts_with('2');
    let printed = ["977", "978", "979"].iter().any(|p| ean.starts_with(p));
    digits && (8..=13).contains(&ean.len()) && !weighed && !printed
}

fn nutrition(rows: &[Nutrient]) -> Nutrition {
    let mut n = Nutrition::default();
    // Some products have every value at 0.
    if rows.iter().all(|r| r.amount.unwrap_or(0.0) == 0.0) {
        return n;
    }
    for r in rows {
        let field = match r.code.as_str() {
            "energi_kcal" => &mut n.kcal,
            "energi_kj" => &mut n.kj,
            "fett_totalt" => &mut n.fat,
            "mettet_fett" => &mut n.saturated_fat,
            "karbohydrater" => &mut n.carbs,
            "sukkerarter" => &mut n.sugars,
            "kostfiber" => &mut n.fiber,
            "protein" => &mut n.protein,
            "salt" => &mut n.salt,
            _ => continue,
        };
        *field = r.amount;
    }
    n
}

// Ingredient lists come with <b> around allergens and entities like &#248;.
fn plain(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if c == '<'
            && let Some(end) = rest.find('>')
        {
            rest = &rest[end + 1..];
        } else if c == '&'
            && let Some(end) = rest.find(';').filter(|end| *end <= 8)
            && let Some(decoded) = entity(&rest[1..end])
        {
            out.push(decoded);
            rest = &rest[end + 1..];
        } else {
            out.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn entity(name: &str) -> Option<char> {
    if let Some(code) = name.strip_prefix('#') {
        let code = match code.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16).ok()?,
            None => code.parse().ok()?,
        };
        return char::from_u32(code);
    }
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "nbsp" => ' ',
        "oslash" => 'ø',
        "aring" => 'å',
        "aelig" => 'æ',
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const SINCE: &str = "2026-11-27";

    fn row() -> Value {
        json!({
            "ean": "7032069719084",
            "name": " Mørk Kokesjokolade ",
            "brand": "Rema 1000¤Rema",
            "vendor": "Rema 1000",
            "category": [{"id": 1, "depth": -1, "name": "Snacks & godteri"}, {"id": 2, "depth": 0, "name": "Sjokolade"}],
            "ingredients": "Kakaomasse, <b>melk</b>, s&#248;tstoff &amp; salt",
            "weight": 100, "weight_unit": "g",
            "image": "https://api.vetduat.no/api/images/large/7032069719084",
            "nutrition": [{"code": "energi_kcal", "amount": 500}, {"code": "protein", "amount": 6}],
            "allergens": [
                {"display_name": "Melk", "contains": "YES"},
                {"display_name": "Nøtter", "contains": "CAN_CONTAIN_TRACES"},
                {"display_name": "Egg", "contains": "NO"}
            ],
            "price_history": [{"price": 20, "date": "2024-09-18T05:00:15.000000Z"}]
        })
    }

    #[test]
    fn reads_a_row() {
        let found = read(&row(), SINCE).unwrap();
        let p = found.product;
        assert_eq!(p.name, "Mørk Kokesjokolade");
        assert_eq!(p.brand.as_deref(), Some("Rema 1000"));
        assert_eq!(p.category.as_deref(), Some("Snacks & godteri"));
        assert_eq!(
            p.ingredients.as_deref(),
            Some("Kakaomasse, melk, søtstoff & salt")
        );
        assert_eq!(p.nutrition.kcal, Some(500.0));
        assert_eq!(p.allergens.contains, ["melk"]);
        assert_eq!(p.allergens.may_contain, ["nøtter"]);
        assert_eq!(p.size, Size::new(100.0, "g"));
        assert_eq!(p.image, None);
        assert!(!found.sold);
    }

    #[test]
    fn a_recent_price_means_still_sold() {
        let mut r = row();
        r["price_history"] = json!([{"price": 20, "date": "2026-12-05T05:00:15.000000Z"}]);
        assert!(read(&r, SINCE).unwrap().sold);
    }

    #[test]
    fn skips_what_is_not_food() {
        let mut no_energy = row();
        no_energy["nutrition"] =
            json!([{"code": "energi_kcal", "amount": 0}, {"code": "protein", "amount": 0}]);
        assert!(read(&no_energy, SINCE).is_none());
        for ean in ["2000115400007", "9788241956935", "17038010055680"] {
            let mut r = row();
            r["ean"] = json!(ean);
            assert!(read(&r, SINCE).is_none(), "{ean}");
        }
    }
}
