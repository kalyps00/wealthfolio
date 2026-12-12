//! XTB (xStation 5) XLSX & CSV statement parser (supports both English and
//! Polish exports, fractional shares, Polish vs. foreign dividend classification,
//! free-funds interest, and explicit CFD/Forex/crypto warning guards).

use std::collections::HashMap;
use std::str::FromStr;

use chrono::{NaiveDate, NaiveDateTime};
use rust_decimal::Decimal;

use super::models::{
    compute_row_fingerprint, ImportRowStatus, ImportSource, ParsedImportRow, TaxEventClassification,
};
use super::xlsx::{excel_serial_to_datetime, read_xlsx_sheets};
use super::{decode_polish_text, is_xlsx_bytes};
use crate::error::{CustomError, CustomResult};

struct ColumnMap {
    id: Option<usize>,
    tx_type: usize,
    time: usize,
    symbol: Option<usize>,
    comment: Option<usize>,
    amount: usize,
}

pub fn parse_xtb(
    bytes: &[u8],
    account_id: &str,
    fallback_currency: &str,
) -> CustomResult<(ImportSource, String, Vec<ParsedImportRow>)> {
    let (currency, rows) = if is_xlsx_bytes(bytes) {
        extract_xtb_xlsx_rows(bytes, fallback_currency)?
    } else {
        extract_xtb_csv_rows(bytes, fallback_currency)?
    };

    let (header_idx, cols) = locate_xtb_header(&rows).ok_or_else(|| {
        CustomError::Validation(
            "Could not find XTB header row (expected Type/Typ, Time/Czas, Amount/Kwota)."
                .to_string(),
        )
    })?;

    let mut parsed = Vec::new();
    for (offset, row) in rows.iter().skip(header_idx + 1).enumerate() {
        let line_number = header_idx + offset + 2;
        let raw_type = cell(row, cols.tx_type);
        let raw_time = cell(row, cols.time);
        let raw_amount = cell(row, cols.amount);
        if raw_type.is_empty() && raw_time.is_empty() && raw_amount.is_empty() {
            continue;
        }
        // Stop or skip summary footer rows (e.g. "Total").
        let type_lower = raw_type.to_lowercase();
        if type_lower == "total" || type_lower == "razem" || type_lower == "suma" {
            continue;
        }

        let Some(date) = parse_xtb_datetime(&raw_time) else {
            continue;
        };
        let Some(signed_amount) = parse_decimal_flexible(&raw_amount) else {
            continue;
        };

        let raw_id = cols.id.map(|i| cell(row, i)).filter(|s| !s.is_empty());
        let raw_symbol = cols.symbol.map(|i| cell(row, i)).filter(|s| !s.is_empty());
        let raw_comment = cols.comment.map(|i| cell(row, i)).filter(|s| !s.is_empty());

        let mapped = map_xtb_row(
            line_number,
            account_id,
            &currency,
            raw_id,
            &raw_type,
            &date,
            raw_symbol,
            raw_comment,
            signed_amount,
        );
        parsed.push(mapped);
    }

    if parsed.is_empty() {
        return Err(CustomError::Validation(
            "XTB header was recognized, but no transaction rows were found.".to_string(),
        ));
    }

    Ok((ImportSource::Xtb, currency, parsed))
}

