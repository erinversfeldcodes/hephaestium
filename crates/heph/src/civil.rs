//! Calendar dates and RFC 3339 times, in one place: today's date, whether text is a date, and the
//! milliseconds since 1970 of a time written in UTC.

/// Today's date, `YYYY-MM-DD`, in UTC.
#[must_use]
pub fn today() -> String {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    date_of_day(i64::try_from(seconds / 86_400).unwrap_or(0))
}

/// The date `days` after 1970-01-01.
#[must_use]
pub fn date_of_day(days: i64) -> String {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    format!("{:04}-{month:02}-{day:02}", year + i64::from(month <= 2))
}

/// Whether text is a calendar date, `YYYY-MM-DD`.
#[must_use]
pub fn is_date(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == 10
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes
            .iter()
            .enumerate()
            .all(|(i, b)| i == 4 || i == 7 || b.is_ascii_digit())
        && matches!(text[5..7].parse::<u8>(), Ok(1..=12))
        && matches!(text[8..10].parse::<u8>(), Ok(1..=31))
}

/// The milliseconds since 1970 of an RFC 3339 time in UTC, or none for text that is not one. The
/// fraction of a second is read to the millisecond; digits past that are dropped.
#[must_use]
pub fn epoch_ms(text: &str) -> Option<i64> {
    let (date, time) = text.split_once('T')?;
    let time = time.strip_suffix('Z')?;
    let mut d = date.split('-').map(str::parse::<i64>);
    let (year, month, day) = (d.next()?.ok()?, d.next()?.ok()?, d.next()?.ok()?);
    let (clock, fraction) = time.split_once('.').unwrap_or((time, ""));
    let mut t = clock.split(':').map(str::parse::<i64>);
    let (hour, minute, second) = (t.next()?.ok()?, t.next()?.ok()?, t.next()?.ok()?);
    if !fraction.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let yoe = year.rem_euclid(400);
    let doy = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    // The fraction is all ASCII digits here, so cutting it by bytes cannot split a character.
    let millis: i64 = format!("{fraction:0<3}")[..3].parse().ok()?;
    Some(((days * 24 + hour) * 60 + minute) * 60_000 + second * 1000 + millis)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_since_the_epoch_are_dates() {
        assert_eq!(date_of_day(0), "1970-01-01");
        assert_eq!(date_of_day(20_453), "2025-12-31");
        assert_eq!(date_of_day(20_454), "2026-01-01");
        assert_eq!(date_of_day(20_542), "2026-03-30");
    }

    #[test]
    fn dates_are_checked_for_their_shape() {
        assert!(is_date("2026-12-04"));
        assert!(!is_date("2026-13-04"));
        assert!(!is_date("26-12-04"));
        assert!(!is_date("2026/12/04"));
    }

    #[test]
    fn times_are_read_to_the_millisecond() {
        let a = epoch_ms("2026-12-01T10:00:00Z").unwrap();
        assert_eq!(epoch_ms("2026-12-01T10:00:05.250000Z").unwrap() - a, 5250);
        assert_eq!(epoch_ms("2026-12-01T10:00:05.5Z").unwrap() - a, 5500);
        assert_eq!(epoch_ms("1970-01-01T00:00:01Z"), Some(1000));
        assert_eq!(epoch_ms("nonsense"), None);
    }

    #[test]
    fn a_fraction_that_is_not_digits_is_not_a_time_and_never_panics() {
        for text in [
            "2026-12-01T10:00:05.\u{e9}\u{e9}Z",
            "2026-12-01T10:00:05.1\u{e9}Z",
            "2026-12-01T10:00:05.\u{1F600}Z",
            "2026-12-01T10:00:05.12x4Z",
        ] {
            assert_eq!(epoch_ms(text), None, "{text}");
        }
    }
}
