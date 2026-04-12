mod norgesgruppen;
mod product;

fn main() {
    let path = std::env::args().nth(1).expect("usage: hylla <file>");
    let raw = std::fs::read_to_string(path).unwrap();
    let product = norgesgruppen::parse(&raw).unwrap();
    println!("{}", serde_json::to_string_pretty(&product).unwrap());
}
