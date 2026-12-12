//! Thin Axum handlers for custom transaction importers (`/api/v1/custom/importers/*`):
//! multipart preview for XTB (XLSX/CSV) and Bank Pekao (CSV/XLSX), idempotent
//! commit into Wealthfolio's `ActivityService`, and import batch history.

use std::str::FromStr;
use std::sync::Arc;

use axum::{
    extract::Multipart,
    routing::{get, post},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map};
use wealthfolio_core::activities::ActivityImport;
use wealthfolio_custom::importers::{
    filter_existing_fingerprints, list_import_batches, parse_statement, record_import_batch,
    ImportBatchRecord, ImportPreviewResponse, ImportSource, ParsedImportRow,
    RecordImportBatchInput,
};

use super::map_custom_error;
use crate::{
    error::{ApiError, ApiResult},
    main_lib::AppState,
};

const MAX_UPLOAD_BYTES: usize = 20 * 1024 * 1024;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CommitImportRequest {
    account_id: String,
    source: ImportSource,
    filename: String,
    currency: String,
    total_rows: usize,
    duplicate_count: usize,
    warning_count: usize,
    rows: Vec<ParsedImportRow>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct CommitImportResponse {
    batch: ImportBatchRecord,
    imported_activities_count: usize,
    skipped_duplicates_count: usize,
}

async fn preview_import_handler(
    axum::Extension(state): axum::Extension<Arc<AppState>>,
    mut multipart: Multipart,
) -> ApiResult<Json<ImportPreviewResponse>> {
    let mut file_bytes: Option<Vec<u8>> = None;
    let mut filename = String::from("statement");
    let mut account_id = String::new();
    let mut source_raw: Option<String> = None;
    let mut currency_raw: Option<String> = None;

    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| ApiError::BadRequest(format!("Invalid multipart payload: {e}")))?
    {
        let name = field.name().unwrap_or_default().to_string();
        match name.as_str() {
            "file" => {
                if let Some(f) = field.file_name() {
                    if !f.trim().is_empty() {
                        filename = f.trim().to_string();
                    }
                }
                let bytes = field
                    .bytes()
                    .await
                    .map_err(|e| ApiError::BadRequest(format!("Failed reading file: {e}")))?;
                if bytes.len() > MAX_UPLOAD_BYTES {
                    return Err(ApiError::BadRequest(
                        "Uploaded file exceeds 20 MB limit".to_string(),
                    ));
                }
                file_bytes = Some(bytes.to_vec());
            }
            "accountId" => {
                account_id = field
                    .text()
                    .await
                    .map_err(|e| ApiError::BadRequest(e.to_string()))?
                    .trim()
                    .to_string();
            }
            "source" => {
                let text = field
                    .text()
                    .await
                    .map_err(|e| ApiError::BadRequest(e.to_string()))?;
                let trimmed = text.trim();
                if !trimmed.is_empty() && !trimmed.eq_ignore_ascii_case("AUTO") {
                    source_raw = Some(trimmed.to_string());
                }
            }
            "currency" => {
                let text = field
                    .text()
                    .await
                    .map_err(|e| ApiError::BadRequest(e.to_string()))?;
                let trimmed = text.trim();
                if !trimmed.is_empty() {
                    currency_raw = Some(trimmed.to_uppercase());
                }
            }
            _ => {}
        }
    }

    let bytes = file_bytes
        .filter(|b| !b.is_empty())
        .ok_or_else(|| ApiError::BadRequest("Missing statement file".to_string()))?;
    if account_id.is_empty() {
        return Err(ApiError::BadRequest(
            "Target accountId is required".to_string(),
        ));
    }

    let requested_source = source_raw
        .as_deref()
        .map(ImportSource::from_str)
        .transpose()
        .map_err(map_custom_error)?;

    let db_access = state.db_access.clone();
    let preview = tokio::task::spawn_blocking(move || -> ApiResult<ImportPreviewResponse> {
        let conn = db_access.connect_rusqlite()?;
        let existing =
            filter_existing_fingerprints(&conn, &account_id).map_err(map_custom_error)?;
        parse_statement(
            &bytes,
            &filename,
            &account_id,
            requested_source,
            currency_raw.as_deref(),
            &existing,
        )
        .map_err(map_custom_error)
    })
    .await
    .map_err(|err| ApiError::Internal(err.to_string()))??;

    Ok(Json(preview))
}

