//! Thin Axum HTTP handlers for custom Polish fork endpoints (`/api/v1/custom/*`).

use std::sync::Arc;

use axum::{routing::get, Json, Router};
use wealthfolio_custom::{check_health, CustomError, CustomHealthStatus};

use crate::{
    error::{ApiError, ApiResult},
    main_lib::AppState,
};

mod bonds;
mod importers;
mod pit38;
pub(crate) mod scheduler;
pub(crate) mod widget;

pub(crate) fn map_custom_error(err: CustomError) -> ApiError {
    match err {
        CustomError::Validation(msg) => ApiError::BadRequest(msg),
        CustomError::External(msg) => ApiError::BadRequest(msg),
        CustomError::Database(err) => ApiError::Internal(err.to_string()),
    }
}

async fn custom_health(
    axum::Extension(state): axum::Extension<Arc<AppState>>,
) -> ApiResult<Json<CustomHealthStatus>> {
    let db_access = state.db_access.clone();
    let status = tokio::task::spawn_blocking(move || -> ApiResult<CustomHealthStatus> {
        let conn = db_access.connect_rusqlite()?;
        check_health(&conn).map_err(map_custom_error)
    })
    .await
    .map_err(|err| ApiError::Internal(err.to_string()))??;

    Ok(Json(status))
}

pub fn router() -> Router {
    Router::new()
        .route("/health", get(custom_health))
        .merge(bonds::router())
        .merge(importers::router())
        .merge(pit38::router())
        .merge(scheduler::router())
        .merge(widget::protected_router())
}
