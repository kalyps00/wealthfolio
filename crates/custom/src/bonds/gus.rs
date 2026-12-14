//! Official GUS (Statistics Poland) monthly CPI fetcher and CSV parser.
//!
//! Data source:
//! - Primary discovery: Poland Open Data API (`api.dane.gov.pl`) searching for
//!   GUS's official "Miesięczne wskaźniki cen towarów i usług konsumpcyjnych od 1982 roku"
//!   CSV resource.
//! - Fallback discovery: scraping the stable `stat.gov.pl` publication page for
//!   the newest `.csv` attachment URL.
//! - Manual override: caller may pass an explicit `csv_url`.
//!
//! Only rows representing year-over-year CPI (`Analogiczny miesiąc poprzedniego
//! roku = 100`) are imported. The GUS index (e.g. `104,2` = 104.2) is converted
//! to exact percentage (`Decimal("4.2") = index - 100`).
//!
//! User-edit precedence invariant: unless `overwrite` is `true`, user-entered
//! rows (`source` other than `"GUS (seed)"` and `"GUS (auto)"`) are NEVER
//! overwritten.

use std::collections::BTreeMap;
use std::str::FromStr;

use encoding_rs::WINDOWS_1250;
use rusqlite::Connection;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{CustomError, CustomResult};

use super::models::UpsertCpiRateInput;
use super::repo::{list_cpi_rates, upsert_cpi_rate};

const DANE_GOV_SEARCH_URL: &str = "https://api.dane.gov.pl/1.4/resources?q=miesieczne_wskazniki_cen_towarow_i_uslug_konsumpcyjnych_od_1982_roku&sort=-data_date&per_page=10";
const STAT_GOV_PAGE_URL: &str = "https://stat.gov.pl/obszary-tematyczne/ceny-handel/wskazniki-cen/wskazniki-cen-towarow-i-uslug-konsumpcyjnych-pot-inflacja-/miesieczne-wskazniki-cen-towarow-i-uslug-konsumpcyjnych-od-1982-roku/";
const GUS_AUTO_SOURCE: &str = "GUS (auto)";
const GUS_SEED_SOURCE: &str = "GUS (seed)";
const USER_AGENT: &str = "wealthfolio-custom/1.0 (personal-portfolio-tracker)";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GusCpiEntry {
    pub year: i32,
    pub month: u32,
    #[serde(with = "rust_decimal::serde::str")]
    pub cpi_yoy_pct: Decimal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GusCpiSyncResult {
    pub source_url: String,
    pub parsed_count: usize,
    pub inserted_count: usize,
    pub updated_count: usize,
    pub skipped_manual_count: usize,
    pub latest_period: Option<String>,
}

fn normalize_pl_text(input: &str) -> String {
    input
        .trim_start_matches('\u{feff}')
        .trim()
        .to_lowercase()
        .chars()
        .map(|ch| match ch {
            'ą' => 'a',
            'ć' => 'c',
            'ę' => 'e',
            'ł' => 'l',
            'ń' => 'n',
            'ó' => 'o',
            'ś' => 's',
            'ź' | 'ż' => 'z',
            other => other,
        })
        .collect()
}

fn decode_csv_bytes(bytes: &[u8]) -> String {
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.trim_start_matches('\u{feff}').to_string();
    }
    let (decoded, _, _) = WINDOWS_1250.decode(bytes);
    decoded.trim_start_matches('\u{feff}').to_string()
}

fn detect_delimiter(header_line: &str) -> u8 {
    let semicolons = header_line.matches(';').count();
    let commas = header_line.matches(',').count();
    if semicolons >= commas {
        b';'
    } else {
        b','
    }
}

fn parse_decimal_pl(raw: &str) -> Option<Decimal> {
    let cleaned = raw.trim().replace(['\u{00a0}', ' '], "").replace(',', ".");
    if cleaned.is_empty() || cleaned == "-" || cleaned == "." {
        return None;
    }
    Decimal::from_str(&cleaned).ok()
}

