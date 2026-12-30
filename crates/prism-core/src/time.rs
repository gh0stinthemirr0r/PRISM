//! Points in time, the way PRISM keeps, signs and shows them: in UTC, to the millisecond,
//! always written as `2026-12-29T10:15:00.000Z`.
//!
//! One form means that text sorts like time does, that a hash over stored text can be
//! computed again, and that no library decides what a signature covers.

use jiff::{Timestamp, ZonedDateTime, tz::TimeZone};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de};
use std::{fmt, ops, str::FromStr};
use ts_rs::TS;

pub use jiff::SignedDuration as Span;
pub use jiff::civil::Date as Day;

pub const fn millis(n: i64) -> Span {
    Span::from_millis(n)
}
pub const fn seconds(n: i64) -> Span {
    Span::from_secs(n)
}
pub const fn minutes(n: i64) -> Span {
    Span::from_mins(n)
}
pub const fn hours(n: i64) -> Span {
    Span::from_hours(n)
}
pub const fn days(n: i64) -> Span {
    Span::from_hours(24 * n)
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Moment(Timestamp);

impl Moment {
    pub fn now() -> Self {
        Self::from(Timestamp::now())
    }

    pub fn millis(self) -> i64 {
        self.0.as_millisecond()
    }

    /// The day in UTC.
    pub fn day(self) -> Day {
        self.in_zone(TimeZone::UTC).date()
    }

    /// The day by the clock of this computer. Where people read a date, it is this one.
    pub fn local_day(self) -> Day {
        self.in_zone(TimeZone::system()).date()
    }

    /// In UTC, in a format of `strftime`.
    pub fn utc(self, format: &str) -> String {
        self.0.strftime(format).to_string()
    }

    /// As [`Self::utc`], by the clock of this computer.
    pub fn local(self, format: &str) -> String {
        self.in_zone(TimeZone::system()).strftime(format).to_string()
    }

    pub fn in_zone(self, zone: TimeZone) -> ZonedDateTime {
        self.0.to_zoned_datetime(zone)
    }
}

impl From<Timestamp> for Moment {
    fn from(t: Timestamp) -> Self {
        Self(Timestamp::from_millisecond(t.as_millisecond()).unwrap_or(t))
    }
}

impl fmt::Display for Moment {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{:.3}", self.0)
    }
}

impl fmt::Debug for Moment {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl FromStr for Moment {
    type Err = jiff::Error;

    /// Also reads other offsets, and more digits than PRISM keeps.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        text.parse::<Timestamp>().map(Self::from)
    }
}

/// The first and the last moment there is end any calculation that would go beyond them.
impl ops::Add<Span> for Moment {
    type Output = Self;
    fn add(self, span: Span) -> Self {
        self.0.saturating_add(span).map_or(self, Self::from)
    }
}
impl ops::Sub<Span> for Moment {
    type Output = Self;
    fn sub(self, span: Span) -> Self {
        self.0.saturating_sub(span).map_or(self, Self::from)
    }
}
impl ops::AddAssign<Span> for Moment {
    fn add_assign(&mut self, span: Span) {
        *self = *self + span;
    }
}
impl ops::Sub for Moment {
    type Output = Span;
    fn sub(self, earlier: Self) -> Span {
        self.0.duration_since(earlier.0)
    }
}

impl Serialize for Moment {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}
impl<'de> Deserialize<'de> for Moment {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        String::deserialize(d)?.parse().map_err(de::Error::custom)
    }
}

impl TS for Moment {
    type WithoutGenerics = Self;
    type OptionInnerType = Self;
    fn name(_: &ts_rs::Config) -> String {
        "string".into()
    }
    fn inline(config: &ts_rs::Config) -> String {
        Self::name(config)
    }
}

#[cfg(feature = "sqlite")]
mod sqlite {
    use super::Moment;
    use rusqlite::types::{Assign, FromSql, FromSqlError, FromSqlResult, ToSql, ValueRef};

    impl ToSql for Moment {
        fn to_sql(&self, a: Assign) -> rusqlite::Result<()> {
            a.assign_transient_text(self.to_string())
        }
    }
    impl FromSql for Moment {
        fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
            value.as_str()?.parse().map_err(FromSqlError::other)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn at(text: &str) -> Moment {
        text.parse().unwrap()
    }

    #[test]
    fn a_moment_is_written_in_one_way_only() {
        for text in [
            "2026-12-29T10:15:00Z",
            "2026-12-29T10:15:00.000Z",
            "2026-12-29T10:15:00.0009999Z",
            "2026-12-29T11:15:00+01:00",
            "2026-12-29 05:15:00-05:00",
        ] {
            assert_eq!(at(text).to_string(), "2026-12-29T10:15:00.000Z", "{text}");
            let json = serde_json::to_string(&at(text)).unwrap();
            assert_eq!(json, "\"2026-12-29T10:15:00.000Z\"");
            assert_eq!(serde_json::from_str::<Moment>(&json).unwrap(), at(text));
        }
        for text in ["", "today", "2026-12-29", "2026-12-29T10:15:00", "2026-02-30T00:00:00Z"] {
            assert!(text.parse::<Moment>().is_err(), "{text} is no moment");
            assert!(serde_json::from_value::<Moment>(text.into()).is_err(), "{text}");
        }
        assert_eq!(Moment::now().to_string().len(), 24);
    }

    #[test]
    fn calculations_end_where_time_does() {
        let now = at("2026-12-29T23:59:59.999Z");
        assert_eq!((now + millis(1)).to_string(), "2026-12-30T00:00:00.000Z");
        assert_eq!((now + days(3) - now).as_hours(), 72);
        assert_eq!((now.day(), (now + millis(1)).day() - days(1)), (now.day(), now.day()));
        assert_eq!(now.utc("%Y-%m-%d %H:%M UTC"), "2026-12-29 23:59 UTC");
        let far = now + Span::MAX;
        assert!(far > now && far + days(1) == far, "{far}");
        assert!(now - Span::MAX < now);
    }

    proptest! {
        #[test]
        fn text_sorts_like_time(a in 0i64..253_000_000_000_000, step in 0i64..5_000) {
            let a = Moment(Timestamp::from_millisecond(a).unwrap());
            let b = a + millis(step);
            prop_assert_eq!(a.to_string().cmp(&b.to_string()), a.cmp(&b));
            prop_assert_eq!(a.to_string().parse::<Moment>().unwrap(), a);
        }
    }
}
