//! Times in UTC, as the entries and the names of the files have them.

use std::time::{Duration, SystemTime};

const DAY: u64 = 86_400;

fn since_1970(time: SystemTime) -> Duration {
    time.duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
}

/// The days since 1970.
pub fn day(time: SystemTime) -> u64 {
    since_1970(time).as_secs() / DAY
}

/// Year, month and day of a day since 1970 in the Gregorian calendar. The year
/// begins in March here, so that a leap day is the last one.
const fn date(day: u64) -> (u64, u64, u64) {
    /// The days of 400 years, after which the calendar repeats.
    const ERA: u64 = 146_097;
    // From 0000-03-01 to 1970-01-01.
    let day = day + 719_468;
    let era = day / ERA;
    let in_era = day % ERA;
    let year = (in_era - in_era / 1_460 + in_era / 36_524 - in_era / 146_096) / 365;
    let in_year = in_era - (365 * year + year / 4 - year / 100);
    let month = (5 * in_year + 2) / 153;
    let in_month = in_year - (153 * month + 2) / 5 + 1;
    let year = era * 400 + year;
    if month < 10 {
        (year, month + 3, in_month)
    } else {
        (year + 1, month - 9, in_month)
    }
}

/// As in RFC 3339, with milliseconds: `2026-12-27T01:42:03.250Z`.
pub fn utc(time: SystemTime) -> String {
    let since = since_1970(time);
    let (year, month, day) = date(since.as_secs() / DAY);
    let second = since.as_secs() % DAY;
    let (hour, minute, second) = (second / 3_600, second / 60 % 60, second % 60);
    let milliseconds = since.subsec_millis();
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{milliseconds:03}Z")
}

/// The same without what a file name on Windows cannot have:
/// `20261227T014203Z`.
pub fn stamp(time: SystemTime) -> String {
    let mut stamp = utc(time);
    stamp.truncate(stamp.find('.').unwrap_or(stamp.len()));
    stamp.retain(|letter| !matches!(letter, '-' | ':'));
    stamp + "Z"
}

/// The days of a month, or 0 if there is no such month.
const fn days(year: u32, month: u32) -> u32 {
    let is_leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap => 29,
        2 => 28,
        _ => 0,
    }
}

/// Whether `text` is what [`stamp`] gives.
pub fn is_stamp(text: &str) -> bool {
    let part =
        |range: std::ops::Range<usize>| text.get(range).and_then(|part| part.parse::<u32>().ok());
    let is_in = |range, all: std::ops::RangeInclusive<u32>| {
        part(range).is_some_and(|part| all.contains(&part))
    };
    let days = match (part(0..4), part(4..6)) {
        (Some(year), Some(month)) if year >= 1970 => days(year, month),
        _ => 0,
    };
    text.len() == 16
        && is_in(6..8, 1..=days)
        && is_in(9..11, 0..=23)
        && is_in(11..13, 0..=59)
        && is_in(13..15, 0..=59)
        && text.bytes().enumerate().all(|(at, byte)| match at {
            8 => byte == b'T',
            15 => byte == b'Z',
            _ => byte.is_ascii_digit(),
        })
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, SystemTime};

    use super::{is_stamp, stamp, utc};

    #[test]
    fn a_time_has_its_date_in_utc() {
        // The seconds are those of `date -u -d <time> +%s`.
        for (seconds, expected) in [
            (0, "1970-01-01T00:00:00.250Z"),
            (951_782_399, "2000-02-28T23:59:59.250Z"),
            (951_782_400, "2000-02-29T00:00:00.250Z"),
            (951_868_800, "2000-03-01T00:00:00.250Z"),
            (1_798_335_723, "2026-12-27T01:42:03.250Z"),
            (4_107_542_400, "2100-03-01T00:00:00.250Z"),
        ] {
            let time = SystemTime::UNIX_EPOCH + Duration::from_millis(seconds * 1_000 + 250);
            assert_eq!(utc(time), expected);
        }
    }

    #[test]
    fn a_stamp_can_be_in_a_file_name() {
        let stamp = stamp(SystemTime::UNIX_EPOCH + Duration::from_secs(951_782_399));
        assert_eq!(stamp, "20000228T235959Z");
        for real in [
            &stamp,
            "20000229T000000Z",
            "20280229T000000Z",
            "20261231T235959Z",
        ] {
            assert!(is_stamp(real), "{real}");
        }
        for other in [
            "",
            "20000228T235959",
            "20000228-235959Z",
            "2000022éT23595Z",
            "20000028T235959Z",
            "20001328T235959Z",
            "20000232T235959Z",
            "20260231T120000Z",
            "20260229T120000Z",
            "21000229T120000Z",
            "20260431T120000Z",
            "20261131T120000Z",
            "19691231T120000Z",
            "20000228T245959Z",
            "99999999T999999Z",
        ] {
            assert!(!is_stamp(other), "{other}");
        }
    }
}
