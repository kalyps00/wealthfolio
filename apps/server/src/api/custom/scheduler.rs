//! Background auto-sync scheduler for self-hosted Polish fork deployments (RPi 5).
//!
//! Runs inside the existing `AppState.workers` lifecycle (aborted cleanly on
//! shutdown or profile close) and performs three isolated steps on each tick:
//! 1. Refresh latest NBP Table A D-1 rates (`EUR`, `USD`, `GBP`, `CHF`) into
//!    `custom_nbp_rates`.
//! 2. Sync Polish Treasury bonds valuation to Net Worth (ONLY if bond Net Worth
//!    sync is enabled in `custom_bond_sync_config`).
//! 3. Refresh Stooq `.WA` quotes (ONLY if Stooq fallback is explicitly enabled
//!    in `custom_stooq_config` — zero network requests when disabled).

use std::sync::{Arc, OnceLock, RwLock};
use std::time::Duration;

use axum::{
    routing::{get, post},
    Json, Router,
};
use chrono::Utc;
use serde::Serialize;
use tracing::{debug, info, warn};
use wealthfolio_custom::{
    nbp::{fetch_nbp_d1_rate_http, record_d1_lookup, upsert_nbp_rate},
    stooq::{fetch_stooq_quote_if_enabled, get_stooq_config, list_stooq_cache, upsert_stooq_quote},
};

use super::bonds::sync_bonds_to_net_worth;
use crate::{error::ApiResult, main_lib::AppState};

const ENABLED_ENV: &str = "WF_CUSTOM_AUTO_SYNC_ENABLED";
const INTERVAL_HOURS_ENV: &str = "WF_CUSTOM_AUTO_SYNC_INTERVAL_HOURS";
const DEFAULT_INTERVAL_HOURS: u64 = 6;
const INITIAL_DELAY_SECS: u64 = 90;
const MAJOR_NBP_CURRENCIES: [&str; 4] = ["EUR", "USD", "GBP", "CHF"];

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomSchedulerStatus {
    pub enabled: bool,
    pub interval_hours: u64,
    pub last_run_at: Option<String>,
    pub last_nbp_refreshed: usize,
    pub last_bonds_synced: bool,
    pub last_stooq_refreshed: usize,
    pub last_errors: Vec<String>,
}

fn status_store() -> &'static RwLock<CustomSchedulerStatus> {
    static STATUS: OnceLock<RwLock<CustomSchedulerStatus>> = OnceLock::new();
    STATUS.get_or_init(|| {
        RwLock::new(CustomSchedulerStatus {
            enabled: is_scheduler_enabled(),
            interval_hours: configured_interval_hours(),
            last_run_at: None,
            last_nbp_refreshed: 0,
            last_bonds_synced: false,
            last_stooq_refreshed: 0,
            last_errors: Vec::new(),
        })
    })
}

fn is_scheduler_enabled() -> bool {
    std::env::var(ENABLED_ENV)
        .map(|v| !matches!(v.trim().to_ascii_lowercase().as_str(), "false" | "0" | "no"))
        .unwrap_or(true)
}

fn configured_interval_hours() -> u64 {
    std::env::var(INTERVAL_HOURS_ENV)
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .map(|h| h.clamp(1, 168))
        .unwrap_or(DEFAULT_INTERVAL_HOURS)
}

