mod product;

use product::{Nutrition, Product};

fn main() {
    let milk = Product {
        ean: "7048840000548".into(),
        name: "Lettmelk 1%".into(),
        brand: Some("Q".into()),
        nutrition: Nutrition {
            kcal: Some(42.0),
            protein: Some(3.7),
            ..Default::default()
        },
        ..Default::default()
    };
    println!("{}", serde_json::to_string_pretty(&milk).unwrap());
}
