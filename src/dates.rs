//! Everdo stores calendar dates as the Unix time of *local* midnight. TZ sets the timezone.

use anyhow::{Context, Result};
use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeDelta, TimeZone};

pub fn to_epoch(value: &str) -> Result<i64> {
    NaiveDate::parse_from_str(value, "%Y-%m-%d")
        .ok()
        // The parser also accepts variants such as 2027-1-5.
        .filter(|date| date.to_string() == value)
        .and_then(|date| first_instant(date.and_time(NaiveTime::MIN)))
        .map(|instant| instant.timestamp())
        .with_context(|| format!("Invalid date '{value}': expected YYYY-MM-DD"))
}

/// Some timezones skip midnight when daylight saving time starts; the day then begins at 1:00.
fn first_instant(midnight: NaiveDateTime) -> Option<DateTime<Local>> {
    let at = |time| Local.from_local_datetime(&time).earliest();
    at(midnight).or_else(|| at(midnight + TimeDelta::hours(1)))
}

pub fn to_iso_date_time(epoch: i64) -> String {
    local(epoch, "%Y-%m-%dT%H:%M:%S%:z")
}

pub fn to_iso_date(epoch: i64) -> String {
    local(epoch, "%Y-%m-%d")
}

fn local(epoch: i64, format: &str) -> String {
    let instant = DateTime::from_timestamp(epoch, 0).unwrap_or_default();
    instant.with_timezone(&Local).format(format).to_string()
}
