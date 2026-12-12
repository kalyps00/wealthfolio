//! Thin Axum handlers for PIT-38 tax reporting, NBP D-1 rate caching/sync,
//! IKE/IKZE/PPK account classification, 5-year loss carryforward, UPO treaties,
//! and optional Stooq GPW quote fallback (`/api/v1/custom/pit38/*` & `/stooq/*`).

use std::sync::Arc;

use axum::{
    extract::{Path, Query},
    http::StatusCode,
    routing::{delete, get, post},
    Json, Router,
};
use chrono::{Datelike, Utc};
use serde::{Deserialize, Serialize};
use wealthfolio_custom::{
    bonds::{build_portfolio_overview, get_bond_sync_config, list_bonds, list_cpi_rates},
    nbp::{
        fetch_nbp_d1_rate_http, get_latest_cached_rate, list_cached_nbp_rates, record_d1_lookup,
        resolve_d1_rate_from_cache, upsert_nbp_rate, NbpRate,
    },
    pit38::{
        calculate_pit38_report, delete_tax_loss, list_tax_accounts, list_tax_losses,
        list_wht_treaties, load_wealthfolio_tax_snapshot, upsert_tax_account, upsert_tax_loss,
        upsert_wht_treaty, AccountTaxClassification, Pit38Report, TaxLossCarryforward,
        UpsertTaxAccountInput, UpsertTaxLossInput, UpsertWhtTreatyInput, WhtTreaty,
    },
    stooq::{
        fetch_stooq_quote_if_enabled, get_stooq_config, list_stooq_cache, set_stooq_enabled,
        upsert_stooq_quote, StooqConfig, StooqQuote,
    },
};

use super::map_custom_error;
use crate::{
    error::{ApiError, ApiResult},
    main_lib::AppState,
};

