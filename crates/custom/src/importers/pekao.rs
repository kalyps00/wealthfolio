//! Bank Pekao S.A. (Pekao24 / PeoPay) CSV & XLSX statement parser.
//! Handles UTF-8 and Windows-1250 encodings, Polish decimal commas, thousand
//! spaces, and brokerage / IKE / IKZE / Treasury bond transfer hints.

use std::collections::HashMap;

use chrono::NaiveDate;
use rust_decimal::Decimal;

use super::models::{
    compute_row_fingerprint, ImportRowStatus, ImportSource, ParsedImportRow, TaxEventClassification,
};
use super::xlsx::{excel_serial_to_datetime, read_xlsx_sheets};
use super::xtb::parse_decimal_flexible;
use super::{decode_polish_text, is_xlsx_bytes};
use crate::error::{CustomError, CustomResult};

struct PekaoColumns {
    date: usize,
    counterparty: Option<usize>,
    title: Option<usize>,
    amount: usize,
    currency: Option<usize>,
    tx_type: Option<usize>,
    reference: Option<usize>,
}

pub fn parse_pekao(
    bytes: &[u8],
    account_id: &str,
    fallback_currency: &str,
) -> CustomResult<(ImportSource, String, Vec<ParsedImportRow>)> {
    let rows = if is_xlsx_bytes(bytes) {
        let sheets = read_xlsx_sheets(bytes)?;
        sheets
            .into_iter()
            .find(|s| locate_pekao_header(&s.rows).is_some())
            .map(|s| s.rows)
            .ok_or_else(|| {
                CustomError::Validation(
                    "Could not find Bank Pekao statement header in XLSX file.".to_string(),
                )
            })?
    } else {
        extract_pekao_csv_rows(bytes)?
    };

    let (header_idx, cols) = locate_pekao_header(&rows).ok_or_else(|| {
        CustomError::Validation(
            "Could not find Bank Pekao header row (expected Data księgowania / Data operacji and Kwota operacji)."
                .to_string(),
        )
    })?;

    let mut detected_currency = fallback_currency.to_string();
    let mut parsed = Vec::new();

    for (offset, row) in rows.iter().skip(header_idx + 1).enumerate() {
        let line_number = header_idx + offset + 2;
        let raw_date = cell(row, cols.date);
        let raw_amount = cell(row, cols.amount);
        if raw_date.is_empty() && raw_amount.is_empty() {
            continue;
        }

        let Some(date) = parse_pekao_date(&raw_date) else {
            continue;
        };
        let Some(signed_amount) = parse_decimal_flexible(&raw_amount) else {
            continue;
        };

        let row_currency = cols
            .currency
            .map(|i| cell(row, i).to_uppercase())
            .filter(|c| c.len() == 3 && c.chars().all(|ch| ch.is_ascii_alphabetic()))
            .unwrap_or_else(|| fallback_currency.to_string());
        detected_currency = row_currency.clone();

        let counterparty = cols
            .counterparty
            .map(|i| cell(row, i))
            .filter(|s| !s.is_empty());
        let title = cols.title.map(|i| cell(row, i)).filter(|s| !s.is_empty());
        let raw_type = cols
            .tx_type
            .map(|i| cell(row, i))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Pekao24".to_string());
        let reference = cols
            .reference
            .map(|i| cell(row, i))
            .filter(|s| !s.is_empty());

        let combined_desc = match (&counterparty, &title) {
            (Some(c), Some(t)) => format!("{c} — {t}"),
            (Some(c), None) => c.clone(),
            (None, Some(t)) => t.clone(),
            (None, None) => raw_type.clone(),
        };
        let lower_desc = normalize_pl(&combined_desc);
        let lower_type = normalize_pl(&raw_type);

        let mut fee = None;
        let mut tax = None;
        let mut is_external = true;
        let abs_amount = signed_amount.abs();

        let (activity_type, tax_classification) = if lower_desc.contains("podatek od odsetek")
            || lower_desc.contains("podatek belki")
            || lower_type.contains("podatek")
        {
            tax = Some(abs_amount);
            is_external = false;
            (
                "TAX".to_string(),
                TaxEventClassification::FreeFundsInterestFlatTaxExcluded,
            )
        } else if (lower_desc.contains("odsetki") || lower_type.contains("odsetki"))
            && signed_amount > Decimal::ZERO
        {
            is_external = false;
            (
                "INTEREST".to_string(),
                TaxEventClassification::FreeFundsInterestFlatTaxExcluded,
            )
        } else if (lower_desc.contains("prowizja")
            || lower_desc.contains("oplata za")
            || lower_type.contains("oplata"))
            && signed_amount < Decimal::ZERO
        {
            fee = Some(abs_amount);
            is_external = false;
            (
                "FEE".to_string(),
                TaxEventClassification::CashFlowNonTaxable,
            )
        } else if is_broker_or_savings_transfer(&lower_desc) {
            is_external = false;
            let t = if signed_amount >= Decimal::ZERO {
                "TRANSFER_IN"
            } else {
                "TRANSFER_OUT"
            };
            (t.to_string(), TaxEventClassification::CashFlowNonTaxable)
        } else if signed_amount >= Decimal::ZERO {
            (
                "DEPOSIT".to_string(),
                TaxEventClassification::CashFlowNonTaxable,
            )
        } else {
            (
                "WITHDRAWAL".to_string(),
                TaxEventClassification::CashFlowNonTaxable,
            )
        };

        let amount_str = signed_amount.to_string();
        let fingerprint = compute_row_fingerprint(&[
            "PEKAO",
            account_id,
            reference.as_deref().unwrap_or(""),
            &date,
            &amount_str,
            &row_currency,
            &combined_desc,
        ]);

        parsed.push(ParsedImportRow {
            line_number,
            fingerprint,
            external_id: reference,
            date,
            activity_type,
            symbol: String::new(),
            raw_symbol: None,
            quantity: None,
            unit_price: None,
            amount: abs_amount,
            fee,
            tax,
            currency: row_currency,
            comment: Some(combined_desc),
            is_external,
            raw_type,
            tax_classification,
            country_code: Some("PL".to_string()),
            status: ImportRowStatus::Ready,
            selected: true,
            warnings: Vec::new(),
        });
    }

    if parsed.is_empty() {
        return Err(CustomError::Validation(
            "Bank Pekao header was recognized, but no transaction rows were found.".to_string(),
        ));
    }

    Ok((ImportSource::Pekao, detected_currency, parsed))
}

