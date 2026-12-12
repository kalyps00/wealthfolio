use std::str::FromStr;

use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::CustomError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum ImportSource {
    Xtb,
    Pekao,
}

impl ImportSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Xtb => "XTB",
            Self::Pekao => "PEKAO",
        }
    }
}

impl FromStr for ImportSource {
    type Err = CustomError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_uppercase().as_str() {
            "XTB" => Ok(Self::Xtb),
            "PEKAO" => Ok(Self::Pekao),
            other => Err(CustomError::Validation(format!(
                "Unsupported import source: {other}"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ImportRowStatus {
    Ready,
    Duplicate,
    Warning,
}

/// Polish tax classification attached to parsed transactions so Phase 4's
/// PIT-38 engine cleanly separates taxable foreign events from Polish flat-tax
/// events already settled at source (e.g. PL dividends & XTB free-funds interest).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum TaxEventClassification {
    CapitalGainsPit38,
    ForeignDividendPit38,
    ForeignWhtPit38,
    PolishDividendFlatTaxExcluded,
    FreeFundsInterestFlatTaxExcluded,
    CashFlowNonTaxable,
    CfdWarningExcluded,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedImportRow {
    pub line_number: usize,
    pub fingerprint: String,
    pub external_id: Option<String>,
    /// ISO date or timestamp (`YYYY-MM-DD` or `YYYY-MM-DDTHH:MM:SSZ`).
    pub date: String,
    /// Wealthfolio activity type (`BUY`, `SELL`, `DIVIDEND`, `INTEREST`, `DEPOSIT`, `WITHDRAWAL`, `FEE`, `TAX`, `TRANSFER_IN`, `TRANSFER_OUT`).
    pub activity_type: String,
    /// Normalized symbol (e.g. `AAPL`, `CDR.WA`, `VWCE.DE`) or empty for pure cash rows.
    pub symbol: String,
    pub raw_symbol: Option<String>,
    #[serde(default, with = "rust_decimal::serde::str_option")]
    pub quantity: Option<Decimal>,
    #[serde(default, with = "rust_decimal::serde::str_option")]
    pub unit_price: Option<Decimal>,
    #[serde(with = "rust_decimal::serde::str")]
    pub amount: Decimal,
    #[serde(default, with = "rust_decimal::serde::str_option")]
    pub fee: Option<Decimal>,
    #[serde(default, with = "rust_decimal::serde::str_option")]
    pub tax: Option<Decimal>,
    pub currency: String,
    pub comment: Option<String>,
    pub is_external: bool,
    pub raw_type: String,
    pub tax_classification: TaxEventClassification,
    pub country_code: Option<String>,
    pub status: ImportRowStatus,
    pub selected: bool,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportPreviewResponse {
    pub source: ImportSource,
    pub filename: String,
    pub detected_currency: String,
    pub total_rows: usize,
    pub ready_count: usize,
    pub duplicate_count: usize,
    pub warning_count: usize,
    pub rows: Vec<ParsedImportRow>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportBatchRecord {
    pub id: String,
    pub source: ImportSource,
    pub filename: String,
    pub account_id: String,
    pub currency: String,
    pub total_rows: usize,
    pub imported_count: usize,
    pub duplicate_count: usize,
    pub warning_count: usize,
    pub created_at: String,
}

/// Computes a deterministic SHA-256 fingerprint for idempotent re-imports.
pub fn compute_row_fingerprint(parts: &[&str]) -> String {
    let mut hasher = Sha256::new();
    for (idx, part) in parts.iter().enumerate() {
        if idx > 0 {
            hasher.update(b"|");
        }
        hasher.update(part.trim().as_bytes());
    }
    hex::encode(hasher.finalize())
}
