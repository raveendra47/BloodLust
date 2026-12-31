//! Numbers as a person reads them: sizes, speeds, times and days.

use rune::LocalTime;

const DAY: i64 = 86_400;

/// How the settings want sizes and speeds written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Units {
    /// Steps of 1000 and not of 1024.
    pub(crate) decimal: bool,
    /// Speeds in bits.
    pub(crate) bits: bool,
}

impl Units {
    const DECIMAL: [&str; 6] = ["B", "KB", "MB", "GB", "TB", "PB"];
    const BINARY: [&str; 6] = ["B", "KiB", "MiB", "GiB", "TiB", "PiB"];
    const BITS: [&str; 6] = ["bit/s", "kbit/s", "Mbit/s", "Gbit/s", "Tbit/s", "Pbit/s"];

    pub(crate) fn size(self, bytes: u64) -> String {
        let (figure, unit) = self.parts(bytes);
        format!("{figure} {unit}")
    }

    /// `1.2 GB of 4.0 GB`. The `f` leans over the space after it, which a thin one makes up for.
    pub(crate) fn part(self, bytes: u64, whole: u64) -> String {
        format!("{} of\u{a0}\u{2009}{}", self.size(bytes), self.size(whole))
    }

    /// The number and its unit apart, for where the number is written large.
    pub(crate) fn speed_parts(self, bytes: u64) -> (String, String) {
        if self.bits {
            let (figure, unit) = scaled(bytes.saturating_mul(8), 1000, Self::BITS);
            return (figure, unit.to_owned());
        }
        let (figure, unit) = self.parts(bytes);
        (figure, format!("{unit}/s"))
    }

    pub(crate) fn speed(self, bytes: u64) -> String {
        let (figure, unit) = self.speed_parts(bytes);
        format!("{figure} {unit}")
    }

    fn parts(self, bytes: u64) -> (String, &'static str) {
        if self.decimal {
            scaled(bytes, 1000, Self::DECIMAL)
        } else {
            scaled(bytes, 1024, Self::BINARY)
        }
    }

    /// A limit as it is written: nothing is no limit, and `None` is no number.
    pub(crate) fn limit(self, text: &str) -> Option<u64> {
        if text.trim().is_empty() {
            Some(0)
        } else {
            self.read(text)
        }
    }

    /// The bytes that a person means who writes `2.5 MB`, `800k` or `40 Mbit`. A bare number is in
    /// megabytes, or in megabits where speeds are in bits.
    pub(crate) fn read(self, text: &str) -> Option<u64> {
        // `Mbps` are bits and `MBps` are bytes, so this looks before the letters are made small.
        let short_bits = text.trim().ends_with("bps");
        let text = text.trim().to_lowercase().replace(',', ".");
        let end = text
            .find(|c: char| !c.is_ascii_digit() && c != '.')
            .unwrap_or(text.len());
        let (figure, unit) = text.split_at_checked(end)?;
        let figure: f64 = figure.parse().ok()?;
        let unit = unit.trim().trim_end_matches("/s").trim_end_matches("ps");
        let bits = short_bits || unit.contains("bit") || unit.is_empty() && self.bits;
        let binary = !self.decimal || unit.ends_with("ib");
        let step: f64 = if binary && !bits { 1024.0 } else { 1000.0 };
        let power = match unit.chars().next() {
            None | Some('m') => 2,
            Some('b') => 0,
            Some('k') => 1,
            Some('g') => 3,
            Some('t') => 4,
            Some('p') => 5,
            Some(_) => return None,
        };
        let bytes = figure * step.powi(power) / if bits { 8.0 } else { 1.0 };
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a float turns into the nearest whole number there is, and digits have no sign"
        )]
        (bytes.is_finite()).then_some(bytes.round() as u64)
    }
}