fn is_broker_or_savings_transfer(lower_desc: &str) -> bool {
    lower_desc.contains("xtb")
        || lower_desc.contains("obligacje")
        || lower_desc.contains("biuro maklerskie")
        || lower_desc.contains("dom maklerski")
        || lower_desc.contains(" ike")
        || lower_desc.contains("ikze")
        || lower_desc.contains("przelew wlasny")
}

fn extract_pekao_csv_rows(bytes: &[u8]) -> CustomResult<Vec<Vec<String>>> {
    let text = decode_polish_text(bytes);
    let sample: String = text.lines().take(20).collect::<Vec<_>>().join("\n");
    let delimiter = if sample.matches(';').count() >= sample.matches(',').count() {
        b';'
    } else {
        b','
    };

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
    Ok(rows)
}

fn locate_pekao_header(rows: &[Vec<String>]) -> Option<(usize, PekaoColumns)> {
    for (idx, row) in rows.iter().take(40).enumerate() {
        let mut map = HashMap::new();
        for (col_idx, raw) in row.iter().enumerate() {
            let key = normalize_pl(raw);
            if !key.is_empty() {
                map.entry(key).or_insert(col_idx);
            }
        }

        let date = find_col(
            &map,
            &[
                "data ksiegowania",
                "data operacji",
                "data waluty",
                "data transakcji",
            ],
        );
        let amount = find_col(&map, &["kwota operacji", "kwota", "kwota transakcji"]);

        if let (Some(date), Some(amount)) = (date, amount) {
            return Some((
                idx,
                PekaoColumns {
                    date,
                    counterparty: find_col(
                        &map,
                        &[
                            "nadawca / odbiorca",
                            "nadawca/odbiorca",
                            "kontrahent",
                            "odbiorca / nadawca",
                        ],
                    ),
                    title: find_col(&map, &["tytul operacji", "tytul", "opis operacji", "opis"]),
                    amount,
                    currency: find_col(&map, &["waluta", "waluta operacji"]),
                    tx_type: find_col(&map, &["typ operacji", "kategoria", "rodzaj operacji"]),
                    reference: find_col(&map, &["numer referencyjny", "nr referencyjny", "id"]),
                },
            ));
        }
    }
    None
}

