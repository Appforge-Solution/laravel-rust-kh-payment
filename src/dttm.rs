//! `dttm`: `YYYYMMDDHHMMSS` in Hungarian local time (CET/CEST).

use chrono::{DateTime, NaiveDateTime, TimeZone, Utc};
use chrono_tz::Europe::Budapest;

const FORMAT: &str = "%Y%m%d%H%M%S";

/// Formats an instant as the gateway's `dttm` in Europe/Budapest time.
#[must_use]
pub fn format_dttm(time: DateTime<Utc>) -> String {
    time.with_timezone(&Budapest).format(FORMAT).to_string()
}

pub(crate) fn valid_dttm(value: &str) -> bool {
    value.len() == 14
        && value.bytes().all(|b| b.is_ascii_digit())
        && NaiveDateTime::parse_from_str(value, FORMAT)
            .is_ok_and(|t| Budapest.from_local_datetime(&t).earliest().is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn budapest_time_with_daylight_saving() {
        assert_eq!(
            format_dttm(Utc.with_ymd_and_hms(2026, 7, 1, 12, 0, 0).unwrap()),
            "20260701140000"
        );
        assert_eq!(
            format_dttm(Utc.with_ymd_and_hms(2026, 12, 15, 12, 0, 0).unwrap()),
            "20261215130000"
        );
        assert!(valid_dttm("20220125131559"));
        assert!(!valid_dttm("20221325131559"));
        assert!(!valid_dttm("2022012513155"));
    }
}