fn to_activity_import(
    account_id: &str,
    source: ImportSource,
    row: &ParsedImportRow,
) -> ActivityImport {
    let mut meta = Map::new();
    meta.insert(
        "customTax".to_string(),
        json!({
            "source": source.as_str(),
            "taxClassification": row.tax_classification,
            "countryCode": row.country_code,
            "rawType": row.raw_type,
            "rawSymbol": row.raw_symbol,
            "fingerprint": row.fingerprint,
        }),
    );

    ActivityImport {
        id: None,
        date: row.date.clone(),
        symbol: row.symbol.clone(),
        activity_type: row.activity_type.clone(),
        quantity: row.quantity,
        unit_price: row.unit_price,
        currency: row.currency.clone(),
        fee: row.fee,
        tax: row.tax,
        amount: Some(row.amount),
        comment: row.comment.clone(),
        account_id: Some(account_id.to_string()),
        account_name: None,
        symbol_name: None,
        exchange_mic: None,
        quote_ccy: None,
        instrument_type: None,
        quote_mode: None,
        provider_id: None,
        provider_symbol: None,
        errors: None,
        warnings: None,
        duplicate_of_id: None,
        duplicate_of_line_number: None,
        is_draft: false,
        is_valid: true,
        line_number: Some(row.line_number as i32),
        fx_rate: None,
        subtype: None,
        asset_id: None,
        isin: None,
        force_import: false,
        is_external: Some(row.is_external),
        source_group_id: None,
        charges: None,
        source_record_id: Some(format!("custom:{}", row.fingerprint)),
        metadata: Some(meta),
    }
}

async fn commit_import_handler(
    axum::Extension(state): axum::Extension<Arc<AppState>>,
    Json(req): Json<CommitImportRequest>,
) -> ApiResult<Json<CommitImportResponse>> {
    if req.account_id.trim().is_empty() {
        return Err(ApiError::BadRequest(
            "Target accountId is required".to_string(),
        ));
    }

    let account_id = req.account_id.trim().to_string();
    let db_access = state.db_access.clone();
    let existing = {
        let acct = account_id.clone();
        tokio::task::spawn_blocking(move || -> ApiResult<_> {
            let conn = db_access.connect_rusqlite()?;
            filter_existing_fingerprints(&conn, &acct).map_err(map_custom_error)
        })
        .await
        .map_err(|err| ApiError::Internal(err.to_string()))??
    };

    let mut rows_to_import = Vec::new();
    let mut skipped_duplicates_count = 0_usize;

    for row in &req.rows {
        if !row.selected {
            continue;
        }
        if existing.contains(&row.fingerprint) {
            skipped_duplicates_count += 1;
            continue;
        }
        rows_to_import.push(row.clone());
    }

    let imported_fingerprints: Vec<String> = rows_to_import
        .iter()
        .map(|r| r.fingerprint.clone())
        .collect();

    let imported_activities_count = if rows_to_import.is_empty() {
        0
    } else {
        let imports: Vec<ActivityImport> = rows_to_import
            .iter()
            .map(|r| to_activity_import(&account_id, req.source, r))
            .collect();
        let result = state.activity_service.import_activities(imports).await?;
        state.health_service.clear_cache().await;
        result.activities.len()
    };

    let db_access = state.db_access.clone();
    let batch = tokio::task::spawn_blocking(move || -> ApiResult<ImportBatchRecord> {
        let conn = db_access.connect_rusqlite()?;
        record_import_batch(
            &conn,
            RecordImportBatchInput {
                source: req.source,
                filename: req.filename,
                account_id,
                currency: req.currency,
                total_rows: req.total_rows,
                imported_fingerprints,
                duplicate_count: req.duplicate_count + skipped_duplicates_count,
                warning_count: req.warning_count,
            },
        )
        .map_err(map_custom_error)
    })
    .await
    .map_err(|err| ApiError::Internal(err.to_string()))??;

    Ok(Json(CommitImportResponse {
        batch,
        imported_activities_count,
        skipped_duplicates_count,
    }))
}

async fn list_batches_handler(
    axum::Extension(state): axum::Extension<Arc<AppState>>,
) -> ApiResult<Json<Vec<ImportBatchRecord>>> {
    let db_access = state.db_access.clone();
    let batches = tokio::task::spawn_blocking(move || -> ApiResult<Vec<ImportBatchRecord>> {
        let conn = db_access.connect_rusqlite()?;
        list_import_batches(&conn, 20).map_err(map_custom_error)
    })
    .await
    .map_err(|err| ApiError::Internal(err.to_string()))??;

    Ok(Json(batches))
}

pub fn router() -> Router {
    Router::new()
        .route("/importers/preview", post(preview_import_handler))
        .route("/importers/commit", post(commit_import_handler))
        .route("/importers/batches", get(list_batches_handler))
}
