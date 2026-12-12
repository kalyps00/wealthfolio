//! SQLite persistence for `custom_import_batches` and `custom_imported_rows`
//! providing deterministic idempotency across overlapping statement uploads.

use std::collections::HashSet;
use std::str::FromStr;

use chrono::Utc;
use rusqlite::{params, Connection};
use uuid::Uuid;

use super::models::{ImportBatchRecord, ImportSource};
use crate::error::CustomResult;

pub struct RecordImportBatchInput {
    pub source: ImportSource,
    pub filename: String,
    pub account_id: String,
    pub currency: String,
    pub total_rows: usize,
    pub imported_fingerprints: Vec<String>,
    pub duplicate_count: usize,
    pub warning_count: usize,
}

/// Returns all fingerprints already imported for `account_id`.
pub fn filter_existing_fingerprints(
    conn: &Connection,
    account_id: &str,
) -> CustomResult<HashSet<String>> {
    let mut stmt =
        conn.prepare("SELECT fingerprint FROM custom_imported_rows WHERE account_id = ?1")?;
    let rows = stmt.query_map(params![account_id], |row| row.get::<_, String>(0))?;
    let mut set = HashSet::new();
    for r in rows {
        set.insert(r?);
    }
    Ok(set)
}

pub fn record_import_batch(
    conn: &Connection,
    input: RecordImportBatchInput,
) -> CustomResult<ImportBatchRecord> {
    let batch_id = Uuid::now_v7().to_string();
    let now = Utc::now().to_rfc3339();
    let imported_count = input.imported_fingerprints.len();

    conn.execute(
        "INSERT INTO custom_import_batches (
            id, source, filename, account_id, currency,
            total_rows, imported_count, duplicate_count, warning_count, created_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            batch_id,
            input.source.as_str(),
            input.filename,
            input.account_id,
            input.currency,
            input.total_rows as i64,
            imported_count as i64,
            input.duplicate_count as i64,
            input.warning_count as i64,
            now,
        ],
    )?;

    let mut row_stmt = conn.prepare(
        "INSERT OR IGNORE INTO custom_imported_rows (
            fingerprint, batch_id, account_id, source, created_at
         ) VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;
    for fp in &input.imported_fingerprints {
        row_stmt.execute(params![
            fp,
            batch_id,
            input.account_id,
            input.source.as_str(),
            now,
        ])?;
    }

    Ok(ImportBatchRecord {
        id: batch_id,
        source: input.source,
        filename: input.filename,
        account_id: input.account_id,
        currency: input.currency,
        total_rows: input.total_rows,
        imported_count,
        duplicate_count: input.duplicate_count,
        warning_count: input.warning_count,
        created_at: now,
    })
}

pub fn list_import_batches(
    conn: &Connection,
    limit: usize,
) -> CustomResult<Vec<ImportBatchRecord>> {
    let mut stmt = conn.prepare(
        "SELECT id, source, filename, account_id, currency,
                total_rows, imported_count, duplicate_count, warning_count, created_at
         FROM custom_import_batches
         ORDER BY created_at DESC
         LIMIT ?1",
    )?;
    let rows = stmt.query_map(params![limit as i64], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, String>(4)?,
            row.get::<_, i64>(5)?,
            row.get::<_, i64>(6)?,
            row.get::<_, i64>(7)?,
            row.get::<_, i64>(8)?,
            row.get::<_, String>(9)?,
        ))
    })?;

    let mut out = Vec::new();
    for r in rows {
        let (id, src, filename, account_id, currency, total, imported, dup, warn, created_at) = r?;
        out.push(ImportBatchRecord {
            id,
            source: ImportSource::from_str(&src)?,
            filename,
            account_id,
            currency,
            total_rows: total.max(0) as usize,
            imported_count: imported.max(0) as usize,
            duplicate_count: dup.max(0) as usize,
            warning_count: warn.max(0) as usize,
            created_at,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::init_schema;
    use crate::importers::{parse_statement, ImportRowStatus};

    #[test]
    fn reimporting_same_csv_marks_all_rows_as_duplicates() {
        let conn = Connection::open_in_memory().expect("in-memory sqlite");
        init_schema(&conn).expect("init schema");

        let csv_bytes = concat!(
            "ID;Type;Time;Symbol;Comment;Amount\n",
            "10;Deposit;2025-04-01 09:00:00;;Funding;1000.00\n",
            "11;Stock purchase;2025-04-02 10:00:00;CDR.PL;OPEN BUY 5 @ 150.00;-750.00\n"
        )
        .as_bytes();

        // First preview: 2 ready, 0 duplicates
        let existing_1 = filter_existing_fingerprints(&conn, "acc-1").expect("existing");
        let preview_1 = parse_statement(
            csv_bytes,
            "xtb_april.csv",
            "acc-1",
            None,
            Some("PLN"),
            &existing_1,
        )
        .expect("first preview");
        assert_eq!(preview_1.ready_count, 2);
        assert_eq!(preview_1.duplicate_count, 0);

        // Commit batch
        let fps: Vec<String> = preview_1
            .rows
            .iter()
            .map(|r| r.fingerprint.clone())
            .collect();
        let batch = record_import_batch(
            &conn,
            RecordImportBatchInput {
                source: preview_1.source,
                filename: preview_1.filename.clone(),
                account_id: "acc-1".to_string(),
                currency: preview_1.detected_currency.clone(),
                total_rows: preview_1.total_rows,
                imported_fingerprints: fps,
                duplicate_count: 0,
                warning_count: 0,
            },
        )
        .expect("record batch");
        assert_eq!(batch.imported_count, 2);

        // Second preview of same file: 0 ready, 2 duplicates
        let existing_2 = filter_existing_fingerprints(&conn, "acc-1").expect("existing 2");
        let preview_2 = parse_statement(
            csv_bytes,
            "xtb_april.csv",
            "acc-1",
            None,
            Some("PLN"),
            &existing_2,
        )
        .expect("second preview");
        assert_eq!(preview_2.ready_count, 0);
        assert_eq!(preview_2.duplicate_count, 2);
        assert!(preview_2
            .rows
            .iter()
            .all(|r| r.status == ImportRowStatus::Duplicate && !r.selected));

        let history = list_import_batches(&conn, 10).expect("batches");
        assert_eq!(history.len(), 1);
    }
}
