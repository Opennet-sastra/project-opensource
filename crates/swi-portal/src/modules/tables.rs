//! Small helpers shared by the academics page modules: locate a data table by its column
//! headers and read its body rows by column name.

use crate::parse::{self, Document};
use chrono::NaiveDate;
use swi_core::Raw;

/// A table located by its header row: the rows after the header and the column positions of the
/// requested headers.
pub(crate) struct HeaderTable {
    /// Body rows (every row after the header row), as normalised cell texts.
    pub rows: Vec<Vec<String>>,
    /// Header row, normalised.
    pub header: Vec<String>,
}

impl HeaderTable {
    /// Position of `name` in the header row (case-insensitive, whole cell).
    pub fn col(&self, name: &str) -> Option<usize> {
        parse::column_index(&self.header, name)
    }
}

/// The first table whose header row has every label in `headers`, split into header and body.
pub(crate) fn header_table(doc: &Document, headers: &[&str]) -> Option<HeaderTable> {
    let table = parse::find_table_with_headers(doc, headers)?;
    let rows = parse::table_rows(table);
    let at = parse::header_row_index(&rows, headers)?;
    let mut iter = rows.into_iter().skip(at);
    let header = iter.next()?;
    Some(HeaderTable {
        rows: iter.collect(),
        header,
    })
}

/// Cell `i` of `row`, or `""` when the row is shorter.
pub(crate) fn cell(row: &[String], i: usize) -> &str {
    row.get(i).map_or("", String::as_str)
}

/// Cell `i` as `Some(text)` unless blank or a placeholder.
pub(crate) fn opt_cell(row: &[String], i: Option<usize>) -> Option<String> {
    i.and_then(|i| parse::non_blank(cell(row, i)))
}

/// A mark cell: raw text kept, value `None` for `AB`, `Absent`, blank, `-` and other non-numbers
/// (absent is never 0).
pub(crate) fn raw_mark(text: &str) -> Raw<Option<f64>> {
    let raw = parse::normalize_text(text);
    let value = parse::parse_number(&raw);
    Raw::new(raw, value)
}

/// A non-blank number cell with its raw text.
pub(crate) fn raw_number(text: &str) -> Option<Raw<f64>> {
    let raw = parse::non_blank(text)?;
    parse::parse_number(&raw).map(|v| Raw::new(raw, v))
}

/// A non-blank small unsigned integer cell (semester, credits) with its raw text.
pub(crate) fn raw_u32(text: &str) -> Option<Raw<u32>> {
    let raw = parse::non_blank(text)?;
    parse::parse_int(&raw)
        .and_then(|v| u32::try_from(v).ok())
        .map(|v| Raw::new(raw, v))
}

/// A date cell with its raw text.
pub(crate) fn raw_date(text: &str) -> Option<Raw<NaiveDate>> {
    parse::raw_date(text)
}

/// A staff cell as the portal writes it, `C1234 - Surname, Initials`, split into
/// `(staff code, name)`. Without a recognisable code prefix the whole text is the name.
pub(crate) fn split_staff(text: &str) -> (Option<String>, Option<String>) {
    let t = parse::normalize_text(text);
    if let Some((code, name)) = t.split_once(" - ") {
        let code = code.trim();
        let is_code = !code.is_empty()
            && code.chars().all(|c| c.is_ascii_alphanumeric())
            && code.chars().any(|c| c.is_ascii_digit())
            && code.chars().any(|c| c.is_ascii_alphabetic());
        if is_code {
            return (Some(code.to_owned()), parse::non_blank(name));
        }
    }
    (None, parse::non_blank(&t))
}

/// Exam month/year as the portal writes it (`Nov / 2024`, `NOV-2024`) normalised to `NOV 2024`.
/// Unknown shapes are returned normalised but otherwise unchanged.
pub fn exam_session_label(text: &str) -> String {
    let t = parse::normalize_text(text);
    let parts: Vec<&str> = t
        .split(|c: char| c == '/' || c == '-' || c.is_whitespace())
        .filter(|p| !p.is_empty())
        .collect();
    match parts.as_slice() {
        [month, year] if year.len() == 4 && year.chars().all(|c| c.is_ascii_digit()) => {
            format!("{} {year}", month.to_ascii_uppercase())
        }
        _ => t,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exam_sessions_normalise() {
        assert_eq!(exam_session_label("\nNov / 2024"), "NOV 2024");
        assert_eq!(exam_session_label("MAY-2025"), "MAY 2025");
        assert_eq!(exam_session_label("odd text"), "odd text");
    }

    #[test]
    fn staff_cells_split() {
        assert_eq!(
            split_staff(" C9001 - Teacher, A B "),
            (Some("C9001".into()), Some("Teacher, A B".into()))
        );
        assert_eq!(split_staff("Teacher, A"), (None, Some("Teacher, A".into())));
        assert_eq!(
            split_staff("Asst Prof - III"),
            (None, Some("Asst Prof - III".into()))
        );
        assert_eq!(split_staff(""), (None, None));
    }

    #[test]
    fn marks_keep_raw_text() {
        assert_eq!(raw_mark(" 14.00 "), Raw::new("14.00", Some(14.0)));
        assert_eq!(raw_mark("Absent"), Raw::new("Absent", None));
        assert_eq!(raw_mark("AB"), Raw::new("AB", None));
        assert_eq!(raw_mark(""), Raw::new("", None));
    }
}
