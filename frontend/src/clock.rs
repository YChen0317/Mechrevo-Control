//! The v1 service emits UTC ISO 8601 with either milliseconds or .NET ticks.
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn months(year: u32) -> [u32; 12] {
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    [
        31,
        28 + u32::from(leap),
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ]
}
fn days_to(year: u32) -> u32 {
    let y = year - 1;
    y * 365 + y / 4 - y / 100 + y / 400
}
pub fn parse(s: &str) -> Option<SystemTime> {
    let raw = s.strip_suffix('Z')?;
    let (time, nanos) = match raw.split_once('.') {
        Some((base, frac))
            if (1..=9).contains(&frac.len()) && frac.bytes().all(|c| c.is_ascii_digit()) =>
        {
            (
                base,
                frac.parse::<u32>().ok()? * 10u32.pow(9 - frac.len() as u32),
            )
        }
        Some(_) => return None,
        None => (raw, 0),
    };
    if time.len() != 19
        || !time.bytes().enumerate().all(|(i, c)| match i {
            4 | 7 => c == b'-',
            10 => c == b'T',
            13 | 16 => c == b':',
            _ => c.is_ascii_digit(),
        })
    {
        return None;
    }
    let n = |s: &str| s.parse::<u32>().ok();
    let (y, m, d, h, min, sec) = (
        n(&time[0..4])?,
        n(&time[5..7])?,
        n(&time[8..10])?,
        n(&time[11..13])?,
        n(&time[14..16])?,
        n(&time[17..])?,
    );
    let days = months(y);
    if y < 1970
        || !(1..=12).contains(&m)
        || d == 0
        || d > days[m as usize - 1]
        || h >= 24
        || min >= 60
        || sec >= 60
    {
        return None;
    }
    let date = days_to(y) - days_to(1970) + days[..m as usize - 1].iter().sum::<u32>() + d - 1;
    UNIX_EPOCH.checked_add(Duration::new(
        u64::from(date) * 86400 + u64::from(h * 3600 + min * 60 + sec),
        nanos,
    ))
}
pub fn utc(t: SystemTime) -> String {
    let elapsed = t.duration_since(UNIX_EPOCH).unwrap_or_default();
    let secs = elapsed.as_secs();
    let mut days = (secs / 86400).min(2932896) as u32;
    let mut year = 1970 + days / 366;
    while days_to(year + 1) - days_to(1970) <= days {
        year += 1;
    }
    days -= days_to(year) - days_to(1970);
    let mut month = 1;
    for total in months(year) {
        if days < total {
            break;
        }
        month += 1;
        days -= total;
    }
    format!(
        "{year:04}-{month:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
        days + 1,
        (secs / 3600) % 24,
        (secs / 60) % 60,
        secs % 60,
        elapsed.subsec_millis()
    )
}
pub fn now() -> String {
    utc(SystemTime::now())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn iso_calendar() {
        for v in [
            "1970-01-01T00:00:00.000Z",
            "2000-02-29T23:59:59.123Z",
            "2026-12-31T23:59:59.999Z",
            "2100-03-01T12:00:00.000Z",
        ] {
            assert_eq!(utc(parse(v).unwrap()), v);
        }
        for v in [
            "2026-02-29T00:00:00Z",
            "2024-01-00T00:00:00Z",
            "2024-01-01T24:00:00Z",
            "2024-01-01T00:00:00.Z",
            "2024-01-01T00:00:00",
            "bad",
            "🐮",
        ] {
            assert_eq!(parse(v), None)
        }
        assert!(parse("2026-01-01T00:00:00.1234567Z").is_some());
    }
}