/// Parses an official GUS monthly CPI CSV file into `(year, month) -> y/y %`
/// entries, selecting only rows with `Analogiczny miesiąc poprzedniego roku = 100`.
pub fn parse_gus_cpi_csv(bytes: &[u8], min_year: i32) -> CustomResult<Vec<GusCpiEntry>> {
    let text = decode_csv_bytes(bytes);
    let first_line = text
        .lines()
        .find(|line| !line.trim().is_empty())
        .ok_or_else(|| CustomError::External("Empty GUS CPI CSV payload".to_string()))?;
    let delimiter = detect_delimiter(first_line);

    let mut reader = csv::ReaderBuilder::new()
        .delimiter(delimiter)
        .has_headers(true)
        .flexible(true)
        .from_reader(text.as_bytes());

    let headers = reader
        .headers()
        .map_err(|e| CustomError::External(format!("Failed to read GUS CSV headers: {e}")))?
        .iter()
        .map(normalize_pl_text)
        .collect::<Vec<_>>();

    let presentation_idx = headers
        .iter()
        .position(|h| h.contains("sposob prezentacji") || h.contains("wyszczegolnienie"))
        .ok_or_else(|| {
            CustomError::External("GUS CSV is missing 'Sposób prezentacji' column".to_string())
        })?;
    let year_idx = headers
        .iter()
        .position(|h| h == "rok" || h.starts_with("rok "))
        .ok_or_else(|| CustomError::External("GUS CSV is missing 'Rok' column".to_string()))?;
    let month_idx = headers
        .iter()
        .position(|h| h == "miesiac" || h.starts_with("miesiac "))
        .ok_or_else(|| CustomError::External("GUS CSV is missing 'Miesiąc' column".to_string()))?;
    let value_idx = headers
        .iter()
        .position(|h| h == "wartosc" || h.starts_with("wartosc "))
        .ok_or_else(|| CustomError::External("GUS CSV is missing 'Wartość' column".to_string()))?;

    let hundred = Decimal::from(100);
    let mut by_period: BTreeMap<(i32, u32), Decimal> = BTreeMap::new();

    for row in reader.records() {
        let Ok(record) = row else {
            continue;
        };
        let presentation = normalize_pl_text(record.get(presentation_idx).unwrap_or(""));
        if !presentation.contains("analogiczny miesiac poprzedniego roku") {
            continue;
        }
        let Ok(year) = record.get(year_idx).unwrap_or("").trim().parse::<i32>() else {
            continue;
        };
        if year < min_year {
            continue;
        }
        let Ok(month) = record.get(month_idx).unwrap_or("").trim().parse::<u32>() else {
            continue;
        };
        if !(1..=12).contains(&month) {
            continue;
        }
        let Some(index_val) = parse_decimal_pl(record.get(value_idx).unwrap_or("")) else {
            continue;
        };
        // GUS expresses CPI y/y as an index where 100 = 0% change (e.g. 104.2 -> +4.2%).
        let yoy_pct = (index_val - hundred).normalize();
        by_period.insert((year, month), yoy_pct);
    }

    if by_period.is_empty() {
        return Err(CustomError::External(
            "No 'Analogiczny miesiąc poprzedniego roku = 100' CPI rows found in GUS CSV"
                .to_string(),
        ));
    }

    Ok(by_period
        .into_iter()
        .map(|((year, month), cpi_yoy_pct)| GusCpiEntry {
            year,
            month,
            cpi_yoy_pct,
        })
        .collect())
}

/// Extracts the newest CSV download URL from a `api.dane.gov.pl/1.4/resources` JSON payload.
pub fn extract_dane_gov_csv_url(json_body: &str) -> Option<String> {
    let parsed: Value = serde_json::from_str(json_body).ok()?;
    let items = parsed.get("data")?.as_array()?;
    for item in items {
        let attrs = item.get("attributes")?;
        for field in ["csv_file_url", "file_url", "link"] {
            if let Some(url) = attrs.get(field).and_then(Value::as_str) {
                let lower = url.to_lowercase();
                if lower.starts_with("https://") && lower.contains(".csv") {
                    return Some(url.to_string());
                }
            }
        }
    }
    None
}

/// Extracts the GUS monthly CPI `.csv` URL from the `stat.gov.pl` publication HTML.
pub fn extract_stat_gov_csv_url(html: &str) -> Option<String> {
    for token in html.split(['"', '\'']) {
        let trimmed = token.trim();
        let lower = trimmed.to_lowercase();
        if lower.contains("miesieczne_wskazniki_cen") && lower.ends_with(".csv") {
            if trimmed.starts_with("https://") || trimmed.starts_with("http://") {
                return Some(trimmed.to_string());
            }
            if trimmed.starts_with('/') {
                return Some(format!("https://stat.gov.pl{trimmed}"));
            }
        }
    }
    None
}

fn build_http_client() -> CustomResult<reqwest::Client> {
    reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .user_agent(USER_AGENT)
        .build()
        .map_err(|e| CustomError::External(format!("Failed to build HTTP client: {e}")))
}

