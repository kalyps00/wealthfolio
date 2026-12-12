//! Transaction importers for XTB (XLSX/CSV, PL & EN) and Bank Pekao (CSV/XLSX)
//! with deterministic SHA-256 idempotency, CFD warning guards, and Polish vs.
//! foreign dividend/interest tax classification.

pub mod models;
pub mod pekao;
pub mod repo;
pub mod xlsx;
pub mod xtb;

use std::collections::HashSet;

use crate::error::{CustomError, CustomResult};
pub use models::{
    ImportBatchRecord, ImportPreviewResponse, ImportRowStatus, ImportSource, ParsedImportRow,
    TaxEventClassification,
};
pub use repo::{
    filter_existing_fingerprints, list_import_batches, record_import_batch, RecordImportBatchInput,
};

/// Decodes raw bytes as UTF-8 (stripping BOM) or falls back to Windows-1250
/// (standard for Polish bank CSV exports such as Pekao24).
pub fn decode_polish_text(bytes: &[u8]) -> String {
    let stripped = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    if let Ok(utf8) = std::str::from_utf8(stripped) {
        return utf8.to_string();
    }
    let (decoded, _, _) = encoding_rs::WINDOWS_1250.decode(stripped);
    decoded.into_owned()
}

/// Detects whether bytes are a ZIP/XLSX container (PK\x03\x04 magic bytes).
pub fn is_xlsx_bytes(bytes: &[u8]) -> bool {
    bytes.len() >= 4 && &bytes[0..4] == b"PK\x03\x04"
}

/// Parses an uploaded broker/bank statement, auto-detecting XTB vs. Bank Pekao
/// when `requested_source` is `None`.
pub fn parse_statement(
    bytes: &[u8],
    filename: &str,
    account_id: &str,
    requested_source: Option<ImportSource>,
    default_currency: Option<&str>,
    existing_fingerprints: &HashSet<String>,
) -> CustomResult<ImportPreviewResponse> {
    let fallback_currency = default_currency
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_uppercase)
        .unwrap_or_else(|| "PLN".to_string());

    let (source, detected_currency, mut rows) = match requested_source {
        Some(ImportSource::Xtb) => xtb::parse_xtb(bytes, account_id, &fallback_currency)?,
        Some(ImportSource::Pekao) => pekao::parse_pekao(bytes, account_id, &fallback_currency)?,
        None => auto_detect_and_parse(bytes, filename, account_id, &fallback_currency)?,
    };

    let mut seen_in_file = HashSet::new();
    let mut ready_count = 0_usize;
    let mut duplicate_count = 0_usize;
    let mut warning_count = 0_usize;

    for row in &mut rows {
        if existing_fingerprints.contains(&row.fingerprint)
            || !seen_in_file.insert(row.fingerprint.clone())
        {
            row.status = ImportRowStatus::Duplicate;
            row.selected = false;
            duplicate_count += 1;
        } else if row.status == ImportRowStatus::Warning {
            warning_count += 1;
        } else {
            ready_count += 1;
        }
    }

    Ok(ImportPreviewResponse {
        source,
        filename: filename.to_string(),
        detected_currency,
        total_rows: rows.len(),
        ready_count,
        duplicate_count,
        warning_count,
        rows,
    })
}

fn auto_detect_and_parse(
    bytes: &[u8],
    filename: &str,
    account_id: &str,
    fallback_currency: &str,
) -> CustomResult<(ImportSource, String, Vec<ParsedImportRow>)> {
    let lower_name = filename.to_lowercase();
    if lower_name.contains("pekao") || lower_name.contains("peopay") {
        if let Ok(res) = pekao::parse_pekao(bytes, account_id, fallback_currency) {
            return Ok(res);
        }
    }
    if lower_name.contains("xtb") || is_xlsx_bytes(bytes) {
        if let Ok(res) = xtb::parse_xtb(bytes, account_id, fallback_currency) {
            return Ok(res);
        }
        if let Ok(res) = pekao::parse_pekao(bytes, account_id, fallback_currency) {
            return Ok(res);
        }
    } else {
        // CSV: inspect decoded header hints.
        let text = decode_polish_text(bytes);
        let head: String = text
            .lines()
            .take(15)
            .collect::<Vec<_>>()
            .join("\n")
            .to_lowercase();
        if head.contains("data księgowania")
            || head.contains("data ksiegowania")
            || head.contains("nadawca / odbiorca")
            || head.contains("tytuł operacji")
            || head.contains("tytul operacji")
        {
            return pekao::parse_pekao(bytes, account_id, fallback_currency);
        }
        if let Ok(res) = xtb::parse_xtb(bytes, account_id, fallback_currency) {
            return Ok(res);
        }
        if let Ok(res) = pekao::parse_pekao(bytes, account_id, fallback_currency) {
            return Ok(res);
        }
    }

    Err(CustomError::Validation(
        "Could not recognize statement format as XTB or Bank Pekao. Select the source explicitly or check the file headers.".to_string(),
    ))
}
