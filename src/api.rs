use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde::Deserialize;
use tracing::error;

use crate::db::Db;
use crate::product::{Merged, normalize_ean};
use crate::search::Search;
use crate::sources::vetduat;

#[derive(Clone)]
struct AppState {
    db: Arc<Db>,
    search: Arc<Search>,
    client: reqwest::Client,
}

pub fn router(db: Arc<Db>, search: Arc<Search>, client: reqwest::Client) -> Router {
    Router::new()
        .route("/products/{ean}", get(product))
        .route("/search", get(search_products))
        .route("/stats", get(stats))
        .route("/images/vetduat/{gtin}/{gln}", get(vetduat_image))
        .with_state(AppState { db, search, client })
}

fn failed(what: &str, e: anyhow::Error) -> Response {
    error!("{what}: {e:#}");
    StatusCode::INTERNAL_SERVER_ERROR.into_response()
}

// VetDuAt's pictures are paths on Hylla.
fn full_links(headers: &HeaderMap, products: &mut [Merged]) {
    let header = |name: &str| headers.get(name).and_then(|v| v.to_str().ok());
    let Some(host) = header("host") else {
        return;
    };
    let scheme = header("x-forwarded-proto").unwrap_or("http");
    for p in products {
        if let Some(image) = p.product.image.as_mut().filter(|i| i.starts_with('/')) {
            *image = format!("{scheme}://{host}{image}");
        }
    }
}

async fn product(
    State(state): State<AppState>,
    Path(ean): Path<String>,
    headers: HeaderMap,
) -> Response {
    let ean = normalize_ean(&ean);
    match state.db.product(&ean) {
        Ok(Some(mut p)) => {
            full_links(&headers, std::slice::from_mut(&mut p));
            Json(p).into_response()
        }
        Ok(None) => StatusCode::NOT_FOUND.into_response(),
        Err(e) => failed(&format!("product {ean}"), e),
    }
}

#[derive(Deserialize)]
struct SearchParams {
    q: String,
    limit: Option<usize>,
    #[serde(default)]
    nutrition: bool,
}

async fn search_products(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(params): Query<SearchParams>,
) -> Response {
    let limit = params.limit.unwrap_or(20).min(100);
    match state
        .search
        .search(&params.q, limit, params.nutrition)
        .await
    {
        Ok(mut hits) => {
            full_links(&headers, &mut hits);
            Json(hits).into_response()
        }
        Err(e) => failed(&format!("search {:?}", params.q), e),
    }
}

async fn stats(State(state): State<AppState>) -> Response {
    match state.db.stats() {
        Ok(s) => Json(s).into_response(),
        Err(e) => failed("stats", e.into()),
    }
}

async fn vetduat_image(
    State(state): State<AppState>,
    Path((gtin, gln)): Path<(String, String)>,
) -> Response {
    let numeric = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if !numeric(&gtin) || !numeric(&gln) {
        return StatusCode::NOT_FOUND.into_response();
    }
    // Pictures need no key.
    let path = format!("/images/vetduat/{gtin}/{gln}");
    match state.db.has_vetduat_image(&normalize_ean(&gtin), &path) {
        Ok(true) => {}
        Ok(false) => return StatusCode::NOT_FOUND.into_response(),
        Err(e) => return failed("vetduat image", e.into()),
    }
    let url = format!("{}/images/medium/{gtin}/{gln}", vetduat::API);
    let res = match state
        .client
        .get(url)
        .header("Origin", vetduat::ORIGIN)
        .send()
        .await
    {
        Ok(res) if res.status().is_success() => res,
        Ok(res) => return res.status().into_response(),
        Err(e) => return failed("vetduat image", e.into()),
    };
    let content_type = res
        .headers()
        .get(header::CONTENT_TYPE)
        .cloned()
        .unwrap_or(header::HeaderValue::from_static("image/jpeg"));
    match res.bytes().await {
        Ok(bytes) => (
            [
                (header::CONTENT_TYPE, content_type),
                (
                    header::CACHE_CONTROL,
                    header::HeaderValue::from_static("public, max-age=604800"),
                ),
            ],
            bytes,
        )
            .into_response(),
        Err(e) => failed("vetduat image", e.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_pictures_back_to_hylla() {
        let mut headers = HeaderMap::new();
        headers.insert("host", "hylla.example.com".parse().unwrap());
        headers.insert("x-forwarded-proto", "https".parse().unwrap());
        let product = |image: &str| Merged {
            product: crate::product::Product {
                image: Some(image.into()),
                ..Default::default()
            },
            sources: Vec::new(),
            discontinued: false,
        };
        let mut products = [
            product("/images/vetduat/1/2"),
            product("https://bilder.ngdata.no/1/meny/medium.jpg"),
        ];
        full_links(&headers, &mut products);
        assert_eq!(
            products[0].product.image.as_deref(),
            Some("https://hylla.example.com/images/vetduat/1/2")
        );
        assert_eq!(
            products[1].product.image.as_deref(),
            Some("https://bilder.ngdata.no/1/meny/medium.jpg")
        );
    }
}
