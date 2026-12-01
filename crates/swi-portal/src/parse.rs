//! Pure helpers shared by every page module: HTML tables, text normalisation, and parsing of
//! dates, times, numbers, percentages, money and course codes.
//!
//! Nothing here does I/O. Helpers return `Option` for values (a blank or `-` cell is `None`,
//! not an error); page modules decide whether a missing value is a [`Parse`] error.
//!
//! [`Parse`]: swi_core::Error::Parse

use chrono::{Datelike, NaiveDate, NaiveTime};
use html_scraper::{ElementRef, Html, Selector};
use swi_core::Raw;

pub use html_scraper::{ElementRef as Element, Html as Document};

// ── documents and selectors ──────────────────────────────────────────────────

/// Parse a whole HTML page. Never fails: broken markup is repaired the way browsers do.
pub fn document(html: &str) -> Html {
    Html::parse_document(html)
}

/// Compile a CSS selector.
///
/// # Panics
///
/// On invalid CSS. Selectors are string literals in page modules, so this is a programmer
/// error caught by the module's unit tests.
pub fn selector(css: &str) -> Selector {
    Selector::parse(css).unwrap_or_else(|e| panic!("invalid CSS selector {css:?}: {e}"))
}

/// All elements matching `css` in document order.
pub fn select_all<'a>(doc: &'a Html, css: &str) -> Vec<ElementRef<'a>> {
    doc.select(&selector(css)).collect()
}

/// First element matching `css`.
pub fn select_first<'a>(doc: &'a Html, css: &str) -> Option<ElementRef<'a>> {
    doc.select(&selector(css)).next()
}

/// First element matching `css` inside `parent`.
pub fn select_in<'a>(parent: ElementRef<'a>, css: &str) -> Option<ElementRef<'a>> {
    parent.select(&selector(css)).next()
}

/// Normalised text content of an element (see [`normalize_text`]).
pub fn element_text(element: ElementRef<'_>) -> String {
    normalize_text(&element.text().collect::<String>())
}

// ── text ─────────────────────────────────────────────────────────────────────

/// Clean up text taken from a cell or label.
///
/// * `&nbsp;` (literal entity or the decoded U+00A0), zero-width spaces and other Unicode
///   whitespace become plain spaces;
/// * runs of whitespace (including newlines and tabs) collapse to one space;
/// * the result is trimmed.
pub fn normalize_text(text: &str) -> String {
    let replaced = text
        .replace("&nbsp;", " ")
        .replace("&#160;", " ")
        .replace(['\u{a0}', '\u{200b}', '\u{feff}'], " ");
    replaced.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// [`normalize_text`], then `None` if the result is blank or a placeholder such as `-`, `--`,
/// `NA`, `N/A` or `nil`.
pub fn non_blank(text: &str) -> Option<String> {
    let t = normalize_text(text);
    let placeholder = t.is_empty()
        || t.chars().all(|c| c == '-')
        || ["na", "n/a", "nil", "null"].contains(&t.to_ascii_lowercase().as_str());
    (!placeholder).then_some(t)
}

/// Text after the first `label` (case-insensitive), up to the end of the string, with a leading
/// `:` removed. Useful for "Label : value" cells. Returns `None` when the label is absent or the
/// value is blank.
pub fn value_after_label(text: &str, label: &str) -> Option<String> {
    let text = normalize_text(text);
    let start = text
        .to_ascii_lowercase()
        .find(&label.to_ascii_lowercase())?
        + label.len();
    non_blank(text[start..].trim_start().trim_start_matches(':'))
}

// ── tables ───────────────────────────────────────────────────────────────────

/// One table cell: normalised text plus its `colspan` (1 when absent).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cell {
    /// Normalised text.
    pub text: String,
    /// `colspan` attribute, at least 1.
    pub colspan: usize,
    /// True for `<th>`.
    pub header: bool,
}

/// Rows of `table`, each a list of cells. Rows of nested tables are **not** included (a nested
/// table is reached by selecting it separately). Rows inside `thead`/`tbody`/`tfoot` are.
pub fn table_cells(table: ElementRef<'_>) -> Vec<Vec<Cell>> {
    let mut rows = Vec::new();
    collect_rows(table, &mut rows);
    rows
}

