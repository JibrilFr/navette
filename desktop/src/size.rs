//! Writes a number of bytes as a person reads it.

use crate::ui::SizeUnit;

/// The number, and its unit. Small numbers and gigabytes have a decimal.
pub(crate) fn split(bytes: u64, decimal_mark: &str) -> (String, SizeUnit) {
    const KILO: u64 = 1000;
    const MEGA: u64 = 1000 * KILO;
    const GIGA: u64 = 1000 * MEGA;
    // What would be written “1000 KB” is one MB.
    let (one, unit) = if bytes >= GIGA - MEGA / 2 {
        (GIGA, SizeUnit::Gigabytes)
    } else if bytes >= MEGA - KILO / 2 {
        (MEGA, SizeUnit::Megabytes)
    } else {
        (KILO, SizeUnit::Kilobytes)
    };
    let tenths = rounded(bytes, one / 10);
    let is_precise = unit != SizeUnit::Kilobytes && (tenths < 100 || unit == SizeUnit::Gigabytes);
    let number = if is_precise {
        format!("{}{decimal_mark}{}", tenths / 10, tenths % 10)
    } else {
        rounded(bytes, one).to_string()
    };
    (number, unit)
}

fn rounded(bytes: u64, one: u64) -> u64 {
    bytes.saturating_add(one / 2) / one
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_are_short() {
        for (bytes, number, unit) in [
            (0, "0", SizeUnit::Kilobytes),
            (12_400, "12", SizeUnit::Kilobytes),
            (999_400, "999", SizeUnit::Kilobytes),
            (999_600, "1,0", SizeUnit::Megabytes),
            (8_440_000, "8,4", SizeUnit::Megabytes),
            (9_960_000, "10", SizeUnit::Megabytes),
            (40_000_000, "40", SizeUnit::Megabytes),
            (999_400_000, "999", SizeUnit::Megabytes),
            (999_600_000, "1,0", SizeUnit::Gigabytes),
            (1_250_000_000, "1,3", SizeUnit::Gigabytes),
            (41_250_000_000, "41,3", SizeUnit::Gigabytes),
        ] {
            assert_eq!(split(bytes, ","), (number.to_owned(), unit), "{bytes}");
        }
    }
}