/// Never more than four figures: 999, 1.0, 99.9, 100, 1023.
fn scaled(amount: u64, step: u64, units: [&'static str; 6]) -> (String, &'static str) {
    let mut units = units.into_iter();
    let mut unit = units.next().unwrap_or_default();
    if amount < step {
        return (amount.to_string(), unit);
    }
    let mut size: u64 = 1;
    for next in units {
        // What would be written as a whole step belongs to the next unit already.
        let written = (u128::from(amount) + u128::from(size) / 2) / u128::from(size);
        if written < u128::from(step) {
            break;
        }
        size *= step;
        unit = next;
    }
    let tenths = (u128::from(amount) * 10 + u128::from(size) / 2) / u128::from(size);
    let figure = if tenths < 1000 {
        format!("{}.{}", tenths / 10, tenths % 10)
    } else {
        ((u128::from(amount) + u128::from(size) / 2) / u128::from(size)).to_string()
    };
    (figure, unit)
}

/// `45 s`, `12:05`, `3:20:00`, `4 days`.
pub(crate) fn duration(seconds: u64) -> String {
    let (hours, minutes, rest) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    match seconds {
        0..60 => format!("{seconds} s"),
        60..3600 => format!("{minutes}:{rest:02}"),
        3600..86_400 => format!("{hours}:{minutes:02}:{rest:02}"),
        86_400..172_800 => "1 day".to_owned(),
        172_800..8_640_000 => format!("{} days", seconds / 86_400),
        _ => "very long".to_owned(),
    }
}

/// How much is there of the whole, from 0 to 1. Something that is not all there is never 1.
#[expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    reason = "a share needs no more than a few figures"
)]
pub(crate) fn share(done: u64, size: u64) -> f32 {
    if size == 0 {
        return 0.0;
    }
    let share = (done as f64 / size as f64).clamp(0.0, 1.0) as f32;
    if done < size { share.min(0.999) } else { share }
}

/// Rounded down: 100 % is only said when all is there.
pub(crate) fn percent(share: f32) -> String {
    format!("{:.0} %", (share * 100.0 + 0.001).floor())
}

/// `14:05`.
pub(crate) fn clock(minutes: u32) -> String {
    format!("{:02}:{:02}", minutes / 60 % 24, minutes % 60)
}

/// Milliseconds since 1970.
pub(crate) fn now() -> i64 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    now.map_or(0, |now| i64::try_from(now.as_millis()).unwrap_or(0))
}

/// The days since 1970 of a moment, on the clock of this computer.
pub(crate) fn day_of(at: i64) -> i64 {
    (at.div_euclid(1000) + i64::from(LocalTime::at(at).offset)).div_euclid(DAY)
}

/// When the day after this one begins.
pub(crate) fn next_day(now: i64) -> i64 {
    ((day_of(now) + 1) * DAY - i64::from(LocalTime::at(now).offset)) * 1000
}

/// `Today`, `Yesterday` or `28 Sep 2026`.
pub(crate) fn day(at: i64, now: i64) -> String {
    match day_of(now) - day_of(at) {
        0 => "Today".to_owned(),
        1 => "Yesterday".to_owned(),
        _ => {
            const MONTHS: [&str; 12] = [
                "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
            ];
            let on = LocalTime::at(at);
            let month = usize::try_from(on.month).unwrap_or(1).saturating_sub(1);
            let month = MONTHS.get(month).copied().unwrap_or_default();
            format!("{} {month} {}", on.day, on.year)
        }
    }
}

/// `Today, 14:05`.
pub(crate) fn moment(at: i64, now: i64) -> String {
    let on = LocalTime::at(at);
    format!("{}, {}", day(at, now), clock(on.hour * 60 + on.minute))
}

/// "Running 3". The wide space is one that our fonts have: another font would first be looked for,
/// and the words would stand differently for a moment.
pub(crate) fn beside(name: &str, many: usize) -> String {
    format!("{name}\u{2007}{}", grouped(many))
}

/// `1 file`, `1 234 files`.
pub(crate) fn count(many: usize, one: &str, more: &str) -> String {
    let word = if many == 1 { one } else { more };
    format!("{} {word}", grouped(many))
}

