pub mod kassalapp;
pub mod norgesgruppen;
pub mod openfoodfacts;
pub mod vetduat;

use std::time::Duration;

use crate::config;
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
    // The wait before each fetch.
    fn delay(&self) -> Duration {
        config::delay(self.name())
    }
}