fn extract_xtb_xlsx_rows(
    bytes: &[u8],
    fallback_currency: &str,
) -> CustomResult<(String, Vec<Vec<String>>)> {
    let sheets = read_xlsx_sheets(bytes)?;
    let mut detected_currency = fallback_currency.to_string();

    // Scan workbook metadata cells for "Currency" / "Waluta" (e.g., PLN, USD, EUR).
    for sheet in &sheets {
        for row in sheet.rows.iter().take(15) {
            for (idx, cell_val) in row.iter().enumerate() {
                let lower = cell_val.trim().to_lowercase();
                if lower == "currency" || lower == "waluta" {
                    if let Some(next) = row.get(idx + 1) {
                        let code = next.trim().to_uppercase();
                        if code.len() == 3 && code.chars().all(|c| c.is_ascii_alphabetic()) {
                            detected_currency = code;
                        }
                    }
                }
            }
        }
    }

    // Prefer the cash operation history sheet; otherwise pick the first sheet with an XTB header.
    let target = sheets
        .iter()
        .find(|s| {
            let n = s.name.to_lowercase();
            n.contains("cash operation")
                || n.contains("operacji gotówkowych")
                || n.contains("operacji gotowkowych")
        })
        .or_else(|| sheets.iter().find(|s| locate_xtb_header(&s.rows).is_some()))
        .ok_or_else(|| {
            CustomError::Validation(
                "No XTB 'CASH OPERATION HISTORY' worksheet found in XLSX file.".to_string(),
            )
        })?;

    Ok((detected_currency, target.rows.clone()))
}

fn extract_xtb_csv_rows(
    bytes: &[u8],
    fallback_currency: &str,
) -> CustomResult<(String, Vec<Vec<String>>)> {
    let text = decode_polish_text(bytes);
    let delimiter = detect_csv_delimiter(&text);
    let mut reader = csv::ReaderBuilder::new()
        .delimiter(delimiter)
        .has_headers(false)
        .flexible(true)
        .from_reader(text.as_bytes());

    let mut rows = Vec::new();
    for rec in reader.records() {
        let record = rec.map_err(|e| CustomError::Validation(format!("CSV parse error: {e}")))?;
        rows.push(record.iter().map(|s| s.trim().to_string()).collect());
    }

    Ok((fallback_currency.to_string(), rows))
}

fn detect_csv_delimiter(text: &str) -> u8 {
    let sample: String = text.lines().take(15).collect::<Vec<_>>().join("\n");
    let semicolons = sample.matches(';').count();
    let commas = sample.matches(',').count();
    if semicolons >= commas {
        b';'
    } else {
        b','
    }
}

fn locate_xtb_header(rows: &[Vec<String>]) -> Option<(usize, ColumnMap)> {
    for (idx, row) in rows.iter().take(40).enumerate() {
        let mut map = HashMap::new();
        for (col_idx, raw) in row.iter().enumerate() {
            let key = normalize_header(raw);
            if !key.is_empty() {
                map.entry(key).or_insert(col_idx);
            }
        }

        let tx_type = find_col(&map, &["type", "typ", "operation type", "typ operacji"]);
        let time = find_col(&map, &["time", "czas", "date", "data"]);
        let amount = find_col(&map, &["amount", "kwota"]);

        if let (Some(tx_type), Some(time), Some(amount)) = (tx_type, time, amount) {
            return Some((
                idx,
                ColumnMap {
                    id: find_col(&map, &["id", "operation id", "nr operacji"]),
                    tx_type,
                    time,
                    symbol: find_col(&map, &["symbol", "instrument", "ticker"]),
                    comment: find_col(&map, &["comment", "komentarz", "opis"]),
                    amount,
                },
            ));
        }
    }
    None
}

fn normalize_header(raw: &str) -> String {
    raw.trim()
        .to_lowercase()
        .replace('ó', "o")
        .replace('ł', "l")
        .replace('ą', "a")
        .replace('ć', "c")
        .replace('ę', "e")
        .replace('ń', "n")
        .replace('ś', "s")
        .replace(['ź', 'ż'], "z")
}

fn find_col(map: &HashMap<String, usize>, candidates: &[&str]) -> Option<usize> {
    candidates.iter().find_map(|c| map.get(*c).copied())
}