/// Executes one full Polish fork auto-sync cycle with per-step fault isolation.
pub async fn run_custom_sync_cycle(state: &Arc<AppState>) -> CustomSchedulerStatus {
    let today = Utc::now().date_naive();
    let mut nbp_refreshed = 0usize;
    let mut bonds_synced = false;
    let mut stooq_refreshed = 0usize;
    let mut errors: Vec<String> = Vec::new();

    let http_client = match reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
    {
        Ok(client) => Some(client),
        Err(e) => {
            errors.push(format!("HTTP client build failed: {e}"));
            None
        }
    };

    // 1. Refresh latest NBP Table A rates for major currencies into SQLite cache.
    if let Some(ref client) = http_client {
        for currency in MAJOR_NBP_CURRENCIES {
            match fetch_nbp_d1_rate_http(client, currency, today).await {
                Ok(rate) => {
                    let db_access = state.db_access.clone();
                    let currency_owned = currency.to_string();
                    let persist = tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
                        let conn = db_access.connect_rusqlite()?;
                        upsert_nbp_rate(&conn, &rate)?;
                        record_d1_lookup(&conn, &currency_owned, today, rate.effective_date)?;
                        Ok(())
                    })
                    .await;
                    match persist {
                        Ok(Ok(())) => nbp_refreshed += 1,
                        Ok(Err(e)) => errors.push(format!("NBP cache write {currency}: {e}")),
                        Err(e) => errors.push(format!("NBP task join {currency}: {e}")),
                    }
                }
                Err(e) => {
                    debug!("Custom auto-sync NBP {currency} skipped/failed: {e}");
                    errors.push(format!("NBP {currency}: {e}"));
                }
            }
        }
    }

    // 2. Sync Polish Treasury bonds valuation to Net Worth (no-op if disabled).
    match sync_bonds_to_net_worth(state, false).await {
        Ok(cfg) => {
            bonds_synced = cfg.enabled;
        }
        Err(e) => {
            warn!("Custom auto-sync bonds Net Worth failed: {e:?}");
            errors.push(format!("Bonds sync: {e:?}"));
        }
    }

    // 3. Refresh Stooq `.WA` cache ONLY when Stooq fallback is explicitly enabled.
    let db_access = state.db_access.clone();
    let stooq_symbols =
        tokio::task::spawn_blocking(move || -> anyhow::Result<Option<Vec<String>>> {
            let conn = db_access.connect_rusqlite()?;
            let cfg = get_stooq_config(&conn)?;
            if !cfg.enabled {
                return Ok(None);
            }
            let cached = list_stooq_cache(&conn)?
                .into_iter()
                .map(|q| q.symbol)
                .collect::<Vec<_>>();
            Ok(Some(cached))
        })
        .await;

    if let (Some(ref client), Ok(Ok(Some(symbols)))) = (&http_client, stooq_symbols) {
        for symbol in symbols {
            match fetch_stooq_quote_if_enabled(client, true, &symbol).await {
                Ok(Some(quote)) => {
                    let db_access = state.db_access.clone();
                    let persist = tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
                        let conn = db_access.connect_rusqlite()?;
                        upsert_stooq_quote(&conn, &quote)?;
                        Ok(())
                    })
                    .await;
                    if matches!(persist, Ok(Ok(()))) {
                        stooq_refreshed += 1;
                    }
                }
                Ok(None) => {}
                Err(e) => {
                    errors.push(format!("Stooq {symbol}: {e}"));
                }
            }
        }
    }

    let snapshot = CustomSchedulerStatus {
        enabled: is_scheduler_enabled(),
        interval_hours: configured_interval_hours(),
        last_run_at: Some(Utc::now().to_rfc3339()),
        last_nbp_refreshed: nbp_refreshed,
        last_bonds_synced: bonds_synced,
        last_stooq_refreshed: stooq_refreshed,
        last_errors: errors,
    };

    if let Ok(mut guard) = status_store().write() {
        *guard = snapshot.clone();
    }

    info!(
        "Custom auto-sync finished: nbp={}, bonds_synced={}, stooq={}, errors={}",
        snapshot.last_nbp_refreshed,
        snapshot.last_bonds_synced,
        snapshot.last_stooq_refreshed,
        snapshot.last_errors.len()
    );

    snapshot
}

/// Starts the periodic Polish fork auto-sync worker and registers its handle in `state.workers`.
pub fn start_custom_scheduler(state: Arc<AppState>) {
    if !is_scheduler_enabled() {
        info!("Custom Polish auto-sync scheduler disabled via {ENABLED_ENV}");
        return;
    }

    let hours = configured_interval_hours();
    let runtime = state.clone();
    let worker = tokio::spawn(async move {
        info!("Custom Polish auto-sync scheduler started ({hours}h interval)");
        tokio::time::sleep(Duration::from_secs(INITIAL_DELAY_SECS)).await;

        let mut ticker = tokio::time::interval(Duration::from_secs(hours.saturating_mul(3600)));
        loop {
            ticker.tick().await;
            let _ = run_custom_sync_cycle(&runtime).await;
        }
    });

    state
        .workers
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .push(worker);
}

async fn get_scheduler_status() -> ApiResult<Json<CustomSchedulerStatus>> {
    let status = status_store()
        .read()
        .map(|g| g.clone())
        .unwrap_or_else(|poisoned| poisoned.into_inner().clone());
    Ok(Json(status))
}

async fn trigger_scheduler_run(
    axum::Extension(state): axum::Extension<Arc<AppState>>,
) -> ApiResult<Json<CustomSchedulerStatus>> {
    let status = run_custom_sync_cycle(&state).await;
    Ok(Json(status))
}

pub fn router() -> Router {
    Router::new()
        .route("/scheduler/status", get(get_scheduler_status))
        .route("/scheduler/run", post(trigger_scheduler_run))
}
