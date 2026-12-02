//! Small helpers: SQL text encodings, the base-code rule and content hashing.

use std::fmt::Write as _;

use chrono::{NaiveDate, NaiveTime};
use rusqlite::{Connection, Params, Row};
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::error::{Error, Result};

/// Current time as unix seconds (UTC).
pub(crate) fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

pub(crate) fn date_sql(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}

pub(crate) fn time_sql(t: NaiveTime) -> String {
    t.format("%H:%M").to_string()
}

pub(crate) fn opt_date_sql(d: Option<NaiveDate>) -> Option<String> {
    d.map(date_sql)
}

pub(crate) fn opt_time_sql(t: Option<NaiveTime>) -> Option<String> {
    t.map(time_sql)
}

fn conversion_error(idx: usize, what: &str, value: &str) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(
        idx,
        rusqlite::types::Type::Text,
        Box::new(Error::Corrupt(format!("{what} {value:?}"))),
    )
}

/// Read a `YYYY-MM-DD` column inside a row-mapping closure.
pub(crate) fn col_date(row: &Row<'_>, idx: usize) -> rusqlite::Result<NaiveDate> {
    let s: String = row.get(idx)?;
    NaiveDate::parse_from_str(&s, "%Y-%m-%d").map_err(|_| conversion_error(idx, "date", &s))
}

pub(crate) fn col_opt_date(row: &Row<'_>, idx: usize) -> rusqlite::Result<Option<NaiveDate>> {
    let s: Option<String> = row.get(idx)?;
    s.map(|s| {
        NaiveDate::parse_from_str(&s, "%Y-%m-%d").map_err(|_| conversion_error(idx, "date", &s))
    })
    .transpose()
}

/// Read an `HH:MM` column inside a row-mapping closure.
pub(crate) fn col_time(row: &Row<'_>, idx: usize) -> rusqlite::Result<NaiveTime> {
    let s: String = row.get(idx)?;
    NaiveTime::parse_from_str(&s, "%H:%M").map_err(|_| conversion_error(idx, "time", &s))
}

pub(crate) fn col_opt_time(row: &Row<'_>, idx: usize) -> rusqlite::Result<Option<NaiveTime>> {
    let s: Option<String> = row.get(idx)?;
    s.map(|s| NaiveTime::parse_from_str(&s, "%H:%M").map_err(|_| conversion_error(idx, "time", &s)))
        .transpose()
}

/// Run a query and collect every mapped row.
pub(crate) fn query_vec<T, P, F>(conn: &Connection, sql: &str, params: P, f: F) -> Result<Vec<T>>
where
    P: Params,
    F: FnMut(&Row<'_>) -> rusqlite::Result<T>,
{
    let mut stmt = conn.prepare_cached(sql)?;
    let rows = stmt.query_map(params, f)?;
    Ok(rows.collect::<rusqlite::Result<Vec<T>>>()?)
}

/// `u64` → SQLite INTEGER (rusqlite's `u64` support is feature-gated).
pub(crate) fn u64_sql(v: u64) -> Result<i64> {
    i64::try_from(v).map_err(|_| Error::Corrupt(format!("{v} does not fit in INTEGER")))
}

/// Format paise as rupees for change summaries: `₹1234.50`, `₹1200`.
pub(crate) fn rupees(paise: i64) -> String {
    let (r, p) = (paise / 100, (paise % 100).abs());
    if p == 0 {
        format!("₹{r}")
    } else {
        format!("₹{r}.{p:02}")
    }
}

/// Derive the catalogue `base_code` from an exact portal course code.
///
/// Rule: trim, uppercase, drop all whitespace, drop a `-section` suffix
/// (everything from the first `-`), then strip a trailing revision suffix
/// `R<digits>` when the `R` follows a digit.
///
/// `CSE307R01` → `CSE307`, `cse 307r1` → `CSE307`, `MAT101-A` → `MAT101`,
/// `HSR` → `HSR` (no digit before the `R`), `CSE307` → `CSE307`.
pub fn base_code(code: &str) -> String {
    let mut s: String = code
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .to_ascii_uppercase();
    if let Some(i) = s.find('-') {
        s.truncate(i);
    }
    let bytes = s.as_bytes();
    let digits = bytes
        .iter()
        .rev()
        .take_while(|b| b.is_ascii_digit())
        .count();
    if digits > 0 && bytes.len() >= digits + 2 {
        let r = bytes.len() - digits - 1;
        if bytes[r] == b'R' && bytes[r - 1].is_ascii_digit() {
            s.truncate(r);
        }
    }
    s
}

/// Hash of the canonical JSON form of `value` (object keys sorted, no
/// whitespace), as lowercase hex SHA-256.
///
/// Canonicalisation makes the hash independent of map iteration order and of
/// `serde_json`'s `preserve_order` feature.
pub fn content_hash<T: Serialize + ?Sized>(value: &T) -> Result<String> {
    let v = serde_json::to_value(value)?;
    let mut out = String::new();
    write_canonical(&v, &mut out)?;
    let digest = Sha256::digest(out.as_bytes());
    let mut hex = String::with_capacity(64);
    for b in digest {
        let _ = write!(hex, "{b:02x}");
    }
    Ok(hex)
}

fn write_canonical(v: &serde_json::Value, out: &mut String) -> Result<()> {
    use serde_json::Value;
    match v {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            out.push('{');
            for (i, k) in keys.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&serde_json::to_string(k)?);
                out.push(':');
                write_canonical(&map[k], out)?;
            }
            out.push('}');
        }
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_canonical(item, out)?;
            }
            out.push(']');
        }
        other => out.push_str(&serde_json::to_string(other)?),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_code_rule() {
        assert_eq!(base_code("CSE307R01"), "CSE307");
        assert_eq!(base_code(" cse 307r1 "), "CSE307");
        assert_eq!(base_code("MAT101-A"), "MAT101");
        assert_eq!(base_code("CSE307"), "CSE307");
        assert_eq!(base_code("HSR"), "HSR");
        assert_eq!(base_code("R01"), "R01");
    }

    #[test]
    fn hash_ignores_key_order() {
        let a: serde_json::Value =
            serde_json::from_str(r#"{"b":1,"a":[1,{"y":2,"x":3}]}"#).unwrap();
        let b: serde_json::Value =
            serde_json::from_str(r#"{"a":[1,{"x":3,"y":2}],"b":1}"#).unwrap();
        assert_eq!(content_hash(&a).unwrap(), content_hash(&b).unwrap());
        assert_ne!(content_hash(&a).unwrap(), content_hash(&1).unwrap());
    }
}