#[derive(Debug, Deserialize)]
struct YearQuery {
    year: Option<i32>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct NbpSyncResponse {
    fetched_count: usize,
    failed_count: usize,
    errors: Vec<String>,
    report: Pit38Report,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct UpdateStooqConfigRequest {
    enabled: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FetchStooqRequest {
    symbol: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct StooqOverviewResponse {
    config: StooqConfig,
    quotes: Vec<StooqQuote>,
}

fn default_tax_year() -> i32 {
    Utc::now().date_naive().year()
}

async fn compute_report(state: &Arc<AppState>, tax_year: i32) -> ApiResult<Pit38Report> {
    let db_access = state.db_access.clone();
    tokio::task::spawn_blocking(move || -> ApiResult<Pit38Report> {
        let conn = db_access.connect_rusqlite()?;
        let snapshot = load_wealthfolio_tax_snapshot(&conn).map_err(map_custom_error)?;
        let classifications = list_tax_accounts(&conn).map_err(map_custom_error)?;
        let prior_losses = list_tax_losses(&conn).map_err(map_custom_error)?;
        let treaties = list_wht_treaties(&conn).map_err(map_custom_error)?;
        let stooq_cfg = get_stooq_config(&conn).map_err(map_custom_error)?;
        let stooq_quotes = if stooq_cfg.enabled {
            list_stooq_cache(&conn).map_err(map_custom_error)?
        } else {
            Vec::new()
        };

        let bond_lots = list_bonds(&conn).map_err(map_custom_error)?;
        let cpi_rates = list_cpi_rates(&conn).map_err(map_custom_error)?;
        let sync_cfg = get_bond_sync_config(&conn).map_err(map_custom_error)?;
        let bond_overview =
            build_portfolio_overview(&bond_lots, &cpi_rates, sync_cfg, Utc::now().date_naive());

        let report = calculate_pit38_report(
            tax_year,
            &snapshot,
            &classifications,
            &prior_losses,
            &treaties,
            &stooq_quotes,
            bond_overview.summary.total_net_early_redemption_value,
            bond_overview.summary.total_gross_value,
            |ccy, tx_date| {
                resolve_d1_rate_from_cache(&conn, ccy, tx_date)
                    .ok()
                    .flatten()
            },
            |ccy| get_latest_cached_rate(&conn, ccy).ok().flatten(),
        );
        Ok(report)
    })
    .await
    .map_err(|err| ApiError::Internal(err.to_string()))?
}

async fn get_pit38_report_handler(
    axum::Extension(state): axum::Extension<Arc<AppState>>,
    Query(query): Query<YearQuery>,
) -> ApiResult<Json<Pit38Report>> {
    let year = query.year.unwrap_or_else(default_tax_year);
    let report = compute_report(&state, year).await?;
    Ok(Json(report))
}

async fn sync_nbp_rates_handler(
    axum::Extension(state): axum::Extension<Arc<AppState>>,
    Query(query): Query<YearQuery>,
) -> ApiResult<Json<NbpSyncResponse>> {
    let year = query.year.unwrap_or_else(default_tax_year);
    let initial_report = compute_report(&state, year).await?;

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .map_err(|e| ApiError::Internal(e.to_string()))?;

    let mut fetched_count = 0_usize;
    let mut failed_count = 0_usize;
    let mut errors = Vec::new();

    for key in initial_report.missing_nbp_rates {
        match fetch_nbp_d1_rate_http(&client, &key.currency, key.tx_date).await {
            Ok(rate) => {
                let db_access = state.db_access.clone();
                let ccy = key.currency.clone();
                let tx_date = key.tx_date;
                tokio::task::spawn_blocking(move || -> ApiResult<()> {
                    let conn = db_access.connect_rusqlite()?;
                    upsert_nbp_rate(&conn, &rate).map_err(map_custom_error)?;
                    record_d1_lookup(&conn, &ccy, tx_date, rate.effective_date)
                        .map_err(map_custom_error)?;
                    Ok(())
                })
                .await
                .map_err(|err| ApiError::Internal(err.to_string()))??;
                fetched_count += 1;
            }
            Err(err) => {
                failed_count += 1;
                errors.push(err.to_string());
            }
        }
    }

    // Also refresh latest major currency rates (USD, EUR, GBP, CHF) for mark-to-market TLH / Net Liquidation.
    let today = Utc::now().date_naive();
    for ccy in ["USD", "EUR", "GBP", "CHF"] {
        if let Ok(rate) = fetch_nbp_d1_rate_http(&client, ccy, today).await {
            let db_access = state.db_access.clone();
            let _ = tokio::task::spawn_blocking(move || {
                if let Ok(conn) = db_access.connect_rusqlite() {
                    let _ = upsert_nbp_rate(&conn, &rate);
                }
            })
            .await;
        }
    }

    let report = compute_report(&state, year).await?;
    Ok(Json(NbpSyncResponse {
        fetched_count,
        failed_count,
        errors,
        report,
    }))
}

async fn list_nbp_rates_handler(
    axum::Extension(state): axum::Extension<Arc<AppState>>,
) -> ApiResult<Json<Vec<NbpRate>>> {
    let db_access = state.db_access.clone();
    let rates = tokio::task::spawn_blocking(move || -> ApiResult<Vec<NbpRate>> {
        let conn = db_access.connect_rusqlite()?;
        list_cached_nbp_rates(&conn, 100).map_err(map_custom_error)
    })
    .await
    .map_err(|err| ApiError::Internal(err.to_string()))??;
    Ok(Json(rates))
}

async fn upsert_nbp_rate_handler(
    axum::Extension(state): axum::Extension<Arc<AppState>>,
    Json(rate): Json<NbpRate>,
) -> ApiResult<Json<NbpRate>> {
    let db_access = state.db_access.clone();
    let stored = rate.clone();
    tokio::task::spawn_blocking(move || -> ApiResult<()> {
        let conn = db_access.connect_rusqlite()?;
        upsert_nbp_rate(&conn, &stored).map_err(map_custom_error)
    })
    .await
    .map_err(|err| ApiError::Internal(err.to_string()))??;
    Ok(Json(rate))
}

async fn list_tax_accounts_handler(
    axum::Extension(state): axum::Extension<Arc<AppState>>,
) -> ApiResult<Json<Vec<AccountTaxClassification>>> {
    let db_access = state.db_access.clone();
    let list = tokio::task::spawn_blocking(move || -> ApiResult<Vec<AccountTaxClassification>> {
        let conn = db_access.connect_rusqlite()?;
        list_tax_accounts(&conn).map_err(map_custom_error)
    })
    .await
    .map_err(|err| ApiError::Internal(err.to_string()))??;
    Ok(Json(list))
}

async fn upsert_tax_account_handler(
    axum::Extension(state): axum::Extension<Arc<AppState>>,
    Json(input): Json<UpsertTaxAccountInput>,
) -> ApiResult<Json<Vec<AccountTaxClassification>>> {
    let db_access = state.db_access.clone();
    let list = tokio::task::spawn_blocking(move || -> ApiResult<Vec<AccountTaxClassification>> {
        let conn = db_access.connect_rusqlite()?;
        upsert_tax_account(&conn, input).map_err(map_custom_error)?;
        list_tax_accounts(&conn).map_err(map_custom_error)
    })
    .await
    .map_err(|err| ApiError::Internal(err.to_string()))??;
    Ok(Json(list))
}

async fn list_losses_handler(
    axum::Extension(state): axum::Extension<Arc<AppState>>,
) -> ApiResult<Json<Vec<TaxLossCarryforward>>> {
    let db_access = state.db_access.clone();
    let list = tokio::task::spawn_blocking(move || -> ApiResult<Vec<TaxLossCarryforward>> {
        let conn = db_access.connect_rusqlite()?;
        list_tax_losses(&conn).map_err(map_custom_error)
    })
    .await
    .map_err(|err| ApiError::Internal(err.to_string()))??;
    Ok(Json(list))
}

async fn upsert_loss_handler(
    axum::Extension(state): axum::Extension<Arc<AppState>>,
    Json(input): Json<UpsertTaxLossInput>,
) -> ApiResult<Json<TaxLossCarryforward>> {
    let db_access = state.db_access.clone();
    let row = tokio::task::spawn_blocking(move || -> ApiResult<TaxLossCarryforward> {
        let conn = db_access.connect_rusqlite()?;
        upsert_tax_loss(&conn, input).map_err(map_custom_error)
    })
    .await
    .map_err(|err| ApiError::Internal(err.to_string()))??;
    Ok(Json(row))
}

async fn delete_loss_handler(
    Path(year): Path<i32>,
    axum::Extension(state): axum::Extension<Arc<AppState>>,
) -> ApiResult<StatusCode> {
    let db_access = state.db_access.clone();
    let deleted = tokio::task::spawn_blocking(move || -> ApiResult<bool> {
        let conn = db_access.connect_rusqlite()?;
        delete_tax_loss(&conn, year).map_err(map_custom_error)
    })
    .await
    .map_err(|err| ApiError::Internal(err.to_string()))??;
    if !deleted {
        return Err(ApiError::NotFound);
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn list_treaties_handler(
    axum::Extension(state): axum::Extension<Arc<AppState>>,
) -> ApiResult<Json<Vec<WhtTreaty>>> {
    let db_access = state.db_access.clone();
    let list = tokio::task::spawn_blocking(move || -> ApiResult<Vec<WhtTreaty>> {
        let conn = db_access.connect_rusqlite()?;
        list_wht_treaties(&conn).map_err(map_custom_error)
    })
    .await
    .map_err(|err| ApiError::Internal(err.to_string()))??;
    Ok(Json(list))
}

async fn upsert_treaty_handler(
    axum::Extension(state): axum::Extension<Arc<AppState>>,
    Json(input): Json<UpsertWhtTreatyInput>,
) -> ApiResult<Json<WhtTreaty>> {
    let db_access = state.db_access.clone();
    let row = tokio::task::spawn_blocking(move || -> ApiResult<WhtTreaty> {
        let conn = db_access.connect_rusqlite()?;
        upsert_wht_treaty(&conn, input).map_err(map_custom_error)
    })
    .await
    .map_err(|err| ApiError::Internal(err.to_string()))??;
    Ok(Json(row))
}

async fn get_stooq_overview_handler(
    axum::Extension(state): axum::Extension<Arc<AppState>>,
) -> ApiResult<Json<StooqOverviewResponse>> {
    let db_access = state.db_access.clone();
    let res = tokio::task::spawn_blocking(move || -> ApiResult<StooqOverviewResponse> {
        let conn = db_access.connect_rusqlite()?;
        let config = get_stooq_config(&conn).map_err(map_custom_error)?;
        let quotes = list_stooq_cache(&conn).map_err(map_custom_error)?;
        Ok(StooqOverviewResponse { config, quotes })
    })
    .await
    .map_err(|err| ApiError::Internal(err.to_string()))??;
    Ok(Json(res))
}

async fn update_stooq_config_handler(
    axum::Extension(state): axum::Extension<Arc<AppState>>,
    Json(req): Json<UpdateStooqConfigRequest>,
) -> ApiResult<Json<StooqConfig>> {
    let db_access = state.db_access.clone();
    let cfg = tokio::task::spawn_blocking(move || -> ApiResult<StooqConfig> {
        let conn = db_access.connect_rusqlite()?;
        set_stooq_enabled(&conn, req.enabled).map_err(map_custom_error)
    })
    .await
    .map_err(|err| ApiError::Internal(err.to_string()))??;
    Ok(Json(cfg))
}

async fn fetch_stooq_quote_handler(
    axum::Extension(state): axum::Extension<Arc<AppState>>,
    Json(req): Json<FetchStooqRequest>,
) -> ApiResult<Json<StooqQuote>> {
    let db_access = state.db_access.clone();
    let cfg = tokio::task::spawn_blocking(move || -> ApiResult<StooqConfig> {
        let conn = db_access.connect_rusqlite()?;
        get_stooq_config(&conn).map_err(map_custom_error)
    })
    .await
    .map_err(|err| ApiError::Internal(err.to_string()))??;

    if !cfg.enabled {
        return Err(ApiError::BadRequest(
            "Stooq GPW fallback is disabled. Enable it before fetching quotes.".to_string(),
        ));
    }

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .map_err(|e| ApiError::Internal(e.to_string()))?;

    let quote = fetch_stooq_quote_if_enabled(&client, cfg.enabled, &req.symbol)
        .await
        .map_err(map_custom_error)?
        .ok_or_else(|| ApiError::BadRequest("Stooq fallback disabled".to_string()))?;

    let db_access = state.db_access.clone();
    let stored = quote.clone();
    tokio::task::spawn_blocking(move || -> ApiResult<()> {
        let conn = db_access.connect_rusqlite()?;
        upsert_stooq_quote(&conn, &stored).map_err(map_custom_error)
    })
    .await
    .map_err(|err| ApiError::Internal(err.to_string()))??;

    Ok(Json(quote))
}

pub fn router() -> Router {
    Router::new()
        .route("/pit38", get(get_pit38_report_handler))
        .route("/pit38/nbp/sync", post(sync_nbp_rates_handler))
        .route(
            "/pit38/nbp",
            get(list_nbp_rates_handler).post(upsert_nbp_rate_handler),
        )
        .route(
            "/pit38/accounts",
            get(list_tax_accounts_handler).put(upsert_tax_account_handler),
        )
        .route(
            "/pit38/losses",
            get(list_losses_handler).post(upsert_loss_handler),
        )
        .route("/pit38/losses/{year}", delete(delete_loss_handler))
        .route(
            "/pit38/treaties",
            get(list_treaties_handler).put(upsert_treaty_handler),
        )
        .route(
            "/stooq",
            get(get_stooq_overview_handler).put(update_stooq_config_handler),
        )
        .route("/stooq/fetch", post(fetch_stooq_quote_handler))
}
