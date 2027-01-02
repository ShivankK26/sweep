//! When a schedule is due. Works with the clock on the wall, so 10:00 stays 10:00 when
//! daylight saving time begins or ends.

use jiff::{Timestamp, ToSpan, civil::Date, tz::TimeZone};
use serde::{Deserialize, Serialize};

use super::Schedule;

/// The longest gap between two runs is a month. A little more, to be sure.
const DAYS: usize = 70;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Frequency {
    #[default]
    Off,
    Daily,
    Weekly,
    Monthly,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Weekday {
    #[default]
    Monday,
    Tuesday,
    Wednesday,
    Thursday,
    Friday,
    Saturday,
    Sunday,
}

impl Weekday {
    pub const ALL: [Self; 7] = [
        Self::Monday,
        Self::Tuesday,
        Self::Wednesday,
        Self::Thursday,
        Self::Friday,
        Self::Saturday,
        Self::Sunday,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Monday => "Monday",
            Self::Tuesday => "Tuesday",
            Self::Wednesday => "Wednesday",
            Self::Thursday => "Thursday",
            Self::Friday => "Friday",
            Self::Saturday => "Saturday",
            Self::Sunday => "Sunday",
        }
    }
}

/// A time on a 24-hour clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct TimeOfDay {
    hour: u8,
    minute: u8,
}

impl TimeOfDay {
    /// `None` if there is no such time.
    pub fn new(hour: u8, minute: u8) -> Option<Self> {
        (hour < 24 && minute < 60).then_some(Self { hour, minute })
    }

    pub fn hour(self) -> u8 {
        self.hour
    }

    pub fn minute(self) -> u8 {
        self.minute
    }
}

impl std::fmt::Display for TimeOfDay {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{:02}:{:02}", self.hour, self.minute)
    }
}

impl std::str::FromStr for TimeOfDay {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let digits = |part: &str| {
            let fits = matches!(part.len(), 1 | 2) && part.bytes().all(|b| b.is_ascii_digit());
            fits.then(|| part.parse().ok()).flatten()
        };
        text.split_once(':')
            .and_then(|(hour, minute)| Self::new(digits(hour)?, digits(minute)?))
            .ok_or_else(|| format!("'{text}' is not a time like 09:30"))
    }
}

impl TryFrom<String> for TimeOfDay {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        text.parse()
    }
}

impl From<TimeOfDay> for String {
    fn from(time: TimeOfDay) -> Self {
        time.to_string()
    }
}

impl Schedule {
    /// The first time after `after`.
    pub(super) fn next(&self, after: Timestamp, zone: &TimeZone) -> Option<Timestamp> {
        // One day earlier: a day that starts late can push its time into the next one.
        let first = after.to_zoned_datetime(zone.clone()).date().checked_sub(1.day()).ok()?;
        self.times(first.series(1.day()), zone).find(|&time| time > after)
    }

    /// The last time that is not after `now`.
    pub(super) fn latest(&self, now: Timestamp, zone: &TimeZone) -> Option<Timestamp> {
        let last = now.to_zoned_datetime(zone.clone()).date().checked_add(1.day()).ok()?;
        self.times(last.series(-1.day()), zone).find(|&time| time <= now)
    }

