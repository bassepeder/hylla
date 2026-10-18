use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde::Deserialize;
use tracing::error;

use crate::db::Db;
use crate::product::normalize_ean;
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

async fn product(State(state): State<AppState>, Path(ean): Path<String>) -> Response {
    let ean = normalize_ean(&ean);
    match state.db.product(&ean) {
        Ok(Some(p)) => Json(p).into_response(),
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
    Query(params): Query<SearchParams>,
) -> Response {
    let limit = params.limit.unwrap_or(20).min(100);
    match state
        .search
        .search(&params.q, limit, params.nutrition)
        .await
    {
        Ok(hits) => Json(hits).into_response(),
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
