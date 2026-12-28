//! Sizes, speeds and times in words.

pub fn bytes(count: u64) -> String {
    // Decimal, as the Finder and the file managers of Linux count.
    for (size, unit) in [(1_000_000_000_000, "TB"), (1_000_000_000, "GB"), (1_000_000, "MB"), (1_000, "KB")] {
        if count >= size {
            let value = count as f64 / size as f64;
            return if value < 10. { format!("{value:.2} {unit}") } else { format!("{value:.1} {unit}") };
        }
    }
    format!("{count} B")
}

pub fn speed(bytes_in_second: u64) -> String {
    format!("{}/s", bytes(bytes_in_second))
}

pub fn duration(seconds: u64) -> String {
    let (hours, minutes) = (seconds / 3600, seconds / 60 % 60);
    match (hours, minutes) {
        (24.., _) => format!("{} d {} h", hours / 24, hours % 24),
        (1.., _) => format!("{hours} h {minutes} min"),
        (0, 1..) => format!("{minutes} min {} s", seconds % 60),
        _ => format!("{seconds} s"),
    }
}

/// The time for today, otherwise the day.
pub fn moment(seconds: i64) -> String {
    let Ok(moment) = jiff::Timestamp::from_second(seconds) else { return String::new() };
    let moment = moment.to_zoned(jiff::tz::TimeZone::system());
    let is_today = moment.date() == jiff::Zoned::now().date();
    moment.strftime(if is_today { "%H:%M" } else { "%Y-%m-%d" }).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_short() {
        assert_eq!([0, 999, 1_500, 12_340_000].map(bytes), ["0 B", "999 B", "1.50 KB", "12.3 MB"]);
        assert_eq!([5, 65, 3_700, 90_000].map(duration), ["5 s", "1 min 5 s", "1 h 1 min", "1 d 1 h"]);
    }
}
