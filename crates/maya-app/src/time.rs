//! Tider i svensk tid. Görs på servern, så att webbläsaren slipper tidszonsdata.

use jiff::Timestamp;

/// Till exempel `2026-12-20`.
pub fn to_day(time: Timestamp) -> String {
    format(time, "%Y-%m-%d")
}

/// Till exempel `2026-12-20 14:32`.
pub fn to_minute(time: Timestamp) -> String {
    format(time, "%Y-%m-%d %H:%M")
}

/// Till exempel `2026-12-20 14:32:07`.
pub fn to_second(time: Timestamp) -> String {
    format(time, "%Y-%m-%d %H:%M:%S")
}

fn format(time: Timestamp, pattern: &str) -> String {
    time.in_tz("Europe/Stockholm")
        .expect("tidszonsdatan är inbyggd i programmet")
        .strftime(pattern)
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stockholm_time_follows_daylight_saving() {
        let winter = "2026-12-20T12:00:00Z".parse().unwrap();
        let summer = "2026-07-20T12:00:00Z".parse().unwrap();

        assert_eq!(to_minute(winter), "2026-12-20 13:00");
        assert_eq!(to_minute(summer), "2026-07-20 14:00");
        assert_eq!(to_second(winter), "2026-12-20 13:00:00");
    }

    #[test]
    fn day_is_the_swedish_day() {
        let winter = "2026-12-21T23:30:00Z".parse().unwrap();
        let summer = "2026-07-21T22:30:00Z".parse().unwrap();

        assert_eq!(to_day(winter), "2026-12-22");
        assert_eq!(to_day(summer), "2026-07-22");
    }
}
