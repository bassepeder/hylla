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

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Product {
    pub ean: String,
    pub name: String,
    pub brand: Option<String>,
    pub vendor: Option<String>,
    pub ingredients: Option<String>,
    pub nutrition: Nutrition,
    #[serde(default)]
    pub allergens: Allergens,
    pub image: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Merged {
    #[serde(flatten)]
    pub product: Product,
    pub sources: Vec<String>,
}
