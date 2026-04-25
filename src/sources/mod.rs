pub mod norgesgruppen;
pub mod vetduat;

use crate::product::Product;

#[derive(Debug, Default)]
pub struct Page {
    pub ids: Vec<String>,
    // None when the pass is done
    pub next: Option<String>,
}

pub trait Source: Send + Sync {
    fn name(&self) -> &'static str;
    fn list(&self, cursor: Option<&str>) -> impl Future<Output = anyhow::Result<Page>> + Send;
    fn fetch(&self, id: &str) -> impl Future<Output = anyhow::Result<Option<String>>> + Send;
    fn parse(&self, raw: &str) -> anyhow::Result<Vec<Product>>;
}
