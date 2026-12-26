//! Numbers, sizes and times in words, the same in the window, in the commands and in the engine's sentences.

use chrono::{DateTime, Local, Timelike};

/// `1 core`, `8 cores`
pub fn plural(n: impl Into<i64>, word: &str) -> String {
    let n = n.into();
    format!("{} {word}{}", grouped(n), if n == 1 { "" } else { "s" })
}

/// `1,248`
pub fn grouped(n: i64) -> String {
    let digits = n.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    if n < 0 { format!("-{out}") } else { out }
}

/// `6.4 GB`, `64 GB`
pub fn gb(gb: f64) -> String {
    if gb >= 10.0 || gb.fract() == 0.0 { format!("{} GB", grouped(gb.round() as i64)) } else { format!("{gb:.1} GB") }
}

/// File sizes in MB, shown as `620 B`, `1.4 KB`, `8.2 MB`, `610 MB`, `1.2 GB`.
pub fn size(mb: f64) -> String {
    let kb = mb * 1024.0;
    match mb {
        _ if kb < 1.0 => format!("{} B", (kb * 1024.0).round() as u64),
        _ if kb < 999.5 => format!("{} KB", (kb * 10.0).round() / 10.0),
        _ if mb < 9.95 => format!("{mb:.1} MB"),
        _ if mb < 999.5 => format!("{} MB", mb.round()),
        _ => format!("{:.1} GB", mb / 1024.0),
    }
}

/// The parts that are not empty, with commas between them.
pub fn listed<S: AsRef<str>>(parts: impl IntoIterator<Item = S>) -> String {
    parts.into_iter().filter(|p| !p.as_ref().is_empty()).map(|p| p.as_ref().to_owned()).collect::<Vec<_>>().join(", ")
}

/// `under 1 min`, `12 min`, `1 h 5 min`
pub fn span(seconds: f64) -> String {
    match (seconds / 60.0).round() as i64 {
        ..1 => "under 1 min".into(),
        minutes @ 1..60 => format!("{minutes} min"),
        minutes => format!("{} h {} min", minutes / 60, minutes % 60),
    }
}

fn local(time: f64) -> DateTime<Local> {
    DateTime::from_timestamp(time as i64, 0).unwrap_or_default().with_timezone(&Local)
}

pub fn day(time: f64) -> chrono::NaiveDate {
    local(time).date_naive()
}

/// `14:05`
pub fn clock(time: f64) -> String {
    let t = local(time);
    format!("{:02}:{:02}", t.hour(), t.minute())
}

/// Labels for the time axis keep seconds even when the RAM sample is missing.
pub fn clock_seconds(time: f64) -> String {
    let t = local(time);
    format!("{:02}:{:02}:{:02}", t.hour(), t.minute(), t.second())
}

/// A time, with the date unless it is today: `14:05`, `21 Dec, 14:05`
pub fn moment(time: f64, now: f64) -> String {
    if local(time).date_naive() == local(now).date_naive() {
        clock(time)
    } else {
        local(time).format("%-d %b, %H:%M").to_string()
    }
}

/// `2026-12-22 14:05:09`, for a log
pub fn stamp(time: f64) -> String {
    local(time).format("%Y-%m-%d %H:%M:%S").to_string()
}

/// The last midnight, in seconds since 1970.
pub fn midnight(time: f64) -> f64 {
    let at = local(time);
    at.date_naive()
        .and_hms_opt(0, 0, 0)
        .and_then(|day| day.and_local_timezone(Local).earliest())
        .map_or(time, |day| day.timestamp() as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_and_counts() {
        assert_eq!([plural(1, "core"), plural(8, "core"), plural(1248, "job")], ["1 core", "8 cores", "1,248 jobs"]);
        assert_eq!([gb(6.42), gb(64.0), gb(1248.4)], ["6.4 GB", "64 GB", "1,248 GB"]);
        assert_eq!(
            [size(0.0), size(0.0001), size(0.5), size(0.98), size(8.2), size(610.4), size(1001.0), size(1240.0)],
            ["0 B", "105 B", "512 KB", "1.0 MB", "8.2 MB", "610 MB", "1.0 GB", "1.2 GB"]
        );
        assert_eq!(
            [1, 640, 1023, 1024, 1280].map(|bytes| size(f64::from(bytes) / (1024.0 * 1024.0))),
            ["1 B", "640 B", "1023 B", "1 KB", "1.3 KB"]
        );
        assert_eq!([span(20.0), span(700.0), span(3900.0)], ["under 1 min", "12 min", "1 h 5 min"]);
        assert_eq!(listed(["J141", "", "GPU"]), "J141, GPU");
    }

    #[test]
    fn a_time_of_another_day_has_its_date() {
        let noon = midnight(1_766_400_000.0) + 12.0 * 3600.0;
        assert_eq!(moment(noon, noon + 60.0), "12:00");
        assert!(moment(noon - 86_400.0, noon).ends_with(", 12:00"));
    }
}
