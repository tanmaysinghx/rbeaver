//! Local time, from the operating system's time zone (Windows zones are mapped to the bundled IANA database).

use jiff::{Timestamp, tz::TimeZone};

/// Time zone abbreviation for the status line ("IST"), as of now.
pub fn zone_label() -> String {
    label(&TimeZone::system(), Timestamp::now())
}

fn label(tz: &TimeZone, at: Timestamp) -> String {
    tz.to_offset_info(at).abbreviation().to_string()
}

/// Unix seconds as local time in a strftime `format`, with the offset that was valid at that moment.
pub fn format(secs: u64, format: &str) -> String {
    format_in(&TimeZone::system(), secs, format)
}

fn format_in(tz: &TimeZone, secs: u64, format: &str) -> String {
    let at = i64::try_from(secs).ok().and_then(|s| Timestamp::from_second(s).ok()).unwrap_or_default();
    at.to_zoned(tz.clone()).strftime(format).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_use_the_zone_and_its_daylight_saving() {
        // the names Windows reports are mapped to these; the database must be there on every platform
        let india = TimeZone::get("Asia/Calcutta").unwrap();
        let berlin = TimeZone::get("Europe/Berlin").unwrap();
        let (january, july) = (1_767_268_800, 1_782_907_200); // 2026-01-01 and 2026-07-01, 12:00 UTC
        let f = "%Y-%m-%d at %H:%M:%S";
        assert_eq!(format_in(&india, january, f), "2026-01-01 at 17:30:00");
        assert_eq!(format_in(&berlin, january, f), "2026-01-01 at 13:00:00");
        assert_eq!(format_in(&berlin, july, f), "2026-07-01 at 14:00:00");
        assert_eq!(label(&india, Timestamp::from_second(january as i64).unwrap()), "IST");
        assert_eq!(label(&berlin, Timestamp::from_second(july as i64).unwrap()), "CEST");
    }
}