/// Discovers the latest official GUS monthly CPI CSV URL using `api.dane.gov.pl`
/// with fallback to the `stat.gov.pl` HTML publication page.
pub async fn discover_gus_csv_url(client: &reqwest::Client) -> CustomResult<String> {
    if let Ok(resp) = client
        .get(DANE_GOV_SEARCH_URL)
        .header("Accept", "application/json")
        .send()
        .await
    {
        if resp.status().is_success() {
            if let Ok(body) = resp.text().await {
                if let Some(url) = extract_dane_gov_csv_url(&body) {
                    return Ok(url);
                }
            }
        }
    }

    let page_resp = client
        .get(STAT_GOV_PAGE_URL)
        .send()
        .await
        .map_err(|e| CustomError::External(format!("Failed to reach GUS stat.gov.pl: {e}")))?;
    if !page_resp.status().is_success() {
        return Err(CustomError::External(format!(
            "GUS stat.gov.pl returned HTTP {}",
            page_resp.status()
        )));
    }
    let html = page_resp
        .text()
        .await
        .map_err(|e| CustomError::External(format!("Failed to read GUS page body: {e}")))?;

    extract_stat_gov_csv_url(&html).ok_or_else(|| {
        CustomError::External(
            "Could not locate official GUS monthly CPI CSV link on dane.gov.pl or stat.gov.pl"
                .to_string(),
        )
    })
}

/// Downloads and parses the official GUS monthly CPI CSV (or a custom CSV URL).
pub async fn fetch_gus_cpi_entries(
    explicit_csv_url: Option<&str>,
    min_year: i32,
) -> CustomResult<(String, Vec<GusCpiEntry>)> {
    let client = build_http_client()?;
    let url = match explicit_csv_url.map(str::trim).filter(|s| !s.is_empty()) {
        Some(custom_url) => {
            if !custom_url.starts_with("https://") {
                return Err(CustomError::Validation(
                    "GUS CPI CSV URL must use https://".to_string(),
                ));
            }
            custom_url.to_string()
        }
        None => discover_gus_csv_url(&client).await?,
    };

    let response = client
        .get(&url)
        .send()
        .await
        .map_err(|e| CustomError::External(format!("Failed to download GUS CSV: {e}")))?;
    if !response.status().is_success() {
        return Err(CustomError::External(format!(
            "GUS CSV download returned HTTP {}",
            response.status()
        )));
    }
    let bytes = response
        .bytes()
        .await
        .map_err(|e| CustomError::External(format!("Failed to read GUS CSV bytes: {e}")))?;

    let entries = parse_gus_cpi_csv(&bytes, min_year)?;
    Ok((url, entries))
}

/// Persists fetched GUS CPI entries into `custom_cpi_rates`.
///
/// By default (`overwrite == false`), preserves any manually entered CPI rows
/// (where `source` is neither `"GUS (seed)"` nor `"GUS (auto)"`), while inserting
/// missing months and refreshing seeded/auto rows if GUS revised a value.
pub fn apply_gus_cpi_entries(
    conn: &Connection,
    source_url: String,
    entries: &[GusCpiEntry],
    overwrite: bool,
) -> CustomResult<GusCpiSyncResult> {
    let existing = list_cpi_rates(conn)?
        .into_iter()
        .map(|row| ((row.year, row.month), row))
        .collect::<BTreeMap<_, _>>();

    let mut inserted_count = 0usize;
    let mut updated_count = 0usize;
    let mut skipped_manual_count = 0usize;

    for entry in entries {
        let key = (entry.year, entry.month);
        if let Some(prev) = existing.get(&key) {
            let is_auto_managed = prev.source == GUS_SEED_SOURCE || prev.source == GUS_AUTO_SOURCE;
            if !overwrite && !is_auto_managed {
                skipped_manual_count += 1;
                continue;
            }
            if prev.cpi_yoy_pct == entry.cpi_yoy_pct && prev.source == GUS_AUTO_SOURCE {
                continue;
            }
            upsert_cpi_rate(
                conn,
                UpsertCpiRateInput {
                    year: entry.year,
                    month: entry.month,
                    cpi_yoy_pct: entry.cpi_yoy_pct,
                    source: GUS_AUTO_SOURCE.to_string(),
                },
            )?;
            updated_count += 1;
        } else {
            upsert_cpi_rate(
                conn,
                UpsertCpiRateInput {
                    year: entry.year,
                    month: entry.month,
                    cpi_yoy_pct: entry.cpi_yoy_pct,
                    source: GUS_AUTO_SOURCE.to_string(),
                },
            )?;
            inserted_count += 1;
        }
    }

    let latest_period = entries
        .iter()
        .max_by_key(|e| (e.year, e.month))
        .map(|e| format!("{:04}-{:02}", e.year, e.month));

    Ok(GusCpiSyncResult {
        source_url,
        parsed_count: entries.len(),
        inserted_count,
        updated_count,
        skipped_manual_count,
        latest_period,
    })
}

