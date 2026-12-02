use chrono::FixedOffset;

/// Offset of Indian Standard Time from UTC, in seconds (`+05:30`).
pub const IST_OFFSET_SECS: i32 = 5 * 3600 + 30 * 60;

/// The fixed IST offset used for every timestamp the portal reports without a zone.
pub fn ist() -> FixedOffset {
    FixedOffset::east_opt(IST_OFFSET_SECS).expect("IST offset is a valid constant")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ist_is_plus_0530() {
        assert_eq!(ist().local_minus_utc(), 19_800);
    }
}