    fn times<'a>(
        &'a self,
        days: impl Iterator<Item = Date> + 'a,
        zone: &'a TimeZone,
    ) -> impl Iterator<Item = Timestamp> + 'a {
        days.take(DAYS).filter(|&day| self.includes(day)).filter_map(|day| {
            // A time that the clock skips comes later by as much as it skips. Of a time
            // that comes twice, the first one counts.
            let time = day.at(self.time.hour as i8, self.time.minute as i8, 0, 0);
            Some(time.to_zoned_datetime(zone.clone()).ok()?.timestamp())
        })
    }

    fn includes(&self, day: Date) -> bool {
        match self.frequency {
            Frequency::Off => false,
            Frequency::Daily => true,
            Frequency::Weekly => day.weekday().to_monday_zero_offset() == self.weekday as i8,
            // The 31st is the last day of every month.
            Frequency::Monthly => {
                day.day() == i8::min(self.day_of_month as i8, day.days_in_month())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Without a database of time zones, so the tests work everywhere.
    fn zone(posix: &str) -> TimeZone {
        TimeZone::posix(posix).unwrap()
    }

    fn new_york() -> TimeZone {
        zone("EST5EDT,M3.2.0,M11.1.0")
    }

    fn schedule(frequency: Frequency, time: &str) -> Schedule {
        Schedule { frequency, time: time.parse().unwrap(), ..Schedule::default() }
    }

    fn at(text: &str, zone: &TimeZone) -> Timestamp {
        text.parse::<jiff::civil::DateTime>()
            .unwrap()
            .to_zoned_datetime(zone.clone())
            .unwrap()
            .timestamp()
    }

    fn local(time: Timestamp, zone: &TimeZone) -> String {
        time.to_zoned_datetime(zone.clone()).strftime("%Y-%m-%d %H:%M").to_string()
    }

    /// The next `count` runs after `start`, in local time. Also checks that `latest`
    /// agrees with every one of them.
    fn runs(schedule: &Schedule, start: &str, zone: &TimeZone, count: usize) -> Vec<String> {
        let mut now = at(start, zone);
        let second = 1.second();
        (0..count)
            .map(|_| {
                let next = schedule.next(now, zone).unwrap();
                assert!(next > now);
                assert_eq!(schedule.latest(next, zone), Some(next));
                assert!(schedule.latest(next - second, zone) < Some(next));
                assert_eq!(schedule.latest(next + second, zone), Some(next));
                now = next;
                local(next, zone)
            })
            .collect()
    }

    #[test]
    fn every_day() {
        let daily = schedule(Frequency::Daily, "10:00");
        assert_eq!(
            runs(&daily, "2026-12-30T10:00", &TimeZone::UTC, 3),
            ["2026-12-31 10:00", "2027-01-01 10:00", "2027-01-02 10:00"],
            "exactly at the time, the next one is tomorrow"
        );
        assert_eq!(runs(&daily, "2026-12-30T09:59:59", &TimeZone::UTC, 1), ["2026-12-30 10:00"]);
        let midnight = schedule(Frequency::Daily, "00:00");
        assert_eq!(
            runs(&midnight, "2028-02-28T12:00", &TimeZone::UTC, 2),
            ["2028-02-29 00:00", "2028-03-01 00:00"]
        );
    }

    #[test]
    fn once_a_week() {
        for (weekday, first) in Weekday::ALL.into_iter().zip([28, 29, 30, 31, 25, 26, 27]) {
            // 2026-12-24 is a Thursday, and its 10:00 is over.
            let weekly = Schedule { weekday, ..schedule(Frequency::Weekly, "10:00") };
            let expected = format!("2026-12-{first} 10:00");
            assert_eq!(runs(&weekly, "2026-12-24T10:00", &TimeZone::UTC, 1), [expected]);
        }
        let weekly = schedule(Frequency::Weekly, "10:00");
        assert_eq!(
            runs(&weekly, "2026-12-24T10:00", &TimeZone::UTC, 3),
            ["2026-12-28 10:00", "2027-01-04 10:00", "2027-01-11 10:00"]
        );
    }

    #[test]
    fn once_a_month_whatever_its_length() {
        let on = |day_of_month| Schedule { day_of_month, ..schedule(Frequency::Monthly, "08:15") };
        assert_eq!(
            runs(&on(31), "2027-01-01T00:00", &TimeZone::UTC, 5),
            [
                "2027-01-31 08:15",
                "2027-02-28 08:15",
                "2027-03-31 08:15",
                "2027-04-30 08:15",
                "2027-05-31 08:15"
            ]
        );
        assert_eq!(
            runs(&on(29), "2028-01-30T00:00", &TimeZone::UTC, 2),
            ["2028-02-29 08:15", "2028-03-29 08:15"]
        );
        assert_eq!(
            runs(&on(1), "2026-12-01T08:15", &TimeZone::UTC, 2),
            ["2027-01-01 08:15", "2027-02-01 08:15"]
        );
    }

    #[test]
    fn the_clock_on_the_wall_counts_when_it_changes() {
        let zone = new_york();
        // Forward on 2027-03-14, back on 2027-11-07, both at 02:00.
        let daily = schedule(Frequency::Daily, "10:00");
        for start in ["2027-03-13T10:00", "2027-11-06T10:00"] {
            for run in runs(&daily, start, &zone, 3) {
                assert!(run.ends_with(" 10:00"), "{run}");
            }
        }
        let before = at("2027-03-13T10:00", &zone);
        let next = daily.next(before, &zone).unwrap();
        assert_eq!(next.as_second() - before.as_second(), 23 * 3600);
    }

    #[test]
    fn a_skipped_time_runs_later_that_day_and_a_repeated_one_only_once() {
        let zone = new_york();
        assert_eq!(
            runs(&schedule(Frequency::Daily, "02:30"), "2027-03-13T12:00", &zone, 2),
            ["2027-03-14 03:30", "2027-03-15 02:30"]
        );
        let twice = schedule(Frequency::Daily, "01:30");
        assert_eq!(
            runs(&twice, "2027-11-06T12:00", &zone, 2),
            ["2027-11-07 01:30", "2027-11-08 01:30"]
        );
        let first = twice.next(at("2027-11-06T12:00", &zone), &zone).unwrap();
        let second = twice.next(first, &zone).unwrap();
        assert_eq!(second.as_second() - first.as_second(), 25 * 3600);
        // In the hour that comes twice.
        assert_eq!(twice.latest(first + 1.hour(), &zone), Some(first));
    }

    #[test]
    fn off_is_never() {
        let off = schedule(Frequency::Off, "10:00");
        assert_eq!(off.next(Timestamp::UNIX_EPOCH, &TimeZone::UTC), None);
        assert_eq!(off.latest(Timestamp::UNIX_EPOCH, &TimeZone::UTC), None);
        // No panic at the end of time either.
        let daily = schedule(Frequency::Daily, "10:00");
        assert_eq!(daily.next(Timestamp::MAX, &TimeZone::UTC), None);
        assert_eq!(daily.latest(Timestamp::MIN, &TimeZone::UTC), None);
    }

    #[test]
    fn times_are_checked() {
        for (text, expected) in [("9:05", "09:05"), ("00:00", "00:00"), ("23:59", "23:59")] {
            assert_eq!(text.parse::<TimeOfDay>().unwrap().to_string(), expected);
        }
        for wrong in ["24:00", "12:60", "12", "", ":", "1:2:3", "+1:00", " 1:00", "012:00"] {
            assert!(wrong.parse::<TimeOfDay>().is_err(), "{wrong}");
        }
    }
}
