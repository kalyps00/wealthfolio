//! Lightweight, pure-Rust `.xlsx` reader built on `zip` + `quick-xml` (already
//! in workspace `Cargo.lock`) for ARM64/musl compatibility with zero extra deps.

use std::collections::HashMap;
use std::io::{Cursor, Read};

use chrono::{Duration, NaiveDate, NaiveDateTime, NaiveTime};
use quick_xml::events::Event;
use quick_xml::{Reader, XmlVersion};
use zip::ZipArchive;

use crate::error::{CustomError, CustomResult};

#[derive(Debug, Clone)]
pub struct XlsxSheet {
    pub name: String,
    pub rows: Vec<Vec<String>>,
}

/// Reads all worksheets from an `.xlsx` workbook in memory.
pub fn read_xlsx_sheets(bytes: &[u8]) -> CustomResult<Vec<XlsxSheet>> {
    let cursor = Cursor::new(bytes);
    let mut archive = ZipArchive::new(cursor)
        .map_err(|e| CustomError::Validation(format!("Invalid XLSX archive: {e}")))?;

    let shared_strings = read_optional_entry(&mut archive, "xl/sharedStrings.xml")?
        .map(|xml| parse_shared_strings(&xml))
        .transpose()?
        .unwrap_or_default();

    let rels = read_optional_entry(&mut archive, "xl/_rels/workbook.xml.rels")?
        .map(|xml| parse_relationships(&xml))
        .transpose()?
        .unwrap_or_default();

    let workbook_xml = read_optional_entry(&mut archive, "xl/workbook.xml")?.ok_or_else(|| {
        CustomError::Validation("XLSX archive is missing xl/workbook.xml".to_string())
    })?;
    let sheet_entries = parse_workbook_sheets(&workbook_xml)?;

    let mut sheets = Vec::with_capacity(sheet_entries.len());
    for (idx, (name, rel_id)) in sheet_entries.into_iter().enumerate() {
        let target = rels
            .get(&rel_id)
            .cloned()
            .unwrap_or_else(|| format!("worksheets/sheet{}.xml", idx + 1));
        let path = normalize_xl_path(&target);
        if let Some(sheet_xml) = read_optional_entry(&mut archive, &path)? {
            let rows = parse_worksheet_rows(&sheet_xml, &shared_strings)?;
            sheets.push(XlsxSheet { name, rows });
        }
    }

    Ok(sheets)
}

/// Converts an Excel serial date number (e.g. `45782.5`) to `NaiveDateTime`.
pub fn excel_serial_to_datetime(serial: f64) -> Option<NaiveDateTime> {
    if !serial.is_finite() || serial < 1.0 || serial > 2_958_465.0 {
        return None;
    }
    let epoch = NaiveDate::from_ymd_opt(1899, 12, 30)?;
    let whole_days = serial.floor() as i64;
    let frac_day = serial - (whole_days as f64);
    let seconds = (frac_day * 86_400.0).round() as i64;
    let date = epoch + Duration::days(whole_days);
    let dt = NaiveDateTime::new(date, NaiveTime::MIN) + Duration::seconds(seconds);
    Some(dt)
}

fn read_optional_entry(
    archive: &mut ZipArchive<Cursor<&[u8]>>,
    path: &str,
) -> CustomResult<Option<String>> {
    let mut file = match archive.by_name(path) {
        Ok(f) => f,
        Err(zip::result::ZipError::FileNotFound) => return Ok(None),
        Err(e) => {
            return Err(CustomError::Validation(format!(
                "Failed reading XLSX entry {path}: {e}"
            )))
        }
    };
    let mut contents = String::new();
    file.read_to_string(&mut contents)
        .map_err(|e| CustomError::Validation(format!("Invalid UTF-8 in XLSX entry {path}: {e}")))?;
    Ok(Some(contents))
}

fn normalize_xl_path(target: &str) -> String {
    let trimmed = target.trim_start_matches('/');
    if trimmed.starts_with("xl/") {
        trimmed.to_string()
    } else {
        format!("xl/{trimmed}")
    }
}

fn resolve_xml_entity(e: &quick_xml::events::BytesRef<'_>) -> Option<String> {
    if let Ok(Some(ch)) = e.resolve_char_ref() {
        return Some(ch.to_string());
    }
    match e.as_ref() {
        "amp" => Some("&".to_string()),
        "lt" => Some("<".to_string()),
        "gt" => Some(">".to_string()),
        "quot" => Some("\"".to_string()),
        "apos" => Some("'".to_string()),
        _ => None,
    }
}

