//! Read-only portfolio summary widget endpoint designed for `gethomepage/homepage`
//! (`customapi` widget) on Raspberry Pi 5.
//!
//! Security boundary:
//! - Inside authenticated sessions: `GET /api/v1/custom/widget-summary`
//! - For Homepage container over Docker network: `GET /api/v1/custom/widget`
//!   requires `WF_CUSTOM_WIDGET_TOKEN` (>= 16 chars) to be configured and matched
//!   in constant time via `X-Widget-Token` or `Authorization: Bearer <token>`.
//!   When `WF_CUSTOM_WIDGET_TOKEN` is unset or too short, `/widget` fails closed
//!   with `404 Not Found`.

use std::sync::Arc;

use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    routing::get,
    Json, Router,
};
use chrono::{Datelike, Utc};
use rust_decimal::Decimal;
use serde::Serialize;
use subtle::ConstantTimeEq;
use wealthfolio_core::utils::time_utils::{parse_user_timezone_or_default, user_today};
use wealthfolio_custom::{
    bonds::{build_portfolio_overview, get_bond_sync_config, list_bonds, list_cpi_rates},
    nbp::{get_latest_cached_rate, resolve_d1_rate_from_cache},
    pit38::{
        calculate_pit38_report, list_tax_accounts, list_tax_losses, list_wht_treaties,
        load_wealthfolio_tax_snapshot,
    },
};

use super::map_custom_error;
use crate::{
    error::{ApiError, ApiResult},
    main_lib::AppState,
    profiles::WebProfiles,
};

const WIDGET_TOKEN_ENV: &str = "WF_CUSTOM_WIDGET_TOKEN";
const MIN_WIDGET_TOKEN_LEN: usize = 16;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HomepageWidgetSummary {
    pub currency: String,
    #[serde(with = "rust_decimal::serde::float")]
    pub net_worth: Decimal,
    #[serde(with = "rust_decimal::serde::float")]
    pub assets_total: Decimal,
    #[serde(with = "rust_decimal::serde::float")]
    pub liabilities_total: Decimal,
    #[serde(with = "rust_decimal::serde::float")]
    pub bonds_gross_pln: Decimal,
    #[serde(with = "rust_decimal::serde::float")]
    pub bonds_net_early_pln: Decimal,
    pub bonds_count: i64,
    pub bonds_active_lots: usize,
    pub next_maturity_days: Option<i64>,
    #[serde(with = "rust_decimal::serde::float")]
    pub ike_used_pct: Decimal,
    #[serde(with = "rust_decimal::serde::float")]
    pub ikze_used_pct: Decimal,
    pub latest_cpi_period: Option<String>,
    pub latest_cpi_yoy_pct: Option<String>,
    pub missing_cpi: bool,
    pub updated_at: String,
}

fn pct_used(contributed: Decimal, limit: Decimal) -> Decimal {
    if limit <= Decimal::ZERO {
        return Decimal::ZERO;
    }
    ((contributed * Decimal::from(100)) / limit)
        .min(Decimal::from(100))
        .round_dp(1)
}

pub async fn build_widget_summary(state: &Arc<AppState>) -> ApiResult<HomepageWidgetSummary> {
    let today = user_today(parse_user_timezone_or_default(
        &state
            .timezone
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner()),
    ));
    let tax_year = today.year();

    let net_worth_res = state
        .net_worth_service
        .get_net_worth(today)
        .await
        .unwrap_or_else(|_| {
            let base_currency = state
                .base_currency
                .read()
                .map(|c| c.clone())
                .unwrap_or_else(|_| "PLN".to_string());
            wealthfolio_core::portfolio::net_worth::NetWorthResponse::empty(today, base_currency)
        });

    let db_access = state.db_access.clone();
    let custom_part = tokio::task::spawn_blocking(move || -> ApiResult<_> {
        let conn = db_access.connect_rusqlite()?;
        let lots = list_bonds(&conn).map_err(map_custom_error)?;
        let cpi_rates = list_cpi_rates(&conn).map_err(map_custom_error)?;
        let sync_config = get_bond_sync_config(&conn).map_err(map_custom_error)?;
        let bonds_overview = build_portfolio_overview(&lots, &cpi_rates, sync_config, today);

        let next_maturity_days = bonds_overview
            .valuations
            .iter()
            .filter(|v| !v.is_matured && v.maturity_date >= today)
            .map(|v| (v.maturity_date - today).num_days())
            .min();

        let latest_cpi = cpi_rates.first().cloned();

        let (ike_used_pct, ikze_used_pct) = match load_wealthfolio_tax_snapshot(&conn) {
            Ok(snapshot) => {
                let classifications = list_tax_accounts(&conn).unwrap_or_default();
                let losses = list_tax_losses(&conn).unwrap_or_default();
                let treaties = list_wht_treaties(&conn).unwrap_or_default();
                let report = calculate_pit38_report(
                    tax_year,
                    &snapshot,
                    &classifications,
                    &losses,
                    &treaties,
                    &[],
                    bonds_overview.summary.total_net_early_redemption_value,
                    bonds_overview.summary.total_gross_value,
                    |ccy, tx_date| {
                        resolve_d1_rate_from_cache(&conn, ccy, tx_date)
                            .ok()
                            .flatten()
                    },
                    |ccy| get_latest_cached_rate(&conn, ccy).ok().flatten(),
                );
                (
                    pct_used(
                        report.retirement_limits.ike_contributed_pln,
                        report.retirement_limits.ike_limit_pln,
                    ),
                    pct_used(
                        report.retirement_limits.ikze_contributed_pln,
                        report.retirement_limits.ikze_standard_limit_pln,
                    ),
                )
            }
            Err(_) => (Decimal::ZERO, Decimal::ZERO),
        };

        Ok((
            bonds_overview.summary.total_gross_value.round_dp(2),
            bonds_overview
                .summary
                .total_net_early_redemption_value
                .round_dp(2),
            bonds_overview.summary.total_bonds_count,
            bonds_overview.summary.active_lots_count,
            next_maturity_days,
            ike_used_pct,
            ikze_used_pct,
            latest_cpi
                .as_ref()
                .map(|r| format!("{:04}-{:02}", r.year, r.month)),
            latest_cpi.map(|r| r.cpi_yoy_pct.normalize().to_string()),
            bonds_overview.missing_latest_cpi.is_some(),
        ))
    })
    .await
    .map_err(|err| ApiError::Internal(err.to_string()))??;

    Ok(HomepageWidgetSummary {
        currency: net_worth_res.currency,
        net_worth: net_worth_res.net_worth.round_dp(2),
        assets_total: net_worth_res.assets.total.round_dp(2),
        liabilities_total: net_worth_res.liabilities.total.round_dp(2),
        bonds_gross_pln: custom_part.0,
        bonds_net_early_pln: custom_part.1,
        bonds_count: custom_part.2,
        bonds_active_lots: custom_part.3,
        next_maturity_days: custom_part.4,
        ike_used_pct: custom_part.5,
        ikze_used_pct: custom_part.6,
        latest_cpi_period: custom_part.7,
        latest_cpi_yoy_pct: custom_part.8,
        missing_cpi: custom_part.9,
        updated_at: Utc::now().to_rfc3339(),
    })
}

