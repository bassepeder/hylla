use std::collections::BTreeMap;
use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use tracing::error;

use crate::crawl::{Activities, Activity};
use crate::db::{Db, SourceStats, Stats};
use crate::product::{Merged, normalize_ean};
use crate::search::Search;
use crate::sources::vetduat;

#[derive(Clone)]
struct AppState {
    db: Arc<Db>,
    search: Arc<Search>,
    client: reqwest::Client,
    activities: Activities,
}

pub fn router(
    db: Arc<Db>,
    search: Arc<Search>,
    client: reqwest::Client,
    activities: Activities,
) -> Router {
    Router::new()
        .route("/products/{ean}", get(product))
        .route("/search", get(search_products))
        .route("/stats", get(stats))
        .route("/images/vetduat/{gtin}/{gln}", get(vetduat_image))
        .with_state(AppState {
            db,
            search,
            client,
            activities,
        })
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

#[derive(Serialize)]
struct SearchResponse {
    items: Vec<Merged>,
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
            Json(SearchResponse { items: hits }).into_response()
        }
        Err(e) => failed(&format!("search {:?}", params.q), e),
    }
}

#[derive(Serialize)]
struct StatsResponse {
    products: i64,
    discontinued: i64,
    sources: BTreeMap<String, SourceResponse>,
}

#[derive(Default, Serialize)]
struct SourceResponse {
    #[serde(flatten)]
    stats: SourceStats,
    #[serde(flatten)]
    activity: Activity,
}

async fn stats(State(state): State<AppState>) -> Response {
    match state.db.stats() {
        Ok(s) => {
            let activities = state.activities.lock().unwrap().clone();
            Json(stats_response(s, activities)).into_response()
        }
        Err(e) => failed("stats", e.into()),
    }
}

fn stats_response(stats: Stats, activities: BTreeMap<&str, Activity>) -> StatsResponse {
    let mut sources: BTreeMap<String, SourceResponse> = BTreeMap::new();
    for (name, stats) in stats.sources {
        sources.entry(name).or_default().stats = stats;
    }
    // A source that has just started has nothing in the database yet.
    for (name, activity) in activities {
        sources.entry(name.to_string()).or_default().activity = activity;
    }
    StatsResponse {
        products: stats.products,
        discontinued: stats.discontinued,
        sources,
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
    use crate::crawl;

    #[test]
    fn stats_show_what_each_source_is_doing() {
        let stats = Stats {
            products: 10,
            discontinued: 1,
            sources: BTreeMap::from([
                ("kassalapp".to_string(), SourceStats::default()),
                (
                    "meny".to_string(),
                    SourceStats {
                        fetched: 12,
                        ..Default::default()
                    },
                ),
            ]),
        };
        let activity = |state, error: Option<&str>| Activity {
            state,
            state_since: Some(1_797_754_000),
            error: error.map(String::from),
        };
        let activities = BTreeMap::from([
            ("meny", activity(crawl::State::Failed, Some("timed out"))),
            ("vetduat", activity(crawl::State::Running, None)),
        ]);
        let json = serde_json::to_value(stats_response(stats, activities)).unwrap();

        let meny = &json["sources"]["meny"];
        assert_eq!(meny["fetched"], 12);
        assert_eq!(meny["state"], "failed");
        assert_eq!(meny["state_since"], "2026-12-20T08:06:40Z");
        assert_eq!(meny["error"], "timed out");

        assert_eq!(json["sources"]["vetduat"]["state"], "running");
        assert_eq!(json["sources"]["vetduat"]["fetched"], 0);

        let kassalapp = &json["sources"]["kassalapp"];
        assert_eq!(kassalapp["state"], "not_running");
        assert!(kassalapp["state_since"].is_null());
    }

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
