//! Thin Axum handlers for Polish retail Treasury bonds (`/api/v1/custom/bonds/*`
//! and `/api/v1/custom/cpi/*`), including automatic Net Worth sync via
//! `AlternativeAssetService`.

use std::sync::Arc;

use axum::{
    extract::{Path, Query},
    http::StatusCode,
    routing::{delete, get, post, put},
    Json, Router,
};
use chrono::{NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use wealthfolio_core::assets::{
    AssetKind, CreateAlternativeAssetRequest as CoreCreateRequest,
    UpdateValuationRequest as CoreValuationRequest,
};
use wealthfolio_custom::bonds::{
    apply_gus_cpi_entries, build_portfolio_overview, create_bond, delete_bond, delete_cpi_rate,
    fetch_gus_cpi_entries, get_bond_sync_config, list_bonds, list_cpi_rates,
    record_bond_sync_result, simulate_portfolio, update_bond, update_bond_sync_config,
    upsert_cpi_rate, BondPortfolioOverview, BondPortfolioSummary, BondSyncConfig,
    BondSyncValuationMode, BondValuation, CpiRate, CreateBondInput, GusCpiSyncResult,
    UpdateBondInput, UpdateBondSyncConfigInput, UpsertCpiRateInput,
};

use super::map_custom_error;
use crate::{
    error::{ApiError, ApiResult},
    main_lib::AppState,
};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AsOfQuery {
    as_of: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct BondSimulationResponse {
    summary: BondPortfolioSummary,
    valuations: Vec<BondValuation>,
}

fn parse_as_of_or_today(raw: Option<&str>) -> ApiResult<NaiveDate> {
    match raw.map(str::trim).filter(|s| !s.is_empty()) {
        Some(value) => NaiveDate::parse_from_str(value, "%Y-%m-%d")
            .map_err(|_| ApiError::BadRequest(format!("Invalid asOf date (YYYY-MM-DD): {value}"))),
        None => Ok(Utc::now().date_naive()),
    }
}

async fn load_overview(
    state: &Arc<AppState>,
    as_of: NaiveDate,
) -> ApiResult<BondPortfolioOverview> {
    let db_access = state.db_access.clone();
    tokio::task::spawn_blocking(move || -> ApiResult<BondPortfolioOverview> {
        let conn = db_access.connect_rusqlite()?;
        let lots = list_bonds(&conn).map_err(map_custom_error)?;
        let cpi_rates = list_cpi_rates(&conn).map_err(map_custom_error)?;
        let sync_config = get_bond_sync_config(&conn).map_err(map_custom_error)?;
        Ok(build_portfolio_overview(
            &lots,
            &cpi_rates,
            sync_config,
            as_of,
        ))
    })
    .await
    .map_err(|err| ApiError::Internal(err.to_string()))?
}

/// Synchronizes the aggregated Polish Treasury bonds valuation into a managed
/// Wealthfolio Alternative Asset so main Net Worth stays current.
pub(crate) async fn sync_bonds_to_net_worth(
    state: &Arc<AppState>,
    force: bool,
) -> ApiResult<BondSyncConfig> {
    let today = Utc::now().date_naive();
    let overview = load_overview(state, today).await?;
    let config = overview.sync_config;

    if !force && !config.enabled {
        return Ok(config);
    }

    let target_value = match config.valuation_mode {
        BondSyncValuationMode::NetEarlyRedemption => {
            overview.summary.total_net_early_redemption_value
        }
        BondSyncValuationMode::Gross => overview.summary.total_gross_value,
    };
    let notes = Some(format!(
        "Auto-synced from Polish Treasury Bonds ({} bonds, {} active lots, mode: {})",
        overview.summary.total_bonds_count,
        overview.summary.active_lots_count,
        config.valuation_mode.as_str(),
    ));

    let asset_id = if let Some(existing_id) = config.asset_id.clone() {
        let update_res = state
            .alternative_asset_service
            .update_valuation(CoreValuationRequest {
                asset_id: existing_id.clone(),
                value: target_value,
                date: today,
                notes: notes.clone(),
            })
            .await;

        match update_res {
            Ok(_) => existing_id,
            Err(_) => {
                // Asset was removed manually by user: recreate cleanly.
                let earliest_date = overview
                    .valuations
                    .iter()
                    .map(|v| v.lot.purchase_date)
                    .min();
                let created = state
                    .alternative_asset_service
                    .create_alternative_asset(CoreCreateRequest {
                        kind: AssetKind::Other,
                        name: config.asset_name.clone(),
                        currency: "PLN".to_string(),
                        current_value: target_value,
                        value_date: today,
                        purchase_price: Some(overview.summary.total_cost_basis),
                        purchase_date: earliest_date,
                        metadata: Some(json!({
                            "source": "custom_bonds",
                            "valuationMode": config.valuation_mode.as_str(),
                        })),
                        linked_asset_id: None,
                        loan: None,
                    })
                    .await?;
                created.asset_id
            }
        }
    } else {
        let earliest_date = overview
            .valuations
            .iter()
            .map(|v| v.lot.purchase_date)
            .min();
        let created = state
            .alternative_asset_service
            .create_alternative_asset(CoreCreateRequest {
                kind: AssetKind::Other,
                name: config.asset_name.clone(),
                currency: "PLN".to_string(),
                current_value: target_value,
                value_date: today,
                purchase_price: Some(overview.summary.total_cost_basis),
                purchase_date: earliest_date,
                metadata: Some(json!({
                    "source": "custom_bonds",
                    "valuationMode": config.valuation_mode.as_str(),
                })),
                linked_asset_id: None,
                loan: None,
            })
            .await?;
        created.asset_id
    };

    state.health_service.clear_cache().await;

    let db_access = state.db_access.clone();
    tokio::task::spawn_blocking(move || -> ApiResult<BondSyncConfig> {
        let conn = db_access.connect_rusqlite()?;
        record_bond_sync_result(&conn, &asset_id, target_value).map_err(map_custom_error)
    })
    .await
    .map_err(|err| ApiError::Internal(err.to_string()))?
}

async fn get_bonds_overview(
    axum::Extension(state): axum::Extension<Arc<AppState>>,
    Query(query): Query<AsOfQuery>,
) -> ApiResult<Json<BondPortfolioOverview>> {
    let as_of = parse_as_of_or_today(query.as_of.as_deref())?;
    let overview = load_overview(&state, as_of).await?;
    Ok(Json(overview))
}

async fn create_bond_handler(
    axum::Extension(state): axum::Extension<Arc<AppState>>,
    Json(input): Json<CreateBondInput>,
) -> ApiResult<Json<BondPortfolioOverview>> {
    let db_access = state.db_access.clone();
    tokio::task::spawn_blocking(move || -> ApiResult<()> {
        let conn = db_access.connect_rusqlite()?;
        create_bond(&conn, input).map_err(map_custom_error)?;
        Ok(())
    })
    .await
    .map_err(|err| ApiError::Internal(err.to_string()))??;

    let _ = sync_bonds_to_net_worth(&state, false).await?;
    let overview = load_overview(&state, Utc::now().date_naive()).await?;
    Ok(Json(overview))
}

async fn update_bond_handler(
    Path(id): Path<String>,
    axum::Extension(state): axum::Extension<Arc<AppState>>,
    Json(input): Json<UpdateBondInput>,
) -> ApiResult<Json<BondPortfolioOverview>> {
    let db_access = state.db_access.clone();
    let updated = tokio::task::spawn_blocking(move || -> ApiResult<bool> {
        let conn = db_access.connect_rusqlite()?;
        let res = update_bond(&conn, &id, input).map_err(map_custom_error)?;
        Ok(res.is_some())
    })
    .await
    .map_err(|err| ApiError::Internal(err.to_string()))??;

    if !updated {
        return Err(ApiError::NotFound);
    }

    let _ = sync_bonds_to_net_worth(&state, false).await?;
    let overview = load_overview(&state, Utc::now().date_naive()).await?;
    Ok(Json(overview))
}

async fn delete_bond_handler(
    Path(id): Path<String>,
    axum::Extension(state): axum::Extension<Arc<AppState>>,
) -> ApiResult<Json<BondPortfolioOverview>> {
    let db_access = state.db_access.clone();
    let deleted = tokio::task::spawn_blocking(move || -> ApiResult<bool> {
        let conn = db_access.connect_rusqlite()?;
        delete_bond(&conn, &id).map_err(map_custom_error)
    })
    .await
    .map_err(|err| ApiError::Internal(err.to_string()))??;

    if !deleted {
        return Err(ApiError::NotFound);
    }

    let _ = sync_bonds_to_net_worth(&state, false).await?;
    let overview = load_overview(&state, Utc::now().date_naive()).await?;
    Ok(Json(overview))
}

async fn simulate_bonds_handler(
    axum::Extension(state): axum::Extension<Arc<AppState>>,
    Query(query): Query<AsOfQuery>,
) -> ApiResult<Json<BondSimulationResponse>> {
    let as_of = parse_as_of_or_today(query.as_of.as_deref())?;
    let db_access = state.db_access.clone();
    let (summary, valuations) = tokio::task::spawn_blocking(move || -> ApiResult<_> {
        let conn = db_access.connect_rusqlite()?;
        let lots = list_bonds(&conn).map_err(map_custom_error)?;
        let cpi_rates = list_cpi_rates(&conn).map_err(map_custom_error)?;
        Ok(simulate_portfolio(&lots, &cpi_rates, as_of))
    })
    .await
    .map_err(|err| ApiError::Internal(err.to_string()))??;

    Ok(Json(BondSimulationResponse {
        summary,
        valuations,
    }))
}

async fn list_cpi_handler(
    axum::Extension(state): axum::Extension<Arc<AppState>>,
) -> ApiResult<Json<Vec<CpiRate>>> {
    let db_access = state.db_access.clone();
    let rates = tokio::task::spawn_blocking(move || -> ApiResult<Vec<CpiRate>> {
        let conn = db_access.connect_rusqlite()?;
        list_cpi_rates(&conn).map_err(map_custom_error)
    })
    .await
    .map_err(|err| ApiError::Internal(err.to_string()))??;
    Ok(Json(rates))
}

async fn upsert_cpi_handler(
    axum::Extension(state): axum::Extension<Arc<AppState>>,
    Json(input): Json<UpsertCpiRateInput>,
) -> ApiResult<Json<CpiRate>> {
    let db_access = state.db_access.clone();
    let rate = tokio::task::spawn_blocking(move || -> ApiResult<CpiRate> {
        let conn = db_access.connect_rusqlite()?;
        upsert_cpi_rate(&conn, input).map_err(map_custom_error)
    })
    .await
    .map_err(|err| ApiError::Internal(err.to_string()))??;

    let _ = sync_bonds_to_net_worth(&state, false).await?;
    Ok(Json(rate))
}

async fn delete_cpi_handler(
    Path((year, month)): Path<(i32, u32)>,
    axum::Extension(state): axum::Extension<Arc<AppState>>,
) -> ApiResult<StatusCode> {
    let db_access = state.db_access.clone();
    let deleted = tokio::task::spawn_blocking(move || -> ApiResult<bool> {
        let conn = db_access.connect_rusqlite()?;
        delete_cpi_rate(&conn, year, month).map_err(map_custom_error)
    })
    .await
    .map_err(|err| ApiError::Internal(err.to_string()))??;

    if !deleted {
        return Err(ApiError::NotFound);
    }

    let _ = sync_bonds_to_net_worth(&state, false).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn get_sync_config_handler(
    axum::Extension(state): axum::Extension<Arc<AppState>>,
) -> ApiResult<Json<BondSyncConfig>> {
    let db_access = state.db_access.clone();
    let cfg = tokio::task::spawn_blocking(move || -> ApiResult<BondSyncConfig> {
        let conn = db_access.connect_rusqlite()?;
        get_bond_sync_config(&conn).map_err(map_custom_error)
    })
    .await
    .map_err(|err| ApiError::Internal(err.to_string()))??;
    Ok(Json(cfg))
}

async fn update_sync_config_handler(
    axum::Extension(state): axum::Extension<Arc<AppState>>,
    Json(input): Json<UpdateBondSyncConfigInput>,
) -> ApiResult<Json<BondSyncConfig>> {
    let db_access = state.db_access.clone();
    let cfg = tokio::task::spawn_blocking(move || -> ApiResult<BondSyncConfig> {
        let conn = db_access.connect_rusqlite()?;
        update_bond_sync_config(&conn, input).map_err(map_custom_error)
    })
    .await
    .map_err(|err| ApiError::Internal(err.to_string()))??;

    if cfg.enabled {
        let synced = sync_bonds_to_net_worth(&state, true).await?;
        return Ok(Json(synced));
    }

    Ok(Json(cfg))
}

async fn run_sync_handler(
    axum::Extension(state): axum::Extension<Arc<AppState>>,
) -> ApiResult<Json<BondSyncConfig>> {
    let synced = sync_bonds_to_net_worth(&state, true).await?;
    Ok(Json(synced))
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FetchGusCpiRequest {
    csv_url: Option<String>,
    #[serde(default)]
    overwrite: bool,
    min_year: Option<i32>,
}

async fn fetch_gus_cpi_handler(
    axum::Extension(state): axum::Extension<Arc<AppState>>,
    payload: Option<Json<FetchGusCpiRequest>>,
) -> ApiResult<Json<GusCpiSyncResult>> {
    let req = payload.map(|Json(v)| v).unwrap_or_default();
    let min_year = req.min_year.unwrap_or(2015).clamp(1982, 2100);

    let (source_url, entries) = fetch_gus_cpi_entries(req.csv_url.as_deref(), min_year)
        .await
        .map_err(map_custom_error)?;

    let db_access = state.db_access.clone();
    let result = tokio::task::spawn_blocking(move || -> ApiResult<GusCpiSyncResult> {
        let conn = db_access.connect_rusqlite()?;
        apply_gus_cpi_entries(&conn, source_url, &entries, req.overwrite).map_err(map_custom_error)
    })
    .await
    .map_err(|err| ApiError::Internal(err.to_string()))??;

    if result.inserted_count > 0 || result.updated_count > 0 {
        let _ = sync_bonds_to_net_worth(&state, false).await?;
    }

    Ok(Json(result))
}

pub fn router() -> Router {
    Router::new()
        .route("/bonds", get(get_bonds_overview).post(create_bond_handler))
        .route("/bonds/simulate", get(simulate_bonds_handler))
        .route(
            "/bonds/sync",
            get(get_sync_config_handler).put(update_sync_config_handler),
        )
        .route("/bonds/sync/run", post(run_sync_handler))
        .route(
            "/bonds/{id}",
            put(update_bond_handler).delete(delete_bond_handler),
        )
        .route("/cpi", get(list_cpi_handler).post(upsert_cpi_handler))
        .route("/cpi/fetch-gus", post(fetch_gus_cpi_handler))
        .route("/cpi/{year}/{month}", delete(delete_cpi_handler))
}