fn collect_rows(parent: ElementRef<'_>, rows: &mut Vec<Vec<Cell>>) {
    for child in parent.children().filter_map(ElementRef::wrap) {
        match child.value().name() {
            "thead" | "tbody" | "tfoot" => collect_rows(child, rows),
            "tr" => {
                let cells = child
                    .children()
                    .filter_map(ElementRef::wrap)
                    .filter(|c| matches!(c.value().name(), "td" | "th"))
                    .map(|c| Cell {
                        text: element_text(c),
                        colspan: c
                            .value()
                            .attr("colspan")
                            .and_then(|v| v.trim().parse().ok())
                            .unwrap_or(1)
                            .max(1),
                        header: c.value().name() == "th",
                    })
                    .collect();
                rows.push(cells);
            }
            _ => {}
        }
    }
}

/// Rows of `table` as plain text cells (see [`table_cells`]). Empty rows are dropped.
pub fn table_rows(table: ElementRef<'_>) -> Vec<Vec<String>> {
    table_cells(table)
        .into_iter()
        .map(|row| row.into_iter().map(|c| c.text).collect::<Vec<_>>())
        .filter(|row| row.iter().any(|c| !c.is_empty()))
        .collect()
}

/// First table in `doc` with a row containing every label in `headers` (case-insensitive,
/// whole-cell match after normalisation). Use this to locate a table by its column headers,
/// which is a good structural marker.
pub fn find_table_with_headers<'a>(doc: &'a Html, headers: &[&str]) -> Option<ElementRef<'a>> {
    select_all(doc, "table")
        .into_iter()
        .find(|t| header_row_index(&table_rows(*t), headers).is_some())
}

/// Index of the first row in `rows` that contains every label in `headers` (case-insensitive).
pub fn header_row_index(rows: &[Vec<String>], headers: &[&str]) -> Option<usize> {
    rows.iter()
        .position(|row| headers.iter().all(|h| column_index(row, h).is_some()))
}

/// Index of the cell equal to `header` (case-insensitive) in a header row.
pub fn column_index(header_row: &[String], header: &str) -> Option<usize> {
    let wanted = normalize_text(header);
    header_row
        .iter()
        .position(|c| c.eq_ignore_ascii_case(&wanted))
}

// ── dates and times ──────────────────────────────────────────────────────────

/// Date formats tried by [`parse_date`], in order. Four-digit years first.
const DATE_FORMATS_4Y: &[&str] = &[
    "%d-%m-%Y",
    "%d/%m/%Y",
    "%d.%m.%Y",
    "%Y-%m-%d",
    "%d-%b-%Y",
    "%d %b %Y",
    "%d-%B-%Y",
    "%d %B %Y",
    "%b %d, %Y",
    "%B %d, %Y",
    "%d %b, %Y",
];
const DATE_FORMATS_2Y: &[&str] = &["%d-%m-%y", "%d/%m/%y", "%d-%b-%y"];

/// Parse a portal date. The portal mostly writes `DD-MM-YYYY`; this also accepts `/` and `.`
/// separators, ISO `YYYY-MM-DD`, month names (`05-Jan-2026`, `5 January 2026`, `Jan 5, 2026`;
/// any case) and two-digit years (`05-01-26`, read as 2000-2068 / 1969-1999 like chrono's `%y`).
/// A trailing time (`05-01-2026 10:30`) is ignored. Returns `None` for blank or unknown text.
pub fn parse_date(text: &str) -> Option<NaiveDate> {
    let t = non_blank(text)?;
    // Drop a trailing time part, if any.
    let date_part = match t.split_once(' ') {
        Some((head, tail)) if tail.contains(':') && !head.is_empty() => head.to_owned(),
        _ => t,
    };
    let plausible = |d: NaiveDate| (1900..=2200).contains(&d.year());
    DATE_FORMATS_4Y
        .iter()
        .find_map(|f| {
            NaiveDate::parse_from_str(&date_part, f)
                .ok()
                .filter(|d| plausible(*d))
        })
        .or_else(|| {
            DATE_FORMATS_2Y
                .iter()
                .find_map(|f| NaiveDate::parse_from_str(&date_part, f).ok())
        })
}

/// [`parse_date`] keeping the original text.
pub fn raw_date(text: &str) -> Option<Raw<NaiveDate>> {
    parse_date(text).map(|d| Raw::new(normalize_text(text), d))
}

