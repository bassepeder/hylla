use std::collections::BTreeMap;
use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use tracing::error;

use crate::crawl::{Activities, Activity};
use crate::db::{self, Db, Stats};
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
        .route("/status", get(status))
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

async fn stats(State(state): State<AppState>) -> Response {
    match state.db.stats() {
        Ok(s) => Json(s).into_response(),
        Err(e) => failed("stats", e.into()),
    }
}

async fn status(State(state): State<AppState>) -> Response {
    match state.db.stats() {
        Ok(s) => {
            let activities = state.activities.lock().unwrap().clone();
            Html(status_page(&s, &activities, db::now())).into_response()
        }
        Err(e) => failed("status", e.into()),
    }
}

fn status_page(stats: &Stats, activities: &BTreeMap<&str, Activity>, now: i64) -> String {
    let mut rows = String::new();
    for (name, s) in &stats.sources {
        let last = s
            .last_pass_finished_at
            .map_or("never".to_string(), |t| format!("{} ago", span(now - t)));
        let state = match activities.get(name.as_str()) {
            Some(Activity::Running { since }) => format!("running for {}", span(now - since)),
            Some(Activity::Done) => "waiting for the next pass".to_string(),
            Some(Activity::Failed { at }) => format!("failed {} ago", span(now - at)),
            None => "not running".to_string(),
        };
        rows.push_str(&format!(
            "<tr><td>{name}</td><td>{}</td><td>{}</td><td>{last}</td><td>{state}</td></tr>\n",
            thousands(s.products),
            thousands(s.fetched),
        ));
    }
    format!(
        r#"<!doctype html>
<html lang="en">
<meta charset="utf-8">
<meta http-equiv="refresh" content="60">
<title>Hylla</title>
<style>
body {{ font-family: system-ui, sans-serif; margin: 2em; }}
td, th {{ padding: 0.2em 2em 0.2em 0; text-align: left; white-space: nowrap; }}
td:nth-child(2), td:nth-child(3), th:nth-child(2), th:nth-child(3) {{ text-align: right; }}
</style>
<h1>Hylla</h1>
<p>{} products, {} discontinued</p>
<table>
<tr><th>Source</th><th>Products</th><th>Fetched</th><th>Last full pass</th><th>Now</th></tr>
{rows}</table>
"#,
        thousands(stats.products),
        thousands(stats.discontinued),
    )
}

fn span(secs: i64) -> String {
    let (n, unit) = if secs < 60 {
        return "less than a minute".to_string();
    } else if secs < 3600 {
        (secs / 60, "minute")
    } else if secs < 2 * 86_400 {
        (secs / 3600, "hour")
    } else {
        (secs / 86_400, "day")
    };
    if n == 1 {
        format!("1 {unit}")
    } else {
        format!("{n} {unit}s")
    }
}

fn thousands(n: i64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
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
    fn spans_read_like_a_person_wrote_them() {
        assert_eq!(span(30), "less than a minute");
        assert_eq!(span(60), "1 minute");
        assert_eq!(span(3 * 3600 + 100), "3 hours");
        assert_eq!(span(30 * 3600), "30 hours");
        assert_eq!(span(5 * 86_400), "5 days");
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

    #[test]
    fn groups_thousands() {
        assert_eq!(thousands(7), "7");
        assert_eq!(thousands(12_259), "12,259");
        assert_eq!(thousands(1_234_567), "1,234,567");
    }
}