#[cfg(test)]
mod tests {
    use rust_decimal_macros::dec;

    use super::*;
    use crate::init_schema;

    #[test]
    fn parses_utf8_semicolon_gus_csv_and_filters_yoy() {
        let csv = "\u{feff}Nazwa zmiennej;Jednostka terytorialna;Sposób prezentacji;Rok;Miesiąc;Wartość;Flaga\n\
Wskaźnik cen;Polska;Poprzedni miesiąc = 100;2026;1;100,4;\n\
Wskaźnik cen;Polska;Analogiczny miesiąc poprzedniego roku = 100;2026;1;103,8;\n\
Wskaźnik cen;Polska;Analogiczny miesiąc poprzedniego roku = 100;2026;2;99,5;\n\
Wskaźnik cen;Polska;Analogiczny miesiąc poprzedniego roku = 100;2019;12;103,4;\n";

        let entries = parse_gus_cpi_csv(csv.as_bytes(), 2020).expect("parse gus csv");
        assert_eq!(entries.len(), 2);
        assert_eq!(
            entries[0],
            GusCpiEntry {
                year: 2026,
                month: 1,
                cpi_yoy_pct: dec!(3.8),
            }
        );
        assert_eq!(
            entries[1],
            GusCpiEntry {
                year: 2026,
                month: 2,
                cpi_yoy_pct: dec!(-0.5),
            }
        );
    }

    #[test]
    fn parses_windows_1250_gus_csv() {
        let utf8 = "Sposób prezentacji;Rok;Miesiąc;Wartość\n\
Analogiczny miesiąc poprzedniego roku = 100;2026;3;104,1\n";
        let (encoded, _, _) = WINDOWS_1250.encode(utf8);

        let entries = parse_gus_cpi_csv(&encoded, 2020).expect("parse cp1250 gus csv");
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].cpi_yoy_pct, dec!(4.1));
    }

    #[test]
    fn extracts_csv_urls_from_dane_gov_and_stat_gov() {
        let dane_json = r#"{
            "data": [{
                "attributes": {
                    "csv_file_url": "https://api.dane.gov.pl/media/resources/20260415/miesieczne_wskazniki.csv"
                }
            }]
        }"#;
        assert_eq!(
            extract_dane_gov_csv_url(dane_json).as_deref(),
            Some("https://api.dane.gov.pl/media/resources/20260415/miesieczne_wskazniki.csv")
        );

        let html = r#"<a href="https://publikacje.new.stat.gov.pl/sites/default/files/2026-04/miesieczne_wskazniki_cen_towarow_i_uslug_konsumpcyjnych_od_1982_roku.csv">CSV</a>"#;
        assert_eq!(
            extract_stat_gov_csv_url(html).as_deref(),
            Some("https://publikacje.new.stat.gov.pl/sites/default/files/2026-04/miesieczne_wskazniki_cen_towarow_i_uslug_konsumpcyjnych_od_1982_roku.csv")
        );
    }

    #[test]
    fn apply_gus_entries_preserves_manual_user_edits_by_default() {
        let conn = Connection::open_in_memory().expect("open memory db");
        init_schema(&conn).expect("init custom schema");

        upsert_cpi_rate(
            &conn,
            UpsertCpiRateInput {
                year: 2026,
                month: 4,
                cpi_yoy_pct: dec!(9.9),
                source: "Manual override".to_string(),
            },
        )
        .expect("insert manual cpi");

        let fetched = vec![
            GusCpiEntry {
                year: 2026,
                month: 4,
                cpi_yoy_pct: dec!(3.2),
            },
            GusCpiEntry {
                year: 2026,
                month: 5,
                cpi_yoy_pct: dec!(3.5),
            },
        ];

        let summary = apply_gus_cpi_entries(
            &conn,
            "https://stat.gov.pl/test.csv".to_string(),
            &fetched,
            false,
        )
        .expect("apply gus cpi");
        assert_eq!(summary.inserted_count, 1);
        assert_eq!(summary.skipped_manual_count, 1);
        assert_eq!(summary.latest_period.as_deref(), Some("2026-05"));

        let rates = list_cpi_rates(&conn).expect("list cpi");
        let apr = rates
            .iter()
            .find(|r| r.year == 2026 && r.month == 4)
            .expect("apr");
        assert_eq!(apr.cpi_yoy_pct, dec!(9.9));
        let may = rates
            .iter()
            .find(|r| r.year == 2026 && r.month == 5)
            .expect("may");
        assert_eq!(may.cpi_yoy_pct, dec!(3.5));
        assert_eq!(may.source, GUS_AUTO_SOURCE);
    }
}
