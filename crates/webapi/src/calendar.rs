//! Calendar arithmetic for UTC days.
//!
//! Reports ask two questions the database cannot answer in the shape they need:
//! "which UTC day is this timestamp in" (to group sessions) and "what are the
//! bounds of this day" (to select one). The crate has no date library, so this
//! is Hinnant's civil-from-days / days-from-civil — the same arithmetic the
//! sitemap uses for its `lastmod`, kept in one place so the two cannot drift.
//!
//! UTC deliberately, everywhere: a local-time day would shift under a viewer as
//! British Summer Time comes and goes, and the game server records UTC.

const DAY_SECS: i64 = 86_400;

/// `YYYY-MM-DD` for a unix timestamp, in UTC.
pub fn day(unix: i64) -> String {
    let (y, m, d) = civil(unix.div_euclid(DAY_SECS));
    format!("{y:04}-{m:02}-{d:02}")
}

/// `HH:MM` for a unix timestamp, in UTC.
pub fn clock(unix: i64) -> String {
    let secs = unix.rem_euclid(DAY_SECS);
    format!("{:02}:{:02}", secs / 3_600, (secs % 3_600) / 60)
}

/// `[start, end)` unix timestamps of a `YYYY-MM-DD` day, UTC.
///
/// `None` for anything that is not a real calendar date — a malformed string, a
/// month of 13, or `2026-02-30`. Validated by round-tripping: if the timestamp
/// this parses to is named by a different day, the input never existed.
pub fn bounds(date: &str) -> Option<(i64, i64)> {
    let bytes = date.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    let y: i64 = date.get(0..4)?.parse().ok()?;
    let m: u32 = date.get(5..7)?.parse().ok()?;
    let d: u32 = date.get(8..10)?.parse().ok()?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let start = days_from_civil(y, m, d) * DAY_SECS;
    (day(start) == date).then(|| (start, start + DAY_SECS))
}

/// Days since 1970-01-01 for a proleptic Gregorian date.
fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    // March-based year: February is the awkward month, so it goes last.
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * i64::from(mp) + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// `(year, month, day)` for days since 1970-01-01.
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y, m as u32, d as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_day_and_its_bounds_agree() {
        let (start, end) = bounds("2026-11-08").expect("a real date");
        assert_eq!(end - start, DAY_SECS);
        assert_eq!(day(start), "2026-11-08");
        // The last second of the day still belongs to it.
        assert_eq!(day(end - 1), "2026-11-08");
        assert_eq!(day(end), "2026-11-09");
        assert_eq!(clock(start), "00:00");
        assert_eq!(clock(start + 18 * 3_600 + 14 * 60), "18:14");
    }

    #[test]
    fn impossible_dates_are_not_dates() {
        for bad in [
            "",
            "2026-11-8",
            "2026-13-01",
            "2026-02-30",
            "2026-04-31",
            "2026-00-10",
            "not-a-date",
            "2026/11/08",
        ] {
            assert_eq!(bounds(bad), None, "{bad}");
        }
    }

    #[test]
    fn leap_days_survive_the_round_trip() {
        // 2024 was a leap year; 2026 is not.
        assert!(bounds("2024-02-29").is_some());
        assert_eq!(bounds("2026-02-29"), None);
        assert_eq!(day(0), "1970-01-01");
        // Clock arithmetic must not wrap negative timestamps wrongly.
        assert_eq!(clock(-1), "23:59");
        assert_eq!(day(-1), "1969-12-31");
    }
}
