use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde::Deserialize;
use tracing::error;

use crate::db::Db;
use crate::product::normalize_ean;
use crate::search::Search;

#[derive(Clone)]
struct AppState {
    db: Arc<Db>,
    search: Arc<Search>,
}

pub fn router(db: Arc<Db>, search: Arc<Search>) -> Router {
    Router::new()
        .route("/products/{ean}", get(product))
        .route("/search", get(search_products))
        .route("/stats", get(stats))
        .with_state(AppState { db, search })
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
}

async fn search_products(
    State(state): State<AppState>,
    Query(params): Query<SearchParams>,
) -> Response {
    let limit = params.limit.unwrap_or(20).min(100);
    match state.search.search(&params.q, limit).await {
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