fn parse_shared_strings(xml: &str) -> CustomResult<Vec<String>> {
    let mut reader = Reader::from_str(xml);
    let mut strings = Vec::new();
    let mut in_si = false;
    let mut in_t = false;
    let mut current = String::new();

    loop {
        match reader.read_event() {
            Ok(Event::Start(ref e)) => match e.local_name().as_ref() {
                "si" => {
                    in_si = true;
                    current.clear();
                }
                "t" if in_si => in_t = true,
                _ => {}
            },
            Ok(Event::End(ref e)) => match e.local_name().as_ref() {
                "t" => in_t = false,
                "si" => {
                    in_si = false;
                    strings.push(std::mem::take(&mut current));
                }
                _ => {}
            },
            Ok(Event::Text(e)) if in_si && in_t => {
                current.push_str(e.as_ref());
            }
            Ok(Event::GeneralRef(e)) if in_si && in_t => {
                if let Some(resolved) = resolve_xml_entity(&e) {
                    current.push_str(&resolved);
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => {
                return Err(CustomError::Validation(format!(
                    "Failed parsing sharedStrings.xml: {e}"
                )))
            }
            _ => {}
        }
    }

    Ok(strings)
}

fn parse_relationships(xml: &str) -> CustomResult<HashMap<String, String>> {
    let mut reader = Reader::from_str(xml);
    let mut map = HashMap::new();

    loop {
        match reader.read_event() {
            Ok(Event::Empty(ref e) | Event::Start(ref e))
                if e.local_name().as_ref() == "Relationship" =>
            {
                let mut id = None;
                let mut target = None;
                for attr in e.attributes().flatten() {
                    let key = attr.key.local_name();
                    let val = attr
                        .normalized_value(XmlVersion::default())
                        .ok()
                        .map(|v| v.into_owned());
                    if key.as_ref() == "Id" {
                        id = val;
                    } else if key.as_ref() == "Target" {
                        target = val;
                    }
                }
                if let (Some(k), Some(v)) = (id, target) {
                    map.insert(k, v);
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => {
                return Err(CustomError::Validation(format!(
                    "Failed parsing workbook.xml.rels: {e}"
                )))
            }
            _ => {}
        }
    }

    Ok(map)
}

fn parse_workbook_sheets(xml: &str) -> CustomResult<Vec<(String, String)>> {
    let mut reader = Reader::from_str(xml);
    let mut sheets = Vec::new();

    loop {
        match reader.read_event() {
            Ok(Event::Empty(ref e) | Event::Start(ref e)) if e.local_name().as_ref() == "sheet" => {
                let mut name = None;
                let mut rel_id = None;
                for attr in e.attributes().flatten() {
                    let key = attr.key.local_name();
                    let val = attr
                        .normalized_value(XmlVersion::default())
                        .ok()
                        .map(|v| v.into_owned());
                    if key.as_ref() == "name" {
                        name = val;
                    } else if key.as_ref() == "id" {
                        rel_id = val;
                    }
                }
                if let (Some(n), Some(r)) = (name, rel_id) {
                    sheets.push((n, r));
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => {
                return Err(CustomError::Validation(format!(
                    "Failed parsing workbook.xml: {e}"
                )))
            }
            _ => {}
        }
    }

    Ok(sheets)
}

fn col_ref_to_index(cell_ref: &str) -> Option<usize> {
    let mut col = 0_usize;
    let mut saw_letter = false;
    for ch in cell_ref.bytes() {
        if ch.is_ascii_alphabetic() {
            saw_letter = true;
            col = col * 26 + ((ch.to_ascii_uppercase() - b'A') as usize + 1);
        } else {
            break;
        }
    }
    if saw_letter {
        Some(col - 1)
    } else {
        None
    }
}

fn parse_worksheet_rows(xml: &str, shared_strings: &[String]) -> CustomResult<Vec<Vec<String>>> {
    let mut reader = Reader::from_str(xml);
    let mut rows = Vec::new();
    let mut current_row: Vec<String> = Vec::new();
    let mut in_row = false;
    let mut in_v = false;
    let mut in_inline_t = false;
    let mut cell_type = String::new();
    let mut cell_col: Option<usize> = None;
    let mut cell_buf = String::new();

    loop {
        match reader.read_event() {
            Ok(Event::Start(ref e)) => match e.local_name().as_ref() {
                "row" => {
                    in_row = true;
                    current_row.clear();
                }
                "c" if in_row => {
                    cell_type.clear();
                    cell_col = None;
                    cell_buf.clear();
                    for attr in e.attributes().flatten() {
                        let key = attr.key.local_name();
                        if key.as_ref() == "t" {
                            if let Ok(v) = attr.normalized_value(XmlVersion::default()) {
                                cell_type = v.into_owned();
                            }
                        } else if key.as_ref() == "r" {
                            if let Ok(v) = attr.normalized_value(XmlVersion::default()) {
                                cell_col = col_ref_to_index(&v);
                            }
                        }
                    }
                }
                "v" if in_row => in_v = true,
                "t" if in_row && cell_type == "inlineStr" => in_inline_t = true,
                _ => {}
            },
            Ok(Event::End(ref e)) => match e.local_name().as_ref() {
                "v" => in_v = false,
                "t" => in_inline_t = false,
                "c" if in_row => {
                    let value = if cell_type == "s" {
                        cell_buf
                            .trim()
                            .parse::<usize>()
                            .ok()
                            .and_then(|i| shared_strings.get(i).cloned())
                            .unwrap_or_default()
                    } else {
                        cell_buf.clone()
                    };

                    let col_idx = cell_col.unwrap_or(current_row.len());
                    if current_row.len() <= col_idx {
                        current_row.resize(col_idx + 1, String::new());
                    }
                    current_row[col_idx] = value;
                }
                "row" if in_row => {
                    in_row = false;
                    if current_row.iter().any(|c| !c.trim().is_empty()) {
                        rows.push(std::mem::take(&mut current_row));
                    }
                }
                _ => {}
            },
            Ok(Event::Text(e)) if in_row && (in_v || in_inline_t) => {
                cell_buf.push_str(e.as_ref());
            }
            Ok(Event::GeneralRef(e)) if in_row && (in_v || in_inline_t) => {
                if let Some(resolved) = resolve_xml_entity(&e) {
                    cell_buf.push_str(&resolved);
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => {
                return Err(CustomError::Validation(format!(
                    "Failed parsing worksheet XML: {e}"
                )))
            }
            _ => {}
        }
    }

    Ok(rows)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    pub(crate) fn build_test_xlsx(sheet_name: &str, rows: &[Vec<&str>]) -> Vec<u8> {
        let mut buf = Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut buf);
            let opts = SimpleFileOptions::default();

            zip.start_file("xl/workbook.xml", opts).expect("workbook");
            write!(
                zip,
                r#"<?xml version="1.0"?><workbook><sheets><sheet name="{sheet_name}" r:id="rId1"/></sheets></workbook>"#
            )
            .expect("write workbook");

            zip.start_file("xl/_rels/workbook.xml.rels", opts)
                .expect("rels");
            write!(
                zip,
                r#"<?xml version="1.0"?><Relationships><Relationship Id="rId1" Target="worksheets/sheet1.xml"/></Relationships>"#
            )
            .expect("write rels");

            zip.start_file("xl/worksheets/sheet1.xml", opts)
                .expect("sheet1");
            write!(zip, r#"<?xml version="1.0"?><worksheet><sheetData>"#).expect("head");
            for (r_idx, row) in rows.iter().enumerate() {
                write!(zip, r#"<row r="{}">"#, r_idx + 1).expect("row");
                for (c_idx, cell) in row.iter().enumerate() {
                    let col = ((b'A' + c_idx as u8) as char).to_string();
                    write!(
                        zip,
                        r#"<c r="{col}{}" t="inlineStr"><is><t>{cell}</t></is></c>"#,
                        r_idx + 1
                    )
                    .expect("cell");
                }
                write!(zip, "</row>").expect("end row");
            }
            write!(zip, "</sheetData></worksheet>").expect("tail");
            zip.finish().expect("finish zip");
        }
        buf.into_inner()
    }

    #[test]
    fn reads_inline_strings_and_serial_dates() {
        let bytes = build_test_xlsx(
            "CASH OPERATION HISTORY",
            &[
                vec!["ID", "Type", "Time", "Symbol", "Comment", "Amount"],
                vec![
                    "101",
                    "Stock purchase",
                    "2025-05-10 10:00:00",
                    "AAPL.US",
                    "OPEN BUY 2 @ 200.00",
                    "-400.00",
                ],
            ],
        );
        let sheets = read_xlsx_sheets(&bytes).expect("parse xlsx");
        assert_eq!(sheets.len(), 1);
        assert_eq!(sheets[0].name, "CASH OPERATION HISTORY");
        assert_eq!(sheets[0].rows.len(), 2);
        assert_eq!(sheets[0].rows[1][3], "AAPL.US");

        let dt = excel_serial_to_datetime(45787.5).expect("serial date");
        assert_eq!(
            dt.format("%Y-%m-%d %H:%M:%S").to_string(),
            "2025-05-10 12:00:00"
        );
    }
}
