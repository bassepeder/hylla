use crate::product::{Merged, Product};

// NorgesGruppen's names are shorter, without the size and brand. Open Food Facts is
// typed in by volunteers.
const PRIORITY: [&str; 3] = ["norgesgruppen", "vetduat", "openfoodfacts"];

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::product::Nutrition;

    fn product(name: &str, kcal: Option<f64>, protein: Option<f64>) -> Product {
        Product {
            ean: "7048840000548".into(),
            name: name.into(),
            nutrition: Nutrition {
                kcal,
                protein,
                ..Default::default()
            },
            ..Default::default()
        }
    }

    #[test]
    fn norgesgruppen_wins_whatever_the_order() {
        let merged = merge(vec![
            (
                "vetduat".into(),
                product("Q Lettmelk 1% 1,75l", Some(41.0), None),
            ),
            (
                "norgesgruppen".into(),
                product("Lettmelk 1%", Some(42.0), Some(3.7)),
            ),
        ])
        .unwrap();
        assert_eq!(merged.product.name, "Lettmelk 1%");
        assert_eq!(merged.product.nutrition.kcal, Some(42.0));
        assert_eq!(merged.sources, ["norgesgruppen", "vetduat"]);
    }

    #[test]
    fn nutrition_is_not_mixed() {
        let merged = merge(vec![
            (
                "norgesgruppen".into(),
                product("Lettmelk 1%", None, Some(3.7)),
            ),
            ("vetduat".into(), product("Q Lettmelk", Some(41.0), None)),
        ])
        .unwrap();
        assert_eq!(merged.product.name, "Lettmelk 1%");
        assert_eq!(merged.product.nutrition.kcal, Some(41.0));
        assert_eq!(merged.product.nutrition.protein, None);
    }

    #[test]
    fn empty_fields_fall_through() {
        let mut ng = product("Lettmelk 1%", None, None);
        ng.brand = Some(String::new());
        let mut vd = product("Q Lettmelk", None, None);
        vd.brand = Some("Q".into());
        let merged = merge(vec![("norgesgruppen".into(), ng), ("vetduat".into(), vd)]).unwrap();
        assert_eq!(merged.product.brand.as_deref(), Some("Q"));
    }

    #[test]
    fn nothing_to_merge() {
        assert_eq!(merge(vec![]), None);
    }
}
