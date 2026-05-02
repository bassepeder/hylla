use crate::product::{Merged, Nutrition, Product};

// NorgesGruppen's names are shorter, without the size and brand.
const PRIORITY: [&str; 2] = ["norgesgruppen", "vetduat"];

fn rank(source: &str) -> usize {
    PRIORITY
        .iter()
        .position(|s| *s == source)
        .unwrap_or(PRIORITY.len())
}

pub fn merge(mut parts: Vec<(String, Product)>) -> Option<Merged> {
    parts.sort_by_key(|(source, _)| rank(source));
    let first = |f: fn(&Product) -> Option<&String>| {
        parts
            .iter()
            .find_map(|(_, p)| f(p).filter(|s| !s.is_empty()))
            .cloned()
    };
    let number = |f: fn(&Nutrition) -> Option<f64>| parts.iter().find_map(|(_, p)| f(&p.nutrition));
    let (_, top) = parts.first()?;
    let product = Product {
        ean: top.ean.clone(),
        name: parts
            .iter()
            .map(|(_, p)| &p.name)
            .find(|n| !n.is_empty())
            .cloned()
            .unwrap_or_default(),
        brand: first(|p| p.brand.as_ref()),
        vendor: first(|p| p.vendor.as_ref()),
        ingredients: first(|p| p.ingredients.as_ref()),
        nutrition: Nutrition {
            kcal: number(|n| n.kcal),
            kj: number(|n| n.kj),
            fat: number(|n| n.fat),
            saturated_fat: number(|n| n.saturated_fat),
            carbs: number(|n| n.carbs),
            sugars: number(|n| n.sugars),
            fiber: number(|n| n.fiber),
            protein: number(|n| n.protein),
            salt: number(|n| n.salt),
        },
        image: first(|p| p.image.as_ref()),
    };
    let sources = parts.into_iter().map(|(s, _)| s).collect();
    Some(Merged { product, sources })
}
