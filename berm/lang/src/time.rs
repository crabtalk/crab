use alloc::{format, string::String};

/// Day `days` since 1970-01-01 as `YYYY-MM-DD`, after Howard Hinnant's
/// `civil_from_days`.
pub fn utc_date(days: u64) -> String {
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let mp = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

/// `ms`, Unix milliseconds, as RFC 3339 in UTC.
pub fn rfc3339(ms: u64) -> String {
    let seconds = ms / 1000 % 86_400;
    format!(
        "{}T{:02}:{:02}:{:02}Z",
        utc_date(ms / 86_400_000),
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    )
}