/// Parse a time of day: `09:30`, `9:30:15`, `9.30`, `09:30 AM`, `9:30pm`, `9.30 P.M.`.
pub fn parse_time(text: &str) -> Option<NaiveTime> {
    let t = non_blank(text)?
        .to_ascii_uppercase()
        .replace("A.M.", "AM")
        .replace("P.M.", "PM")
        .replace('.', ":");
    let compact = t.replace(' ', "");
    let (clock, meridiem) = if let Some(c) = compact.strip_suffix("AM") {
        (c, Some("AM"))
    } else if let Some(c) = compact.strip_suffix("PM") {
        (c, Some("PM"))
    } else {
        (compact.as_str(), None)
    };
    match meridiem {
        Some(m) => ["%I:%M:%S%p", "%I:%M%p", "%I%p"]
            .iter()
            .find_map(|f| NaiveTime::parse_from_str(&format!("{clock}{m}"), f).ok()),
        None => ["%H:%M:%S", "%H:%M"]
            .iter()
            .find_map(|f| NaiveTime::parse_from_str(clock, f).ok()),
    }
}

/// Parse a time range such as `09:00 - 09:50`, `9.00-9.50 AM` or `10:00 to 10:50`. When only the
/// end carries AM/PM, it is applied to the start too.
pub fn parse_time_range(text: &str) -> Option<(NaiveTime, NaiveTime)> {
    let t = normalize_text(text);
    let lower = t.to_ascii_lowercase();
    let (start, end) = if let Some(i) = lower.find(" to ") {
        (&t[..i], &t[i + 4..])
    } else {
        t.split_once(['-', '–'])?
    };
    let meridiem = |s: &str| {
        let up = s.to_ascii_uppercase();
        if up.contains("PM") || up.contains("P.M") {
            Some("PM")
        } else if up.contains("AM") || up.contains("A.M") {
            Some("AM")
        } else {
            None
        }
    };
    let end_t = parse_time(end)?;
    let start_t = match (meridiem(start), meridiem(end)) {
        (None, Some(m)) => parse_time(&format!("{start} {m}"))?,
        _ => parse_time(start)?,
    };
    Some((start_t, end_t))
}

// ── numbers ──────────────────────────────────────────────────────────────────

fn numeric_core(text: &str) -> Option<String> {
    let t = non_blank(text)?;
    let cleaned: String = t.chars().filter(|c| !matches!(c, ',' | ' ')).collect();
    (!cleaned.is_empty()).then_some(cleaned)
}

/// Parse a decimal number, allowing thousands separators (`1,234.5`, Indian `1,23,456`).
pub fn parse_number(text: &str) -> Option<f64> {
    numeric_core(text)?
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
}

/// Parse an integer, allowing thousands separators.
pub fn parse_int(text: &str) -> Option<i64> {
    numeric_core(text)?.parse().ok()
}

/// Parse a percentage (`85.5%`, `85.5 %`, `85.5`) into the number of percent (`85.5`).
pub fn parse_percentage(text: &str) -> Option<f64> {
    let t = normalize_text(text);
    parse_number(t.trim_end_matches('%'))
}

/// Parse a money amount into integer **paise** (1 rupee = 100 paise), without floating point.
///
/// Accepts `12345`, `12,345.50`, `1,23,456.5`, `Rs. 500`, `Rs 500/-`, `INR 500`, `₹500`,
/// `-250.00` and `(250.00)` (negative). More than two decimal places is rejected.
pub fn parse_money_paise(text: &str) -> Option<i64> {
    let mut t = non_blank(text)?;
    let mut negative = false;
    if t.starts_with('(') && t.ends_with(')') {
        negative = true;
        t = t[1..t.len() - 1].to_owned();
    }
    let lower = t.to_ascii_lowercase();
    let mut s = lower.trim();
    for prefix in ["rs.", "rs", "inr", "₹"] {
        if let Some(rest) = s.strip_prefix(prefix) {
            s = rest.trim_start();
            break;
        }
    }
    let s = s.trim_end_matches("/-").trim();
    let mut s: String = s.chars().filter(|c| !matches!(c, ',' | ' ')).collect();
    if let Some(rest) = s.strip_prefix('-') {
        negative = !negative;
        s = rest.to_owned();
    }
    let (whole, frac) = s.split_once('.').unwrap_or((&s, ""));
    if whole.is_empty() && frac.is_empty()
        || !whole.chars().all(|c| c.is_ascii_digit())
        || !frac.chars().all(|c| c.is_ascii_digit())
        || frac.len() > 2
    {
        return None;
    }
    let rupees: i64 = if whole.is_empty() {
        0
    } else {
        whole.parse().ok()?
    };
    let paise: i64 = match frac.len() {
        0 => 0,
        1 => frac.parse::<i64>().ok()? * 10,
        _ => frac.parse().ok()?,
    };
    let total = rupees.checked_mul(100)?.checked_add(paise)?;
    Some(if negative { -total } else { total })
}