/// Thousands apart, with a space that does not break.
pub(crate) fn grouped(many: usize) -> String {
    let digits = many.to_string();
    let mut text = String::with_capacity(digits.len() + digits.len() / 3 * 2);
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            text.push('\u{a0}');
        }
        text.push(digit);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    const UNITS: [Units; 4] = [
        Units {
            decimal: false,
            bits: false,
        },
        Units {
            decimal: true,
            bits: false,
        },
        Units {
            decimal: false,
            bits: true,
        },
        Units {
            decimal: true,
            bits: true,
        },
    ];

    /// Every power of two and what lies beside it.
    fn amounts() -> impl Iterator<Item = u64> {
        (0..64).flat_map(|power| {
            let size = 1_u64 << power;
            [size - 1, size, size + 1, size / 3 * 4, size / 1000 * 1000]
        })
    }

    #[test]
    fn a_count_stands_a_little_off_its_name() {
        assert_eq!(beside("Running", 12), "Running\u{2007}12");
    }

    #[test]
    fn sizes_are_written_the_way_the_settings_say() {
        let [binary, decimal, bits, _] = UNITS;
        for (bytes, one, other) in [
            (0, "0 B", "0 B"),
            (999, "999 B", "999 B"),
            (1023, "1023 B", "1.0 KB"),
            (1_048_575, "1.0 MiB", "1.0 MB"),
            (99_949, "97.6 KiB", "99.9 KB"),
            (999_950, "977 KiB", "1.0 MB"),
            (5_368_709_120, "5.0 GiB", "5.4 GB"),
        ] {
            assert_eq!(binary.size(bytes), one);
            assert_eq!(decimal.size(bytes), other);
        }
        assert_eq!(bits.speed(1_250_000), "10.0 Mbit/s");
        assert_eq!(decimal.speed(1_250_000), "1.3 MB/s");
    }

    /// A column that holds `1023 KiB/s` holds all of them.
    #[test]
    fn no_figure_is_longer_than_four_signs() {
        for units in UNITS {
            for amount in amounts() {
                let (figure, _) = units.speed_parts(amount / 1024);
                assert!(figure.len() <= 4, "{amount}: {figure}");
            }
        }
    }

    #[test]
    fn what_is_written_can_be_read_again() {
        for units in UNITS {
            for amount in amounts().filter(|amount| *amount < 1 << 50) {
                let said = units.speed(amount);
                let read = units.read(&said).unwrap();
                #[expect(clippy::cast_precision_loss, reason = "a comparison to 5 %")]
                let off = (read as f64 - amount as f64).abs() / (amount as f64).max(20.0);
                assert!(
                    off <= 0.051,
                    "{amount} was written {said} and read as {read}"
                );
            }
        }
    }

    #[test]
    fn a_person_can_write_a_limit_in_many_ways() {
        let [binary, decimal, bits, _] = UNITS;
        assert_eq!(decimal.read("2.5 MB"), Some(2_500_000));
        assert_eq!(decimal.read(" 2,5"), Some(2_500_000));
        assert_eq!(binary.read("800k"), Some(819_200));
        assert_eq!(decimal.read("2 GiB"), Some(2 << 30));
        assert_eq!(binary.read("8 Mbit/s"), Some(1_000_000));
        assert_eq!(bits.read("8"), Some(1_000_000));
        assert_eq!(decimal.read("300 B/s"), Some(300));
        // A small b is a bit there, as every line is sold.
        assert_eq!(decimal.read("40 Mbps"), Some(5_000_000));
        assert_eq!(decimal.read("40 MBps"), Some(40_000_000));
        for wrong in ["", "fast", "-5", "1.2.3", "5 x"] {
            assert_eq!(decimal.read(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn a_duration_is_never_longer_than_its_column() {
        for (seconds, said) in [
            (0, "0 s"),
            (59, "59 s"),
            (60, "1:00"),
            (725, "12:05"),
            (3600, "1:00:00"),
            (86_399, "23:59:59"),
            (86_400, "1 day"),
            (432_000, "5 days"),
            (u64::MAX, "very long"),
        ] {
            assert_eq!(duration(seconds), said);
        }
    }

    #[test]
    fn only_what_is_all_there_is_a_hundred_percent() {
        assert_eq!(percent(share(u64::MAX - 1, u64::MAX)), "99 %");
        assert_eq!(percent(share(7, 7)), "100 %");
        assert_eq!(percent(share(9, 7)), "100 %");
        assert_eq!(percent(share(3, 0)), "0 %");
        for whole in 0..100_u64 {
            assert_eq!(percent(share(whole, 100)), format!("{whole} %"));
        }
    }

    #[test]
    fn days_are_those_of_the_calendar_and_not_24_hours() {
        let noon = 1_790_000_000_000 / 86_400_000 * 86_400_000 + 43_200_000
            - i64::from(LocalTime::at(1_790_000_000_000).offset) * 1000;
        assert_eq!(moment(noon, noon + 11 * 3_600_000), "Today, 12:00");
        assert_eq!(moment(noon, noon + 13 * 3_600_000), "Yesterday, 12:00");
        assert_eq!(day(noon, noon + 40 * 3_600_000).split(' ').count(), 3);
        assert_eq!(next_day(noon), noon + 12 * 3_600_000);
        assert_eq!(day(next_day(noon) - 1, noon), "Today");
        assert_ne!(day_of(next_day(noon)), day_of(noon));
    }

    #[test]
    fn thousands_stand_apart() {
        for (many, said) in [
            (0, "0"),
            (999, "999"),
            (1000, "1\u{a0}000"),
            (1_234_567, "1\u{a0}234\u{a0}567"),
        ] {
            assert_eq!(grouped(many), said);
        }
        assert_eq!(count(1, "file", "files"), "1 file");
        assert_eq!(count(0, "file", "files"), "0 files");
    }
}
