use serde::{Deserialize, Serialize};

// Per 100 g or 100 ml
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Nutrition {
    pub kcal: Option<f64>,
    pub kj: Option<f64>,
    pub fat: Option<f64>,
    pub saturated_fat: Option<f64>,
    pub carbs: Option<f64>,
    pub sugars: Option<f64>,
    pub fiber: Option<f64>,
    pub protein: Option<f64>,
    pub salt: Option<f64>,
}

impl Nutrition {
    pub fn has_energy(&self) -> bool {
        self.kcal.is_some() || self.kj.is_some()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Allergens {
    pub contains: Vec<String>,
    pub may_contain: Vec<String>,
}

impl Allergens {
    pub fn is_empty(&self) -> bool {
        self.contains.is_empty() && self.may_contain.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Size {
    pub amount: f64,
    // g, ml or stk
    pub unit: String,
}

impl Size {
    pub fn new(amount: f64, unit: &str) -> Option<Self> {
        let (factor, unit) = match unit.to_lowercase().as_str() {
            "g" | "gram" => (1.0, "g"),
            "kg" | "kilogram" => (1000.0, "g"),
            "ml" | "milliliter" => (1.0, "ml"),
            "cl" | "centiliter" => (10.0, "ml"),
            "dl" | "desiliter" => (100.0, "ml"),
            "l" | "liter" => (1000.0, "ml"),
            "c" | "stk" | "stykk" => (1.0, "stk"),
            _ => return None,
        };
        (amount > 0.0).then(|| Self {
            amount: (amount * factor * 1000.0).round() / 1000.0,
            unit: unit.to_string(),
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Product {
    pub ean: String,
    pub name: String,
    pub brand: Option<String>,
    pub vendor: Option<String>,
    pub category: Option<String>,
    pub origin: Option<String>,
    pub size: Option<Size>,
    pub ingredients: Option<String>,
    pub nutrition: Nutrition,
    pub allergens: Allergens,
    pub image: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Merged {
    #[serde(flatten)]
    pub product: Product,
    pub sources: Vec<String>,
    pub discontinued: bool,
}

// GTINs come zero-padded to 14 digits, or as numbers without their leading zeros.
// Codes shorter than 8 digits are the stores' own.
pub fn normalize_ean(ean: &str) -> String {
    let ean = ean.trim();
    if !ean.bytes().all(|b| b.is_ascii_digit()) {
        return ean.to_string();
    }
    let digits = ean.trim_start_matches('0');
    match digits.len() {
        0..=7 => ean.to_string(),
        9..=12 => format!("{digits:0>13}"),
        _ => digits.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_barcodes() {
        assert_eq!(normalize_ean("07048840000548"), "7048840000548");
        assert_eq!(normalize_ean("7048840000548"), "7048840000548");
        assert_eq!(normalize_ean("12345678901"), "0012345678901");
        assert_eq!(normalize_ean("40084107"), "40084107");
        assert_eq!(normalize_ean("4198"), "4198");
    }

    #[test]
    fn converts_sizes() {
        assert_eq!(Size::new(3.0, "desiliter").unwrap().amount, 300.0);
        assert_eq!(Size::new(1.75, "kg").unwrap().unit, "g");
        assert_eq!(Size::new(50.0, "m"), None);
        assert_eq!(Size::new(0.0, "g"), None);
    }
}