// ── course codes ─────────────────────────────────────────────────────────────

/// Normalise a course code as printed by the portal: trimmed, inner whitespace removed,
/// upper-cased. This is the exact form kept alongside [`base_code`].
pub fn course_code(text: &str) -> String {
    normalize_text(text)
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .to_ascii_uppercase()
}

/// Derive the base course code used to join data across pages, by stripping a trailing
/// *revision suffix*.
///
/// Rule: after [`course_code`] normalisation, if the code ends in 1-2 letters followed by 1-3
/// digits, **and** what precedes that suffix ends in a digit and contains a letter, the suffix is
/// removed. Otherwise the code is returned unchanged.
///
/// | Input | Output |
/// |---|---|
/// | `CSE307R01` | `CSE307` |
/// | `cse307 r01` | `CSE307` |
/// | `MA1001R1` | `MA1001` |
/// | `CSE307` | `CSE307` |
/// | `BCSCCS301` | `BCSCCS301` |
/// | `R01` | `R01` |
pub fn base_code(text: &str) -> String {
    let code = course_code(text);
    let bytes = code.as_bytes();
    let mut i = bytes.len();
    let digits_end = i;
    while i > 0 && bytes[i - 1].is_ascii_digit() {
        i -= 1;
    }
    let n_digits = digits_end - i;
    let letters_end = i;
    while i > 0 && bytes[i - 1].is_ascii_alphabetic() {
        i -= 1;
    }
    let n_letters = letters_end - i;
    let base = &code[..i];
    let strip = (1..=3).contains(&n_digits)
        && (1..=2).contains(&n_letters)
        && base.as_bytes().last().is_some_and(u8::is_ascii_digit)
        && base.bytes().any(|b| b.is_ascii_alphabetic());
    if strip {
        base.to_owned()
    } else {
        code
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    fn t(h: u32, m: u32) -> NaiveTime {
        NaiveTime::from_hms_opt(h, m, 0).unwrap()
    }

    #[test]
    fn normalises_text() {
        assert_eq!(normalize_text("  a&nbsp;\u{a0}b\n\t c  "), "a b c");
        assert_eq!(normalize_text("\u{feff}x\u{200b}y"), "x y");
        assert_eq!(non_blank(" - "), None);
        assert_eq!(non_blank("N/A"), None);
        assert_eq!(non_blank("&nbsp;"), None);
        assert_eq!(non_blank(" 0 ").as_deref(), Some("0"));
        assert_eq!(
            value_after_label("Register No :  12345", "register no").as_deref(),
            Some("12345")
        );
        assert_eq!(value_after_label("Name:", "name"), None);
    }

    #[test]
    fn parses_dates() {
        assert_eq!(parse_date("05-03-2026"), Some(d(2026, 3, 5)));
        assert_eq!(parse_date("5/3/2026"), Some(d(2026, 3, 5)));
        assert_eq!(parse_date("05.03.2026"), Some(d(2026, 3, 5)));
        assert_eq!(parse_date("2026-03-05"), Some(d(2026, 3, 5)));
        assert_eq!(parse_date("05-MAR-2026"), Some(d(2026, 3, 5)));
        assert_eq!(parse_date("5 March 2026"), Some(d(2026, 3, 5)));
        assert_eq!(parse_date("Mar 5, 2026"), Some(d(2026, 3, 5)));
        assert_eq!(parse_date("05-03-26"), Some(d(2026, 3, 5)));
        assert_eq!(parse_date("05-Mar-26"), Some(d(2026, 3, 5)));
        assert_eq!(parse_date("05-03-2026 10:30"), Some(d(2026, 3, 5)));
        assert_eq!(parse_date("\u{a0}05-03-2026&nbsp;"), Some(d(2026, 3, 5)));
        assert_eq!(parse_date("31-02-2026"), None);
        assert_eq!(parse_date("-"), None);
        assert_eq!(parse_date("soon"), None);
        let raw = raw_date(" 05-03-2026 ").unwrap();
        assert_eq!(raw.raw, "05-03-2026");
        assert_eq!(raw.value, d(2026, 3, 5));
    }

    #[test]
    fn parses_times() {
        assert_eq!(parse_time("09:30"), Some(t(9, 30)));
        assert_eq!(parse_time("9.30"), Some(t(9, 30)));
        assert_eq!(parse_time("14:05:00"), Some(t(14, 5)));
        assert_eq!(parse_time("02:15 PM"), Some(t(14, 15)));
        assert_eq!(parse_time("12:00am"), Some(t(0, 0)));
        assert_eq!(parse_time("2.15 p.m."), Some(t(14, 15)));
        assert_eq!(parse_time("25:00"), None);
        assert_eq!(parse_time_range("09:00 - 09:50"), Some((t(9, 0), t(9, 50))));
        assert_eq!(
            parse_time_range("1.00-1.50 PM"),
            Some((t(13, 0), t(13, 50)))
        );
        assert_eq!(
            parse_time_range("10:00 to 10:50"),
            Some((t(10, 0), t(10, 50)))
        );
    }

    #[test]
    fn parses_numbers() {
        assert_eq!(parse_number("1,234.5"), Some(1234.5));
        assert_eq!(parse_int(" 1,23,456 "), Some(123_456));
        assert_eq!(parse_int("-"), None);
        assert_eq!(parse_number("abc"), None);
        assert_eq!(parse_percentage("85.5 %"), Some(85.5));
        assert_eq!(parse_percentage("100%"), Some(100.0));
        assert_eq!(parse_percentage("90"), Some(90.0));
    }

    #[test]
    fn parses_money_to_paise() {
        assert_eq!(parse_money_paise("12345"), Some(1_234_500));
        assert_eq!(parse_money_paise("1,23,456.50"), Some(12_345_650));
        assert_eq!(parse_money_paise("12,345.5"), Some(1_234_550));
        assert_eq!(parse_money_paise("Rs. 500/-"), Some(50_000));
        assert_eq!(parse_money_paise("Rs 500"), Some(50_000));
        assert_eq!(parse_money_paise("INR 1,000.00"), Some(100_000));
        assert_eq!(parse_money_paise("₹ 0.75"), Some(75));
        assert_eq!(parse_money_paise("-250.00"), Some(-25_000));
        assert_eq!(parse_money_paise("(250.00)"), Some(-25_000));
        assert_eq!(parse_money_paise("1.234"), None);
        assert_eq!(parse_money_paise("abc"), None);
        assert_eq!(parse_money_paise(""), None);
        assert_eq!(parse_money_paise("-"), None);
    }

    #[test]
    fn derives_base_codes() {
        assert_eq!(base_code("CSE307R01"), "CSE307");
        assert_eq!(base_code(" cse307 r01 "), "CSE307");
        assert_eq!(base_code("MA1001R1"), "MA1001");
        assert_eq!(base_code("CSE307"), "CSE307");
        assert_eq!(base_code("BCSCCS301"), "BCSCCS301");
        assert_eq!(base_code("R01"), "R01");
        assert_eq!(base_code("123R01"), "123R01");
        assert_eq!(course_code(" cse307 r01"), "CSE307R01");
    }

    const TABLES: &str = r#"
        <html><body>
          <table id="outer">
            <thead><tr><th>Course Code</th><th>Course&nbsp;Name</th><th>Attended %</th></tr></thead>
            <tbody>
              <tr><td> CSE307R01 </td><td>Compilers
                    <table><tr><td>nested</td></tr></table></td><td>85.5%</td></tr>
              <tr><td colspan="3">  </td></tr>
              <tr><td>MA1001R1</td><td>Maths</td><td>90 %</td></tr>
            </tbody>
          </table>
          <table id="other"><tr><td>x</td></tr></table>
        </body></html>"#;

    #[test]
    fn extracts_tables() {
        let doc = document(TABLES);
        let table = find_table_with_headers(&doc, &["course code", "COURSE NAME"]).unwrap();
        assert_eq!(table.value().attr("id"), Some("outer"));
        let rows = table_rows(table);
        // Blank row dropped, nested table row not included as its own row.
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0], ["Course Code", "Course Name", "Attended %"]);
        assert_eq!(rows[1][0], "CSE307R01");
        assert_eq!(rows[1][1], "Compilers nested");
        assert_eq!(column_index(&rows[0], "attended %"), Some(2));
        assert_eq!(header_row_index(&rows, &["Course Code"]), Some(0));
        let cells = table_cells(table);
        assert_eq!(cells[2][0].colspan, 3);
        assert!(cells[0][0].header);
        assert!(find_table_with_headers(&doc, &["Grade"]).is_none());
        assert_eq!(select_all(&doc, "table").len(), 3);
        assert!(select_first(&doc, "#other").is_some());
    }
}
