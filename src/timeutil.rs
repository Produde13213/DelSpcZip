//! Conversions between ZIP (MS-DOS) timestamps and Unix time.

use time::{Date, Month, OffsetDateTime, PrimitiveDateTime, Time};
use zip::DateTime;

/// Convert a ZIP timestamp into seconds since the Unix epoch (UTC).
pub fn dos_to_unix(dt: DateTime) -> Option<i64> {
    let month = Month::try_from(dt.month()).ok()?;
    let date = Date::from_calendar_date(i32::from(dt.year()), month, dt.day()).ok()?;
    let time = Time::from_hms(dt.hour(), dt.minute(), dt.second()).ok()?;
    Some(
        PrimitiveDateTime::new(date, time)
            .assume_utc()
            .unix_timestamp(),
    )
}

/// Convert seconds since the Unix epoch (UTC) into a ZIP timestamp.
pub fn unix_to_dos(secs: i64) -> Option<DateTime> {
    let dt = OffsetDateTime::from_unix_timestamp(secs).ok()?;
    DateTime::from_date_and_time(
        dt.year().try_into().ok()?,
        dt.month() as u8,
        dt.day(),
        dt.hour(),
        dt.minute(),
        dt.second(),
    )
    .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_a_timestamp() {
        let dt = DateTime::from_date_and_time(2024, 2, 29, 13, 37, 42).unwrap();
        let unix = dos_to_unix(dt).unwrap();
        assert_eq!(unix_to_dos(unix).unwrap(), dt);
    }
}
