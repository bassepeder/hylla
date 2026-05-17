use reqwest::{Method, RequestBuilder};
use serde::Deserialize;
use serde_json::json;

use crate::product::Merged;

const INDEX: &str = "products";

#[derive(Deserialize)]
struct SearchResponse {
    hits: Vec<Merged>,
}

pub struct Search {
    client: reqwest::Client,
    url: String,
}

impl Search {
    pub fn new(client: reqwest::Client, url: &str) -> Self {
        Self {
            client,
            url: url.trim_end_matches('/').to_string(),
        }
    }

    fn request(&self, method: Method, path: &str) -> RequestBuilder {
        self.client.request(method, format!("{}{path}", self.url))
    }

    pub async fn setup(&self) -> anyhow::Result<()> {
        // An existing index fails the queued task, not this request.
        self.request(Method::POST, "/indexes")
            .json(&json!({ "uid": INDEX, "primaryKey": "ean" }))
            .send()
            .await?
            .error_for_status()?;
        Ok(())
    }

    pub async fn index(&self, product: &Merged) -> anyhow::Result<()> {
        self.request(Method::POST, &format!("/indexes/{INDEX}/documents"))
            .json(&[product])
            .send()
            .await?
            .error_for_status()?;
        Ok(())
    }

    pub async fn search(&self, query: &str, limit: usize) -> anyhow::Result<Vec<Merged>> {
        let res: SearchResponse = self
            .request(Method::POST, &format!("/indexes/{INDEX}/search"))
            .json(&json!({ "q": query, "limit": limit }))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        Ok(res.hits)
    }

    pub async fn remove(&self, ean: &str) -> anyhow::Result<()> {
        self.request(Method::DELETE, &format!("/indexes/{INDEX}/documents/{ean}"))
            .send()
            .await?
            .error_for_status()?;
        Ok(())
    }
}
