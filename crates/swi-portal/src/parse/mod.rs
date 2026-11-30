//! Helpers shared by page parsers: text normalisation, tables, numbers, dates.
//!
//! The portal is old server-rendered HTML full of `&nbsp;`, stray whitespace and mixed date
//! formats. Parsers go through these helpers so quirks are handled in one place.

use chrono::NaiveDate;
use html_scraper::{ElementRef, Html, Selector};

/// Normalise portal text: non-breaking spaces become spaces, runs of whitespace collapse to one
/// space, ends are trimmed.
pub fn clean(text: &str) -> String {
    text.replace(['\u{a0}', '\u{200b}'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Cleaned text content of an element.
pub fn text_of(element: ElementRef<'_>) -> String {
    clean(&element.text().collect::<String>())
}

/// Compile a CSS selector that is known at compile time.
///
/// # Panics
/// Panics on an invalid selector, which is a programming error.
pub fn selector(css: &str) -> Selector {
    Selector::parse(css).unwrap_or_else(|_| panic!("invalid selector `{css}`"))
}

/// Cleaned text of the first element matching `css`, if any.
pub fn first_text(doc: &Html, css: &str) -> Option<String> {
    doc.select(&selector(css)).next().map(text_of)
}

/// Rows of a table as cleaned cell texts (`th` and `td`), skipping rows with no cells.
pub fn table_rows(table: ElementRef<'_>) -> Vec<Vec<String>> {
    let (row, cell) = (selector("tr"), selector("th, td"));
    table
        .select(&row)
        .map(|r| r.select(&cell).map(text_of).collect::<Vec<_>>())
        .filter(|cells| !cells.is_empty())
        .collect()
}

/// Parse a decimal number such as `8.6813` or `86`; commas are ignored.
pub fn parse_number(text: &str) -> Option<f64> {
    clean(text)
        .replace(',', "")
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
}

/// Parse a Roman numeral from I to XX (semester numbers).
pub fn parse_roman(text: &str) -> Option<u8> {
    let mut total: u8 = 0;
    let mut prev: u8 = 0;
    let upper = text.trim().to_ascii_uppercase();
    if upper.is_empty() {
        return None;
    }
    for ch in upper.chars().rev() {
        let value = match ch {
            'I' => 1,
            'V' => 5,
            'X' => 10,
            _ => return None,
        };
        if value < prev {
            total = total.checked_sub(value)?;
        } else {
            total = total.checked_add(value)?;
            prev = value;
        }
    }
    (1..=20).contains(&total).then_some(total)
}

/// Parse the date formats the portal uses: `dd-mm-yyyy`, `dd/mm/yyyy`, `dd-Mon-yyyy`,
/// `dd Mon yyyy` and ISO `yyyy-mm-dd`.
pub fn parse_date(text: &str) -> Option<NaiveDate> {
    let text = clean(text);
    ["%d-%m-%Y", "%d/%m/%Y", "%d-%b-%Y", "%d %b %Y", "%Y-%m-%d"]
        .iter()
        .find_map(|fmt| NaiveDate::parse_from_str(&text, fmt).ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_handles_nbsp_and_runs() {
        assert_eq!(
            clean("  Register\u{a0}No.\u{a0}  123 \n "),
            "Register No. 123"
        );
        assert_eq!(clean("\u{a0}"), "");
    }

    #[test]
    fn table_rows_skip_empty_rows() {
        let doc = Html::parse_fragment(
            "<table><tr><th>A</th><th>B</th></tr><tr></tr><tr><td>1&nbsp;</td><td> 2 </td></tr></table>",
        );
        let table = doc.select(&selector("table")).next().unwrap();
        assert_eq!(table_rows(table), vec![vec!["A", "B"], vec!["1", "2"]]);
    }

    #[test]
    fn numbers() {
        assert_eq!(parse_number("8.6813"), Some(8.6813));
        assert_eq!(parse_number(" 1,250 "), Some(1250.0));
        assert_eq!(parse_number("-"), None);
        assert_eq!(parse_number("NaN"), None);
    }

    #[test]
    fn roman_numerals() {
        assert_eq!(parse_roman("V"), Some(5));
        assert_eq!(parse_roman("viii"), Some(8));
        assert_eq!(parse_roman("IV"), Some(4));
        assert_eq!(parse_roman("XII"), Some(12));
        assert_eq!(parse_roman(""), None);
        assert_eq!(parse_roman("Q"), None);
    }

    #[test]
    fn dates() {
        let d = NaiveDate::from_ymd_opt(2026, 3, 7);
        assert_eq!(parse_date("07-03-2026"), d);
        assert_eq!(parse_date("07/03/2026"), d);
        assert_eq!(parse_date("07-Mar-2026"), d);
        assert_eq!(parse_date("2026-03-07"), d);
        assert_eq!(parse_date("soon"), None);
    }
}