fn extract_presented_token(headers: &HeaderMap) -> Option<&str> {
    if let Some(token) = headers
        .get("x-widget-token")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Some(token);
    }
    headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|raw| {
            raw.strip_prefix("Bearer ")
                .or_else(|| raw.strip_prefix("bearer "))
        })
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn verify_widget_token(expected: &str, presented: Option<&str>) -> bool {
    let Some(presented) = presented else {
        return false;
    };
    let a = expected.as_bytes();
    let b = presented.as_bytes();
    if a.len() != b.len() {
        return false;
    }
    bool::from(a.ct_eq(b))
}

async fn authenticated_widget_handler(
    axum::Extension(state): axum::Extension<Arc<AppState>>,
) -> ApiResult<Json<HomepageWidgetSummary>> {
    let summary = build_widget_summary(&state).await?;
    Ok(Json(summary))
}

async fn token_widget_handler(
    State(profiles): State<Arc<WebProfiles>>,
    headers: HeaderMap,
) -> impl IntoResponse {
    let expected = std::env::var(WIDGET_TOKEN_ENV)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| v.len() >= MIN_WIDGET_TOKEN_LEN);

    let Some(expected) = expected else {
        return (
            StatusCode::NOT_FOUND,
            "Widget endpoint is disabled (WF_CUSTOM_WIDGET_TOKEN not configured)",
        )
            .into_response();
    };

    if !verify_widget_token(&expected, extract_presented_token(&headers)) {
        return (StatusCode::UNAUTHORIZED, "Invalid widget token").into_response();
    }

    let default_id = match profiles.registry.default_id() {
        Ok(id) => id,
        Err(err) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Failed to resolve default profile: {err}"),
            )
                .into_response();
        }
    };

    let state = match profiles.runtime(default_id).await {
        Ok(state) => state,
        Err(err) => return err.into_response(),
    };

    match build_widget_summary(&state).await {
        Ok(summary) => Json(summary).into_response(),
        Err(err) => err.into_response(),
    }
}

/// Authenticated route mounted under `/api/v1/custom/widget-summary`.
pub fn protected_router() -> Router {
    Router::new().route("/widget-summary", get(authenticated_widget_handler))
}

/// Token-guarded route mounted directly under `/api/v1/custom/widget` (outside JWT middleware).
pub fn public_token_router(profiles: Arc<WebProfiles>) -> Router {
    Router::new()
        .route("/custom/widget", get(token_widget_handler))
        .with_state(profiles)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constant_time_widget_token_verification_works() {
        let token = "0123456789abcdef0123456789abcdef";
        assert!(verify_widget_token(token, Some(token)));
        assert!(!verify_widget_token(token, Some("wrong-token")));
        assert!(!verify_widget_token(
            token,
            Some("0123456789abcdef0123456789abcde0")
        ));
        assert!(!verify_widget_token(token, None));
    }

    #[test]
    fn pct_used_clamps_and_handles_zero_limit() {
        assert_eq!(
            pct_used(Decimal::from(5000), Decimal::from(25000)),
            Decimal::from(20)
        );
        assert_eq!(
            pct_used(Decimal::from(30000), Decimal::from(25000)),
            Decimal::from(100)
        );
        assert_eq!(pct_used(Decimal::from(100), Decimal::ZERO), Decimal::ZERO);
    }
}
