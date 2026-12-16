//! Dates for the log beside the exe, worked out from the system clock.
//!
//! No dependency and no local-time rules: the log says UTC and says so, which is enough to line a
//! failure up with what the person saw.

/// Days since 1970-01-01 to a civil date, by Howard Hinnant's algorithm.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m as u32, d as u32)
}

/// Seconds since the Unix epoch as `2026-12-16 10:19:03Z`.
pub fn stamp(seconds: u64) -> String {
    let days = (seconds / 86_400) as i64;
    let rest = seconds % 86_400;
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02}Z",
        rest / 3600,
        (rest % 3600) / 60,
        rest % 60
    )
}

/// Now, as the log writes it.
pub fn now() -> String {
    match std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        Ok(since) => stamp(since.as_secs()),
        Err(_) => "unknown time".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_epoch_is_where_it_should_be() {
        assert_eq!(stamp(0), "1970-01-01 00:00:00Z");
    }

    #[test]
    fn a_leap_day_is_not_off_by_one() {
        // 2024-02-29 12:00:00 UTC
        assert_eq!(stamp(1_709_208_000), "2024-02-29 12:00:00Z");
    }

    #[test]
    fn a_winter_day_comes_out_right() {
        // 2026-12-16 10:19:03 UTC
        assert_eq!(stamp(1_797_416_343), "2026-12-16 10:19:03Z");
    }
}
