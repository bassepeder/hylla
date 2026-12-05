use reqwest::{Method, RequestBuilder};
use serde::Deserialize;
use serde_json::json;

use crate::product::Merged;

const INDEX: &str = "products";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct IndexStats {
    number_of_documents: u64,
}

#[derive(Deserialize)]
struct SearchResponse {
    hits: Vec<Merged>,
}

pub struct Search {
    client: reqwest::Client,
    url: String,
    key: Option<String>,
}

impl Search {
    pub fn new(client: reqwest::Client, url: &str, key: Option<String>) -> Self {
        Self {
            client,
            url: url.trim_end_matches('/').to_string(),
            key,
        }
    }

    fn request(&self, method: Method, path: &str) -> RequestBuilder {
        let req = self.client.request(method, format!("{}{path}", self.url));
        match &self.key {
            Some(key) => req.bearer_auth(key),
            None => req,
        }
    }

    pub async fn setup(&self) -> anyhow::Result<()> {
        // An existing index fails the queued task, not this request.
        self.request(Method::POST, "/indexes")
            .json(&json!({ "uid": INDEX, "primaryKey": "ean" }))
            .send()
            .await?
            .error_for_status()?;
        self.request(Method::PATCH, &format!("/indexes/{INDEX}/settings"))
            .json(&json!({
                "searchableAttributes": ["name", "brand", "ean"],
                "filterableAttributes": ["nutrition.kcal"],
                // Meilisearch's defaults, with discontinued products after equal matches
                "rankingRules": [
                    "words",
                    "typo",
                    "discontinued:asc",
                    "proximity",
                    "attribute",
                    "sort",
                    "exactness"
                ]
            }))
            .send()
            .await?
            .error_for_status()?;
        Ok(())
    }

    pub async fn count(&self) -> anyhow::Result<u64> {
        let res = self
            .request(Method::GET, &format!("/indexes/{INDEX}/stats"))
            .send()
            .await?;
        if res.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(0);
        }
        let stats: IndexStats = res.error_for_status()?.json().await?;
        Ok(stats.number_of_documents)
    }

    pub async fn index(&self, products: &[Merged]) -> anyhow::Result<()> {
        if products.is_empty() {
            return Ok(());
        }
        self.request(Method::POST, &format!("/indexes/{INDEX}/documents"))
            .json(products)
            .send()
            .await?
            .error_for_status()?;
        Ok(())
    }

    pub async fn search(
        &self,
        query: &str,
        limit: usize,
        with_nutrition: bool,
    ) -> anyhow::Result<Vec<Merged>> {
        let mut body = json!({ "q": query, "limit": limit });
        if with_nutrition {
            body["filter"] = json!("nutrition.kcal IS NOT NULL");
        }
        let res: SearchResponse = self
            .request(Method::POST, &format!("/indexes/{INDEX}/search"))
            .json(&body)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        Ok(res.hits)
    }

    pub async fn remove(&self, eans: &[String]) -> anyhow::Result<()> {
        if eans.is_empty() {
            return Ok(());
        }
        self.request(
            Method::POST,
            &format!("/indexes/{INDEX}/documents/delete-batch"),
        )
        .json(eans)
        .send()
        .await?
        .error_for_status()?;
        Ok(())
    }
}
