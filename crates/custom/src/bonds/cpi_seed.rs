//! Pre-seeded historical GUS annual CPI (y/y, %) readings for Poland.
//!
//! Inserted with `INSERT OR IGNORE` during schema bootstrap so existing user
//! overrides are never overwritten.

use chrono::Utc;
use rusqlite::{params, Connection};

use crate::error::CustomResult;

/// Official GUS annual CPI y/y (%) readings (year, month, percent).
/// Users can edit or add newer monthly readings anytime via `/custom/bonds`.
const HISTORICAL_GUS_CPI: &[(i32, u32, &str)] = &[
    // 2021
    (2021, 1, "2.6"),
    (2021, 2, "2.4"),
    (2021, 3, "3.2"),
    (2021, 4, "4.3"),
    (2021, 5, "4.7"),
    (2021, 6, "4.4"),
    (2021, 7, "5.0"),
    (2021, 8, "5.5"),
    (2021, 9, "5.9"),
    (2021, 10, "6.8"),
    (2021, 11, "7.8"),
    (2021, 12, "8.6"),
    // 2022
    (2022, 1, "9.4"),
    (2022, 2, "8.5"),
    (2022, 3, "11.0"),
    (2022, 4, "12.4"),
    (2022, 5, "13.9"),
    (2022, 6, "15.5"),
    (2022, 7, "15.6"),
    (2022, 8, "16.1"),
    (2022, 9, "17.2"),
    (2022, 10, "17.9"),
    (2022, 11, "17.5"),
    (2022, 12, "16.6"),
    // 2023
    (2023, 1, "16.6"),
    (2023, 2, "18.4"),
    (2023, 3, "16.1"),
    (2023, 4, "14.7"),
    (2023, 5, "13.0"),
    (2023, 6, "11.5"),
    (2023, 7, "10.8"),
    (2023, 8, "10.1"),
    (2023, 9, "8.2"),
    (2023, 10, "6.6"),
    (2023, 11, "6.6"),
    (2023, 12, "6.2"),
    // 2024
    (2024, 1, "3.7"),
    (2024, 2, "2.8"),
    (2024, 3, "2.0"),
    (2024, 4, "2.4"),
    (2024, 5, "2.5"),
    (2024, 6, "2.6"),
    (2024, 7, "4.2"),
    (2024, 8, "4.3"),
    (2024, 9, "4.9"),
    (2024, 10, "5.0"),
    (2024, 11, "4.7"),
    (2024, 12, "4.7"),
    // 2025
    (2025, 1, "4.9"),
    (2025, 2, "4.9"),
    (2025, 3, "4.9"),
    (2025, 4, "4.3"),
    (2025, 5, "4.0"),
    (2025, 6, "4.1"),
    (2025, 7, "3.1"),
    (2025, 8, "2.9"),
    (2025, 9, "2.9"),
    (2025, 10, "2.8"),
    (2025, 11, "2.5"),
    (2025, 12, "2.4"),
    // 2026 (initial readings; update via UI as GUS publishes new months)
    (2026, 1, "2.2"),
    (2026, 2, "2.3"),
    (2026, 3, "2.4"),
];

pub fn seed_historical_cpi(conn: &Connection) -> CustomResult<()> {
    let now = Utc::now().to_rfc3339();
    let mut stmt = conn.prepare(
        "INSERT OR IGNORE INTO custom_cpi_rates (year, month, cpi_yoy_pct, source, updated_at)
         VALUES (?1, ?2, ?3, 'GUS (seed)', ?4)",
    )?;
    for &(year, month, rate) in HISTORICAL_GUS_CPI {
        stmt.execute(params![year, month, rate, now])?;
    }
    Ok(())
}
