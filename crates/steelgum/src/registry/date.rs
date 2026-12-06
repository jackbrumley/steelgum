//! A calendar date written in source, such as the day a registry item was
//! retired or a vocabulary word approved.

use std::fmt;

/// The first year a date in source may name. Steelgum began after it, so
/// an earlier year is a typing mistake.
const FIRST_YEAR: u16 = 2025;
/// The last year a date in source may name, so it prints as four digits.
const LAST_YEAR: u16 = 9999;

/// A day in the proleptic Gregorian calendar, checked when the build
/// evaluates the constant.
///
/// ```compile_fail
/// const BROKEN: steelgum::registry::Date = steelgum::registry::Date::new(2026, 2, 30);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Date {
    year: u16,
    month: u8,
    day: u8,
}

impl Date {
    /// In a `const` or `static` item a day that does not exist fails the
    /// build.
    pub const fn new(year: u16, month: u8, day: u8) -> Self {
        if year < FIRST_YEAR || year > LAST_YEAR {
            panic!("a date in source must fall between 2025 and 9999");
        }
        if month < 1 || month > 12 {
            panic!("a date in source must have a month from 1 to 12");
        }
        if day < 1 || day > days_in_month(year, month) {
            panic!("a date in source must name a day its month has");
        }
        Self { year, month, day }
    }

    pub const fn year(self) -> u16 {
        self.year
    }

    pub const fn month(self) -> u8 {
        self.month
    }

    pub const fn day(self) -> u8 {
        self.day
    }
}

impl fmt::Display for Date {
    /// ISO 8601: `YYYY-MM-DD`.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{:04}-{:02}-{:02}",
            self.year, self.month, self.day
        )
    }
}

const fn days_in_month(year: u16, month: u8) -> u8 {
    match month {
        2 if is_leap_year(year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

const fn is_leap_year(year: u16) -> bool {
    (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400)
}
