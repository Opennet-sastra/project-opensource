//! Date helpers for the public site. All outputs are ISO `YYYY-MM-DD` strings.

use regex::Regex;
use std::sync::LazyLock;

fn month_number(name: &str) -> Option<u32> {
    let lower = name.trim_end_matches('.').to_ascii_lowercase();
    let prefix = lower.get(..3)?;
    let n = match prefix {
        "jan" => 1,
        "feb" => 2,
        "mar" => 3,
        "apr" => 4,
        "may" => 5,
        "jun" => 6,
        "jul" => 7,
        "aug" => 8,
        "sep" => 9,
        "oct" => 10,
        "nov" => 11,
        "dec" => 12,
        _ => return None,
    };
    Some(n)
}

fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        2 if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Build an ISO date, validating the day against the month.
pub(crate) fn iso(year: i32, month: u32, day: u32) -> Option<String> {
    if !(1..=12).contains(&month) || day == 0 || day > days_in_month(year, month) {
        return None;
    }
    Some(format!("{year:04}-{month:02}-{day:02}"))
}

static DMY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(\d{1,2})(?:st|nd|rd|th)?\s+([A-Za-z]{3,9})\.?,?\s+(\d{4})$")
        .expect("static regex")
});

/// Parse `"06 November 2026"` / `"6 Nov, 2026"` into `"2026-11-06"`.
pub(crate) fn parse_day_month_year(text: &str) -> Option<String> {
    let caps = DMY.captures(text.trim())?;
    iso(
        caps[3].parse().ok()?,
        month_number(&caps[2])?,
        caps[1].parse().ok()?,
    )
}

static EVENT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?ix)
        (?:
            (?P<sd>\d{1,2})
            (?:\s+(?P<sm>[a-z]{3,9})\.?)?
            (?:,?\s*(?P<sy>\d{4}))?
            \s*(?:-|–|—|to)\s*
        )?
        (?P<ed>\d{1,2})\s+(?P<em>[a-z]{3,9})\.?,?\s*(?P<ey>\d{4})
        \s*$",
    )
    .expect("static regex")
});

/// Extract an event date range from an announcement title suffix.
///
/// Only the part after the last `|` is considered, which is how the site
/// appends dates: `"… | 30 Nov - 05 Dec, 2026"`, `"… | 01-03 Dec, 2026"`,
/// `"… | 14 Feb, 2027"`. Returns `(start, end)` as ISO dates.
pub(crate) fn parse_event_range(title: &str) -> Option<(String, String)> {
    let (_, suffix) = title.rsplit_once('|')?;
    let caps = EVENT.captures(suffix.trim())?;

    let end_year: i32 = caps["ey"].parse().ok()?;
    let end_month = month_number(&caps["em"])?;
    let end_day: u32 = caps["ed"].parse().ok()?;
    let end = iso(end_year, end_month, end_day)?;

    let Some(sd) = caps.name("sd") else {
        return Some((end.clone(), end));
    };
    let start_day: u32 = sd.as_str().parse().ok()?;
    let start_month = match caps.name("sm") {
        Some(m) => month_number(m.as_str())?,
        None => end_month,
    };
    let start_year = match caps.name("sy") {
        Some(y) => y.as_str().parse().ok()?,
        // "30 Dec - 02 Jan, 2027" crosses a year boundary.
        None if start_month > end_month => end_year - 1,
        None => end_year,
    };
    let start = iso(start_year, start_month, start_day)?;
    Some((start, end))
}

/// Normalise an academic year such as `"2026 - 27"`, `"2025_26"`, `"202122"`
/// or `"2024-2025"` to `"YYYY-YY"`.
pub(crate) fn normalise_academic_year(text: &str) -> Option<String> {
    static AY: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?:^|\D)(20\d{2})\s*[-_–/]?\s*(\d{2}(?:\d{2})?)(?:\D|$)")
            .expect("static regex")
    });
    let caps = AY.captures(text)?;
    let start: u32 = caps[1].parse().ok()?;
    let end_raw = &caps[2];
    let end: u32 = if end_raw.len() == 4 {
        end_raw.parse::<u32>().ok()? % 100
    } else {
        end_raw.parse().ok()?
    };
    // Only accept consecutive years, which rules out e.g. "2026 15".
    if (start + 1) % 100 != end {
        return None;
    }
    Some(format!("{start}-{end:02}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn day_month_year() {
        assert_eq!(
            parse_day_month_year("06 November 2026").as_deref(),
            Some("2026-11-06")
        );
        assert_eq!(
            parse_day_month_year("1 Sept, 2025").as_deref(),
            Some("2025-09-01")
        );
        assert_eq!(parse_day_month_year("31 June 2025"), None);
        assert_eq!(parse_day_month_year("yesterday"), None);
    }

    #[test]
    fn event_ranges() {
        let r = |t: &str| parse_event_range(t);
        assert_eq!(
            r("SoC: FDP-Foundations of AI 2026 | 30 Nov - 05 Dec, 2026"),
            Some(("2026-11-30".into(), "2026-12-05".into()))
        );
        assert_eq!(
            r("Indo-German Workshop | 01-03 Dec, 2026"),
            Some(("2026-12-01".into(), "2026-12-03".into()))
        );
        assert_eq!(
            r("Moot Court Competition | 14 Feb, 2027"),
            Some(("2027-02-14".into(), "2027-02-14".into()))
        );
        assert_eq!(
            r("Winter School | 30 Dec - 02 Jan, 2027"),
            Some(("2026-12-30".into(), "2027-01-02".into()))
        );
        assert_eq!(r("SASTRA VISION 2035"), None);
        assert_eq!(r("Conference 2026 | Call for papers"), None);
    }

    #[test]
    fn academic_years() {
        let n = |t: &str| normalise_academic_year(t);
        assert_eq!(n("Calendar 2026 - 27").as_deref(), Some("2026-27"));
        assert_eq!(n("2025_26").as_deref(), Some("2025-26"));
        assert_eq!(n("202122").as_deref(), Some("2021-22"));
        assert_eq!(n("2024-2025").as_deref(), Some("2024-25"));
        assert_eq!(n("B.Tech Calendar 2011 - 12").as_deref(), Some("2011-12"));
        assert_eq!(n("Calendar 2013").as_deref(), None);
    }
}
