//! Calendar dates for Unix milliseconds, shared by backup ids, backup
//! retention, export names and the Pomodoro history.
//!
//! Which day an instant falls on depends on a wall clock. Each database
//! keeps the Account's IANA time zone (`account_settings`, ADR 0015), and the
//! core reads it from a bundled time-zone database, so a Mac, Windows and a
//! Durable Object give the same day for the same instant.

/// One day in milliseconds.
pub const DAY_MS: i64 = 86_400_000;

/// Which wall clock decides where one day ends and the next begins.
#[derive(Debug, Clone)]
pub enum TimeZone {
    /// An IANA zone, such as `Asia/Jakarta`, with its daylight-saving rules.
    Named(NamedZone),
    /// A fixed offset east of UTC, in minutes. For tests.
    Fixed { minutes: i32 },
}

/// An IANA zone from the bundled database, under its canonical name.
#[derive(Debug, Clone)]
pub struct NamedZone {
    name: String,
    zone: jiff::tz::TimeZone,
}

impl PartialEq for TimeZone {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Named(a), Self::Named(b)) => a.name == b.name,
            (Self::Fixed { minutes: a }, Self::Fixed { minutes: b }) => a == b,
            _ => false,
        }
    }
}

impl Eq for TimeZone {}

impl TimeZone {
    pub const UTC: Self = Self::Fixed { minutes: 0 };

    /// The IANA zone of this name, written exactly as the database writes
    /// it (`Asia/Jakarta`, not `asia/jakarta`); `None` for any other text.
    pub fn named(name: &str) -> Option<Self> {
        let zone = jiff::tz::TimeZone::get(name).ok()?;
        (zone.iana_name() == Some(name)).then(|| {
            Self::Named(NamedZone {
                name: name.to_owned(),
                zone,
            })
        })
    }

    /// The name of this computer's own zone, when it has a known one: what
    /// a new file starts with.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn system_name() -> Option<String> {
        let system = jiff::tz::TimeZone::try_system().ok()?;
        let name = system.iana_name()?;
        Self::named(name).map(|zone| zone.name())
    }

    /// This computer's own zone, for what the device itself shows (a
    /// session's wall clock, an export's name); UTC only when the system
    /// names no zone the database knows.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn system() -> Self {
        Self::system_name()
            .and_then(|name| Self::named(&name))
            .unwrap_or(Self::UTC)
    }

    /// The IANA name, or `UTC+07:00` for a fixed offset.
    pub fn name(&self) -> String {
        match self {
            Self::Named(named) => named.name.clone(),
            Self::Fixed { minutes } => {
                let sign = if *minutes < 0 { '-' } else { '+' };
                let minutes = minutes.unsigned_abs();
                format!("UTC{sign}{:02}:{:02}", minutes / 60, minutes % 60)
            }
        }
    }

    /// The offset east of UTC, in seconds, at the instant `utc_ms`. An
    /// instant beyond the years the zone database covers reads as UTC.
    pub fn offset_seconds(&self, utc_ms: i64) -> i32 {
        match self {
            Self::Named(named) => jiff::Timestamp::from_millisecond(utc_ms)
                .map(|at| named.zone.to_offset(at).seconds())
                .unwrap_or(0),
            Self::Fixed { minutes } => minutes * 60,
        }
    }

    /// The offset east of UTC, in milliseconds, at the instant `utc_ms`.
    pub fn offset_ms(&self, utc_ms: i64) -> i64 {
        i64::from(self.offset_seconds(utc_ms)) * 1000
    }

    /// The calendar day (counted from 1970-01-01) on this wall clock.
    pub fn day_of(&self, utc_ms: i64) -> i64 {
        day_at(utc_ms, self.offset_seconds(utc_ms))
    }
}

/// The calendar day (counted from 1970-01-01) of the instant `utc_ms` on a
/// wall clock `utc_offset_seconds` east of UTC.
pub fn day_at(utc_ms: i64, utc_offset_seconds: i32) -> i64 {
    (utc_ms + i64::from(utc_offset_seconds) * 1000).div_euclid(DAY_MS)
}

/// (year, month 1–12, day 1–31) of a day counted from 1970-01-01
/// (Howard Hinnant's `civil_from_days`).
pub fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// The day counted from 1970-01-01 of a calendar date, the inverse of
/// [`civil_from_days`] (Howard Hinnant's `days_from_civil`).
pub fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let yoe = year.rem_euclid(400);
    let mp = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The day of a real calendar date written `YYYY-MM-DD` (years 0001–9999);
/// `None` for anything else, such as `2026-02-30`.
pub fn parse_date(text: &str) -> Option<i64> {
    let bytes = text.as_bytes();
    let shaped = bytes.len() == 10
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes
            .iter()
            .enumerate()
            .all(|(n, b)| n == 4 || n == 7 || b.is_ascii_digit());
    if !shaped {
        return None;
    }
    let number = |range: std::ops::Range<usize>| text[range].parse::<i64>().ok();
    let (year, month, day) = (number(0..4)?, number(5..7)?, number(8..10)?);
    if year == 0 || !(1..=12).contains(&month) || day == 0 {
        return None;
    }
    let days = days_from_civil(year, month, day);
    // A day past the month's end lands in the next month.
    (civil_from_days(days) == (year, month, day)).then_some(days)
}

/// A day counted from 1970-01-01 written `YYYY-MM-DD`.
pub fn format_date(days: i64) -> String {
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_read_and_written_as_yyyy_mm_dd() {
        assert_eq!(parse_date("1970-01-01"), Some(0));
        assert_eq!(parse_date("2026-10-26"), Some(20_752));
        assert_eq!(
            parse_date("2024-02-29").map(format_date).unwrap(),
            "2024-02-29"
        );
        assert_eq!(format_date(20_752), "2026-10-26");
        assert_eq!(format_date(-1), "1969-12-31");
        for refused in [
            "2026-02-29",
            "2026-02-30",
            "2026-13-01",
            "2026-00-10",
            "2026-11-00",
            "0000-01-01",
            "2026-1-01",
            "2026/11/10",
            "+026-11-10",
            "2026-11-10 ",
            "",
        ] {
            assert_eq!(parse_date(refused), None, "{refused:?}");
        }
    }

    #[test]
    fn calendar_dates_are_right() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(20_752), (2026, 10, 26));
        let leap = (0..40_000)
            .find(|&d| civil_from_days(d) == (2024, 2, 29))
            .unwrap();
        assert_eq!(civil_from_days(leap + 1), (2024, 3, 1));
    }

    #[test]
    fn a_fixed_offset_moves_the_day_boundary() {
        // 2026-10-26 23:30 UTC is already 10-27 in Jakarta (UTC+7) and still
        // 10-26 in New York (UTC-4).
        let late = 20_752 * DAY_MS + 23 * 3_600_000 + 30 * 60_000;
        assert_eq!(TimeZone::UTC.day_of(late), 20_752);
        assert_eq!(TimeZone::Fixed { minutes: 7 * 60 }.day_of(late), 20_753);
        assert_eq!(TimeZone::Fixed { minutes: -4 * 60 }.day_of(late), 20_752);
    }

    #[test]
    fn a_fixed_offset_is_named_like_utc_plus_hours_and_minutes() {
        assert_eq!(TimeZone::UTC.name(), "UTC+00:00");
        assert_eq!(
            TimeZone::Fixed {
                minutes: 5 * 60 + 30
            }
            .name(),
            "UTC+05:30"
        );
        assert_eq!(
            TimeZone::Fixed {
                minutes: -(3 * 60 + 30)
            }
            .name(),
            "UTC-03:30"
        );
    }
}