fn normalize_pl(raw: &str) -> String {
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

fn parse_pekao_date(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(serial) = trimmed.parse::<f64>() {
        if serial > 20_000.0 && serial < 100_000.0 {
            if let Some(dt) = excel_serial_to_datetime(serial) {
                return Some(dt.format("%Y-%m-%d").to_string());
            }
        }
    }
    for fmt in ["%d.%m.%Y", "%Y-%m-%d", "%d-%m-%Y", "%d/%m/%Y"] {
        if let Ok(d) = NaiveDate::parse_from_str(trimmed, fmt) {
            return Some(d.format("%Y-%m-%d").to_string());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal_macros::dec;

    #[test]
    fn parses_windows_1250_pekao24_csv_with_polish_amounts_and_transfers() {
        let utf8_csv = concat!(
            "Data księgowania;Data waluty;Nadawca / Odbiorca;Adres;Rachunek źródłowy;Rachunek docelowy;Tytuł operacji;Kwota operacji;Waluta;Numer referencyjny;Typ operacji\n",
            "10.05.2025;10.05.2025;XTB S.A.;Warszawa;111;222;Zasilenie konta XTB; -1 500,50;PLN;REF001;Przelew wychodzący\n",
            "15.05.2025;15.05.2025;Pracodawca Sp. z o.o.;Kraków;333;111;Wynagrodzenie;8 200,00;PLN;REF002;Przelew przychodzący\n",
            "31.05.2025;31.05.2025;Bank Pekao S.A.;;111;111;Kapitalizacja odsetek;42,15;PLN;REF003;Odsetki\n",
            "31.05.2025;31.05.2025;Bank Pekao S.A.;;111;111;Podatek od odsetek;-8,01;PLN;REF004;Podatek\n"
        );
        let (encoded, _, _) = encoding_rs::WINDOWS_1250.encode(utf8_csv);

        let (src, currency, rows) = parse_pekao(&encoded, "acc-pekao", "PLN").expect("parse pekao");
        assert_eq!(src, ImportSource::Pekao);
        assert_eq!(currency, "PLN");
        assert_eq!(rows.len(), 4);

        // XTB funding -> TRANSFER_OUT
        assert_eq!(rows[0].date, "2025-05-10");
        assert_eq!(rows[0].activity_type, "TRANSFER_OUT");
        assert_eq!(rows[0].amount, dec!(1500.50));
        assert!(!rows[0].is_external);

        // Salary -> DEPOSIT
        assert_eq!(rows[1].activity_type, "DEPOSIT");
        assert_eq!(rows[1].amount, dec!(8200.00));
        assert!(rows[1].is_external);

        // Bank interest & Belka tax -> INTEREST / TAX (excluded from PIT-38)
        assert_eq!(rows[2].activity_type, "INTEREST");
        assert_eq!(
            rows[2].tax_classification,
            TaxEventClassification::FreeFundsInterestFlatTaxExcluded
        );
        assert_eq!(rows[3].activity_type, "TAX");
        assert_eq!(rows[3].tax, Some(dec!(8.01)));
    }
}
