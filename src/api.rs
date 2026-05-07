use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use tracing::error;

use crate::db::Db;

pub fn router(db: Arc<Db>) -> Router {
    Router::new()
        .route("/products/{ean}", get(product))
        .with_state(db)
}

async fn product(State(db): State<Arc<Db>>, Path(ean): Path<String>) -> Response {
    match db.product(&ean) {
        Ok(Some(p)) => Json(p).into_response(),
        Ok(None) => StatusCode::NOT_FOUND.into_response(),
        Err(e) => {
            error!("product {ean}: {e}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}
