use crate::product::{Merged, Product};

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
        category: first(|p| p.category.as_ref()),
        origin: first(|p| p.origin.as_ref()),
        size: parts.iter().find_map(|(_, p)| p.size.clone()),
        ingredients: first(|p| p.ingredients.as_ref()),
        // Mixing values from two labels can give kcal that don't match the macros.
        nutrition: parts
            .iter()
            .map(|(_, p)| &p.nutrition)
            .find(|n| n.has_energy())
            .cloned()
            .unwrap_or_default(),
        allergens: parts
            .iter()
            .map(|(_, p)| &p.allergens)
            .find(|a| !a.is_empty())
            .cloned()
            .unwrap_or_default(),
        image: first(|p| p.image.as_ref()),
    };
    let sources = parts.into_iter().map(|(s, _)| s).collect();
    Some(Merged { product, sources })
}