fn cell(row: &[String], idx: usize) -> String {
    row.get(idx)
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

pub fn parse_decimal_flexible(raw: &str) -> Option<Decimal> {
    let cleaned = raw
        .trim()
        .replace(['\u{00A0}', '\u{202F}', ' '], "")
        .replace("PLN", "")
        .replace("USD", "")
        .replace("EUR", "");
    if cleaned.is_empty() {
        return None;
    }
    // Handle Polish decimal comma when no dot is present (or comma appears after dot).
    let normalized = match (cleaned.rfind(','), cleaned.rfind('.')) {
        (Some(c), Some(d)) if c > d => cleaned.replace('.', "").replace(',', "."),
        (Some(_), None) => cleaned.replace(',', "."),
        _ => cleaned.replace(',', ""),
    };
    Decimal::from_str(&normalized).ok()
}

fn parse_xtb_datetime(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    // Excel serial date (e.g. "45787.416666")
    if let Ok(serial) = trimmed.parse::<f64>() {
        if serial > 20_000.0 && serial < 100_000.0 {
            if let Some(dt) = excel_serial_to_datetime(serial) {
                return Some(dt.format("%Y-%m-%dT%H:%M:%SZ").to_string());
            }
        }
    }

    let dt_formats = [
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%d %H:%M",
        "%d.%m.%Y %H:%M:%S",
        "%d.%m.%Y %H:%M",
        "%d/%m/%Y %H:%M:%S",
        "%d/%m/%Y %H:%M",
        "%Y-%m-%dT%H:%M:%S",
        "%Y-%m-%dT%H:%M:%SZ",
    ];
    for fmt in dt_formats {
        if let Ok(dt) = NaiveDateTime::parse_from_str(trimmed, fmt) {
            return Some(dt.format("%Y-%m-%dT%H:%M:%SZ").to_string());
        }
    }

    let date_formats = ["%Y-%m-%d", "%d.%m.%Y", "%d/%m/%Y"];
    for fmt in date_formats {
        if let Ok(d) = NaiveDate::parse_from_str(trimmed, fmt) {
            return Some(d.format("%Y-%m-%d").to_string());
        }
    }

    None
}

/// Normalizes an XTB ticker suffix (`.PL` -> `.WA`, `.US` -> bare, `.UK` -> `.L`)
/// and infers the issuer/exchange country code.
pub fn normalize_xtb_symbol(raw_symbol: &str) -> (String, Option<String>) {
    let upper = raw_symbol.trim().to_uppercase();
    if let Some(base) = upper.strip_suffix(".PL") {
        return (format!("{base}.WA"), Some("PL".to_string()));
    }
    if let Some(base) = upper.strip_suffix(".US") {
        return (base.to_string(), Some("US".to_string()));
    }
    if let Some(base) = upper.strip_suffix(".UK") {
        return (format!("{base}.L"), Some("GB".to_string()));
    }
    if upper.ends_with(".DE") {
        return (upper, Some("DE".to_string()));
    }
    if let Some(base) = upper.strip_suffix(".NL") {
        return (format!("{base}.AS"), Some("NL".to_string()));
    }
    if let Some(base) = upper.strip_suffix(".FR") {
        return (format!("{base}.PA"), Some("FR".to_string()));
    }
    if let Some(base) = upper.strip_suffix(".CH") {
        return (format!("{base}.SW"), Some("CH".to_string()));
    }
    if upper.ends_with(".WA") {
        return (upper, Some("PL".to_string()));
    }
    (upper, None)
}

/// Extracts an ISO country code from an ISIN embedded in a comment (e.g. `IE00BK5BQT80`).
fn extract_isin_country(comment: &str) -> Option<String> {
    for token in comment.split(|c: char| !c.is_ascii_alphanumeric()) {
        if token.len() == 12
            && token.as_bytes()[0].is_ascii_uppercase()
            && token.as_bytes()[1].is_ascii_uppercase()
            && token[2..].chars().all(|c| c.is_ascii_alphanumeric())
            && token[2..].chars().any(|c| c.is_ascii_digit())
        {
            return Some(token[0..2].to_string());
        }
    }
    None
}

/// Parses XTB trade comment such as:
/// - `OPEN BUY 2 @ 185.20`
/// - `OPEN BUY 0.2500/1.0000 @ 512.40`
/// - `CLOSE BUY 1.5 @ 210.00`
pub fn parse_xtb_trade_comment(comment: &str) -> Option<(Decimal, Decimal)> {
    let at_pos = comment.find('@')?;
    let left = comment[..at_pos].trim();
    let right = comment[at_pos + 1..].trim();

    let qty_token = left.split_whitespace().last()?;
    let qty_str = qty_token.split('/').next().unwrap_or(qty_token);
    let price_token = right.split_whitespace().next()?;

    let qty = parse_decimal_flexible(qty_str)?;
    let price = parse_decimal_flexible(price_token)?;
    if qty > Decimal::ZERO && price > Decimal::ZERO {
        Some((qty, price))
    } else {
        None
    }
}

fn looks_like_cfd_symbol(raw_symbol: &str) -> bool {
    let upper = raw_symbol.trim().to_uppercase();
    // XTB cash equities/ETFs always have a country suffix (.US, .PL, .DE, .UK, .NL, .FR, .CH, .ES, .IT).
    if upper.contains('.') {
        return false;
    }
    matches!(
        upper.as_str(),
        "US500"
            | "US100"
            | "US30"
            | "DE40"
            | "DE30"
            | "W20"
            | "GOLD"
            | "SILVER"
            | "OIL"
            | "OIL.WTI"
            | "NATGAS"
            | "EURUSD"
            | "USDPLN"
            | "EURPLN"
            | "GBPUSD"
            | "BITCOIN"
            | "ETHEREUM"
            | "BTCUSD"
            | "ETHUSD"
    )
}

#[allow(clippy::too_many_arguments)]
fn map_xtb_row(
    line_number: usize,
    account_id: &str,
    currency: &str,
    external_id: Option<String>,
    raw_type: &str,
    date: &str,
    raw_symbol: Option<String>,
    comment: Option<String>,
    signed_amount: Decimal,
) -> ParsedImportRow {
    let type_norm = normalize_header(raw_type);
    let (symbol, inferred_country) = raw_symbol
        .as_deref()
        .map(normalize_xtb_symbol)
        .unwrap_or_else(|| (String::new(), None));
    let country_code = comment
        .as_deref()
        .and_then(extract_isin_country)
        .or(inferred_country);

    let mut quantity: Option<Decimal> = None;
    let mut unit_price: Option<Decimal> = None;
    let mut fee: Option<Decimal> = None;
    let mut tax: Option<Decimal> = None;
    let mut is_external = false;
    let mut status = ImportRowStatus::Ready;
    let mut selected = true;
    let mut warnings = Vec::new();
    let abs_amount = signed_amount.abs();

    let (activity_type, tax_classification) = if type_norm.contains("stock purchase")
        || type_norm.contains("stocks/etf purchase")
        || type_norm.contains("zakup akcji")
    {
        if let Some((q, p)) = comment.as_deref().and_then(parse_xtb_trade_comment) {
            quantity = Some(q);
            unit_price = Some(p);
        } else {
            warnings.push(
                "Could not extract quantity/price from XTB comment; verify before committing."
                    .to_string(),
            );
            status = ImportRowStatus::Warning;
        }
        ("BUY".to_string(), TaxEventClassification::CapitalGainsPit38)
    } else if type_norm.contains("stock sale")
        || type_norm.contains("stocks/etf sale")
        || type_norm.contains("sprzedaz akcji")
    {
        if let Some((q, p)) = comment.as_deref().and_then(parse_xtb_trade_comment) {
            quantity = Some(q);
            unit_price = Some(p);
        } else {
            warnings.push(
                "Could not extract quantity/price from XTB comment; verify before committing."
                    .to_string(),
            );
            status = ImportRowStatus::Warning;
        }
        (
            "SELL".to_string(),
            TaxEventClassification::CapitalGainsPit38,
        )
    } else if type_norm.contains("withholding tax") || type_norm.contains("podatek u zrodla") {
        tax = Some(abs_amount);
        let is_polish = country_code.as_deref() == Some("PL");
        let class = if is_polish {
            TaxEventClassification::PolishDividendFlatTaxExcluded
        } else {
            TaxEventClassification::ForeignWhtPit38
        };
        ("TAX".to_string(), class)
    } else if type_norm.contains("divident")
        || type_norm.contains("dividend")
        || type_norm.contains("dywidend")
    {
        let is_polish = country_code.as_deref() == Some("PL");
        let class = if is_polish {
            TaxEventClassification::PolishDividendFlatTaxExcluded
        } else {
            TaxEventClassification::ForeignDividendPit38
        };
        ("DIVIDEND".to_string(), class)
    } else if type_norm.contains("free-funds interest tax")
        || type_norm.contains("podatek od odsetek")
    {
        tax = Some(abs_amount);
        (
            "TAX".to_string(),
            TaxEventClassification::FreeFundsInterestFlatTaxExcluded,
        )
    } else if type_norm.contains("free-funds interest")
        || type_norm.contains("odsetki od wolnych srodkow")
    {
        (
            "INTEREST".to_string(),
            TaxEventClassification::FreeFundsInterestFlatTaxExcluded,
        )
    } else if type_norm.contains("deposit") || type_norm.contains("wplata") {
        is_external = true;
        (
            "DEPOSIT".to_string(),
            TaxEventClassification::CashFlowNonTaxable,
        )
    } else if type_norm.contains("withdrawal") || type_norm.contains("wyplata") {
        is_external = true;
        (
            "WITHDRAWAL".to_string(),
            TaxEventClassification::CashFlowNonTaxable,
        )
    } else if type_norm.contains("subaccount transfer") || type_norm.contains("transfer") {
        let t = if signed_amount >= Decimal::ZERO {
            "TRANSFER_IN"
        } else {
            "TRANSFER_OUT"
        };
        (t.to_string(), TaxEventClassification::CashFlowNonTaxable)
    } else if type_norm.contains("sec fee")
        || type_norm.contains("commission")
        || type_norm.contains("prowizja")
        || type_norm == "fee"
    {
        fee = Some(abs_amount);
        ("FEE".to_string(), TaxEventClassification::CapitalGainsPit38)
    } else if type_norm.contains("profit/loss")
        || type_norm.contains("close trade")
        || type_norm.contains("swap")
        || type_norm.contains("rollover")
        || type_norm.contains("cfd")
        || raw_symbol.as_deref().is_some_and(looks_like_cfd_symbol)
    {
        status = ImportRowStatus::Warning;
        selected = false;
        warnings.push(
            "CFD / Forex / non-equity operation detected — skipped by default so stock/ETF FIFO is not corrupted."
                .to_string(),
        );
        (
            "ADJUSTMENT".to_string(),
            TaxEventClassification::CfdWarningExcluded,
        )
    } else {
        status = ImportRowStatus::Warning;
        selected = false;
        warnings.push(format!(
            "Unrecognized XTB operation type '{raw_type}' — review manually before importing."
        ));
        (
            "ADJUSTMENT".to_string(),
            TaxEventClassification::CashFlowNonTaxable,
        )
    };

    let amount_str = signed_amount.to_string();
    let fingerprint = compute_row_fingerprint(&[
        "XTB",
        account_id,
        external_id.as_deref().unwrap_or(""),
        date,
        &activity_type,
        &symbol,
        &amount_str,
        comment.as_deref().unwrap_or(""),
    ]);

    ParsedImportRow {
        line_number,
        fingerprint,
        external_id,
        date: date.to_string(),
        activity_type,
        symbol,
        raw_symbol,
        quantity,
        unit_price,
        amount: abs_amount,
        fee,
        tax,
        currency: currency.to_string(),
        comment,
        is_external,
        raw_type: raw_type.to_string(),
        tax_classification,
        country_code,
        status,
        selected,
        warnings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::importers::xlsx::tests::build_test_xlsx;
    use rust_decimal_macros::dec;

    #[test]
    fn parses_xtb_xlsx_with_fractional_buy_dividends_interest_and_cfd_warning() {
        let bytes = build_test_xlsx(
            "CASH OPERATION HISTORY",
            &[
                vec!["Currency", "USD", "", "", "", ""],
                vec!["ID", "Type", "Time", "Symbol", "Comment", "Amount"],
                vec![
                    "1001",
                    "Deposit",
                    "2025-02-01 09:00:00",
                    "",
                    "Bank transfer",
                    "2000.00",
                ],
                vec![
                    "1002",
                    "Stock purchase",
                    "2025-02-02 15:30:00",
                    "AAPL.US",
                    "OPEN BUY 2.5000/2.5000 @ 200.00",
                    "-500.00",
                ],
                vec![
                    "1003",
                    "DIVIDENT",
                    "2025-03-10 12:00:00",
                    "AAPL.US",
                    "AAPL.US USD 0.25/ SHR",
                    "10.00",
                ],
                vec![
                    "1004",
                    "Withholding Tax",
                    "2025-03-10 12:00:01",
                    "AAPL.US",
                    "AAPL.US WHT 15%",
                    "-1.50",
                ],
                vec![
                    "1005",
                    "DIVIDENT",
                    "2025-04-15 10:00:00",
                    "PKO.PL",
                    "PKO.PL PLN 2.50/ SHR",
                    "100.00",
                ],
                vec![
                    "1006",
                    "Free-funds Interest",
                    "2025-04-30 23:59:00",
                    "",
                    "Interest for April",
                    "12.34",
                ],
                vec![
                    "1007",
                    "Close Trade",
                    "2025-05-01 11:00:00",
                    "US500",
                    "CFD profit",
                    "45.00",
                ],
            ],
        );

        let (src, currency, rows) = parse_xtb(&bytes, "acc-1", "PLN").expect("parse xtb");
        assert_eq!(src, ImportSource::Xtb);
        assert_eq!(currency, "USD");
        assert_eq!(rows.len(), 7);

        // Fractional BUY
        assert_eq!(rows[1].activity_type, "BUY");
        assert_eq!(rows[1].symbol, "AAPL");
        assert_eq!(rows[1].quantity, Some(dec!(2.5)));
        assert_eq!(rows[1].unit_price, Some(dec!(200.00)));
        assert_eq!(rows[1].country_code.as_deref(), Some("US"));

        // Foreign dividend + WHT -> PIT-38
        assert_eq!(
            rows[2].tax_classification,
            TaxEventClassification::ForeignDividendPit38
        );
        assert_eq!(
            rows[3].tax_classification,
            TaxEventClassification::ForeignWhtPit38
        );
        assert_eq!(rows[3].tax, Some(dec!(1.50)));

        // Polish dividend -> normalized to .WA and excluded from PIT-38
        assert_eq!(rows[4].symbol, "PKO.WA");
        assert_eq!(
            rows[4].tax_classification,
            TaxEventClassification::PolishDividendFlatTaxExcluded
        );

        // Free-funds interest -> excluded from PIT-38
        assert_eq!(
            rows[5].tax_classification,
            TaxEventClassification::FreeFundsInterestFlatTaxExcluded
        );

        // CFD -> flagged as WARNING and unselected by default
        assert_eq!(rows[6].status, ImportRowStatus::Warning);
        assert!(!rows[6].selected);
        assert_eq!(
            rows[6].tax_classification,
            TaxEventClassification::CfdWarningExcluded
        );
    }
}
