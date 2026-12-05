//! Sleep and wake hours: per weekday, the hour the rabbit wakes and the
//! hour it goes to sleep, in its own time zone. A bedtime earlier than
//! (or equal to) the wake-up hour is after midnight: Friday's 01:00 is
//! the night from Friday to Saturday. A hand on it ("sleep now", "wake
//! now") holds until the next change the week would have made.
//!
//! Pure: every answer is computed from an instant given, so the tests run
//! the week on a fake clock.

use jiff::{Timestamp, ToSpan, civil::Date, tz::TimeZone};
use serde::{Deserialize, Serialize};

/// An hour of the day, `HH:MM`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct HourMinute {
    pub h: u8,
    pub m: u8,
}

impl HourMinute {
    pub const fn new(h: u8, m: u8) -> Self {
        Self { h, m }
    }

    /// This hour on `date`, in `tz` (a time a DST change skips is moved
    /// past the gap, a time it repeats is its first occurrence).
    pub fn on(self, date: Date, tz: &TimeZone) -> Option<Timestamp> {
        date.at(self.h as i8, self.m as i8, 0, 0)
            .to_zoned_datetime(tz.clone())
            .ok()
            .map(|z| z.timestamp())
    }
}

impl TryFrom<String> for HourMinute {
    type Error = &'static str;
    fn try_from(s: String) -> Result<Self, Self::Error> {
        let (h, m) = s.split_once(':').ok_or("hour_shape")?;
        let (h, m) = (
            h.parse::<u8>().map_err(|_| "hour_shape")?,
            m.parse::<u8>().map_err(|_| "hour_shape")?,
        );
        if h > 23 || m > 59 {
            return Err("hour_shape");
        }
        Ok(Self { h, m })
    }
}

impl From<HourMinute> for String {
    fn from(t: HourMinute) -> String {
        format!("{:02}:{:02}", t.h, t.m)
    }
}

/// One day: when it wakes, when it goes to sleep.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Day {
    pub wake: HourMinute,
    pub sleep: HourMinute,
}

/// A hand on it: asleep or awake, until the week's next change (or until
/// the other gesture, when the week is off).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hold {
    pub asleep: bool,
    /// Seconds since the epoch; `None` holds until the next gesture.
    pub until: Option<i64>,
}

/// The sleep service's settings: Monday first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Week {
    pub days: [Day; 7],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hold: Option<Hold>,
}

impl Default for Week {
    /// Up at 7:30 on weekdays, 9:00 at the weekend; asleep at 22:00, at
    /// 23:00 on Friday and Saturday nights.
    fn default() -> Self {
        let day = |wake: (u8, u8), sleep: (u8, u8)| Day {
            wake: HourMinute::new(wake.0, wake.1),
            sleep: HourMinute::new(sleep.0, sleep.1),
        };
        Week {
            days: [
                day((7, 30), (22, 0)),
                day((7, 30), (22, 0)),
                day((7, 30), (22, 0)),
                day((7, 30), (22, 0)),
                day((7, 30), (23, 0)),
                day((9, 0), (23, 0)),
                day((9, 0), (22, 0)),
            ],
            hold: None,
        }
    }
}

/// A change the week makes: at `at`, asleep or awake.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Change {
    pub at: Timestamp,
    pub asleep: bool,
}

impl Week {
    fn day(&self, date: Date) -> Day {
        self.days[date.weekday().to_monday_zero_offset() as usize]
    }

    /// The changes whose day starts in `from ..= to` (dates in `tz`).
    fn changes(&self, from: Date, to: Date, tz: &TimeZone) -> Vec<Change> {
        let mut out = Vec::new();
        let mut date = from;
        while date <= to {
            let day = self.day(date);
            if let Some(at) = day.wake.on(date, tz) {
                out.push(Change { at, asleep: false });
            }
            // a bedtime not after the wake-up hour is the next morning's
            let bed = if day.sleep > day.wake {
                Some(date)
            } else {
                date.tomorrow().ok()
            };
            if let Some(at) = bed.and_then(|d| day.sleep.on(d, tz)) {
                out.push(Change { at, asleep: true });
            }
            match date.tomorrow() {
                Ok(next) => date = next,
                Err(_) => break,
            }
        }
        out.sort_by_key(|c| c.at);
        out
    }

    /// Whether the week has it asleep at `now` (no hand on it).
    pub fn scheduled_asleep(&self, now: Timestamp, tz: &TimeZone) -> bool {
        let today = now.to_zoned_datetime(tz.clone()).date();
        let from = today.checked_sub(2.days()).unwrap_or(today);
        self.changes(from, today, tz)
            .into_iter()
            .rfind(|c| c.at <= now)
            .is_some_and(|c| c.asleep)
    }

    /// The week's next change after `now`, if the week has any.
    pub fn next_change(&self, now: Timestamp, tz: &TimeZone) -> Option<Change> {
        let today = now.to_zoned_datetime(tz.clone()).date();
        let from = today.yesterday().unwrap_or(today);
        let to = today.checked_add(8.days()).unwrap_or(today);
        let asleep = self.scheduled_asleep(now, tz);
        self.changes(from, to, tz)
            .into_iter()
            .find(|c| c.at > now && c.asleep != asleep)
    }

    /// The hand on it, while it holds.
    pub fn live_hold(&self, now: Timestamp) -> Option<Hold> {
        self.hold
            .filter(|h| h.until.is_none_or(|until| now.as_second() < until))
    }
}

/// Whether the rabbit sleeps at `now`: a hand on it first, else the week
/// when the service is on, else awake.
pub fn asleep(week: &Week, enabled: bool, now: Timestamp, tz: &TimeZone) -> bool {
    if let Some(hold) = week.live_hold(now) {
        return hold.asleep;
    }
    enabled && week.scheduled_asleep(now, tz)
}

/// The hand a "sleep now" (`asleep`) or "wake now" puts on it: until the
/// week would have changed it anyway, or until the next gesture.
pub fn hold(week: &Week, enabled: bool, asleep: bool, now: Timestamp, tz: &TimeZone) -> Hold {
    let until = enabled
        .then(|| {
            // the next time the week itself says what the gesture said
            let today = now.to_zoned_datetime(tz.clone()).date();
            let to = today.checked_add(8.days()).unwrap_or(today);
            week.changes(today, to, tz)
                .into_iter()
                .find(|c| c.at > now && c.asleep != asleep)
                .map(|c| c.at.as_second())
        })
        .flatten();
    Hold { asleep, until }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paris() -> TimeZone {
        TimeZone::get("Europe/Paris").expect("tzdb has Paris")
    }

    /// A local time in Paris, as an instant.
    fn at(date: &str, time: &str) -> Timestamp {
        let s = format!("{date}T{time}[Europe/Paris]");
        s.parse::<jiff::ZonedDateTime>().expect("zoned").timestamp()
    }

    #[test]
    fn the_default_week_sleeps_at_night() {
        let w = Week::default();
        let tz = paris();
        // 2026-12-07 is a Monday
        assert!(w.scheduled_asleep(at("2026-12-07", "03:00"), &tz));
        assert!(!w.scheduled_asleep(at("2026-12-07", "07:30"), &tz));
        assert!(!w.scheduled_asleep(at("2026-12-07", "21:59"), &tz));
        assert!(w.scheduled_asleep(at("2026-12-07", "22:00"), &tz));
        // Friday night lasts until 23:00, Saturday morning until 9:00
        assert!(!w.scheduled_asleep(at("2026-12-11", "22:30"), &tz));
        assert!(w.scheduled_asleep(at("2026-12-12", "08:30"), &tz));
        assert!(!w.scheduled_asleep(at("2026-12-12", "09:00"), &tz));
    }

    #[test]
    fn a_bedtime_after_midnight_belongs_to_the_evening_before() {
        let mut w = Week::default();
        // Friday: up at 7:00, to bed at 1:30 (Saturday morning)
        w.days[4] = Day {
            wake: HourMinute::new(7, 0),
            sleep: HourMinute::new(1, 30),
        };
        let tz = paris();
        assert!(!w.scheduled_asleep(at("2026-12-11", "23:59"), &tz));
        assert!(!w.scheduled_asleep(at("2026-12-12", "01:29"), &tz));
        assert!(w.scheduled_asleep(at("2026-12-12", "01:30"), &tz));
        assert!(w.scheduled_asleep(at("2026-12-12", "08:59"), &tz));
        // and Thursday night was an ordinary one
        assert!(w.scheduled_asleep(at("2026-12-11", "06:59"), &tz));
        assert!(!w.scheduled_asleep(at("2026-12-11", "07:00"), &tz));
    }

    #[test]
    fn every_weekday_has_its_own_hours() {
        let mut w = Week::default();
        for (i, d) in w.days.iter_mut().enumerate() {
            *d = Day {
                wake: HourMinute::new(6 + i as u8, 0),
                sleep: HourMinute::new(20, 0),
            };
        }
        let tz = paris();
        // Monday 2026-12-07 … Sunday 2026-12-13: awake from 6:00, 7:00, … 12:00
        for (i, date) in [
            "2026-12-07",
            "2026-12-08",
            "2026-12-09",
            "2026-12-10",
            "2026-12-11",
            "2026-12-12",
            "2026-12-13",
        ]
        .iter()
        .enumerate()
        {
            let wake = format!("{:02}:00", 6 + i);
            let before = format!("{:02}:59", 5 + i);
            assert!(
                w.scheduled_asleep(at(date, &before), &tz),
                "{date} {before}"
            );
            assert!(!w.scheduled_asleep(at(date, &wake), &tz), "{date} {wake}");
        }
    }

    #[test]
    fn the_next_change_crosses_midnight_and_weekends() {
        let w = Week::default();
        let tz = paris();
        let next = w.next_change(at("2026-12-11", "23:30"), &tz).expect("one");
        assert_eq!(
            next,
            Change {
                at: at("2026-12-12", "09:00"),
                asleep: false
            }
        );
        let next = w.next_change(at("2026-12-12", "12:00"), &tz).expect("one");
        assert_eq!(
            next,
            Change {
                at: at("2026-12-12", "23:00"),
                asleep: true
            }
        );
    }

    #[test]
    fn hours_follow_the_clock_across_a_dst_change() {
        let w = Week::default();
        let tz = paris();
        // 2027-03-28: Paris moves from UTC+1 to UTC+2 at 2:00 (a Sunday)
        assert!(w.scheduled_asleep(at("2027-03-28", "08:59"), &tz));
        assert!(!w.scheduled_asleep(at("2027-03-28", "09:00"), &tz));
        // a wake-up hour the change skips still happens, just after the gap
        let mut w2 = w.clone();
        w2.days[6].wake = HourMinute::new(2, 30);
        assert!(!w2.scheduled_asleep(at("2027-03-28", "03:30"), &tz));
    }

    #[test]
    fn a_hand_on_it_holds_until_the_week_agrees() {
        let w = Week::default();
        let tz = paris();
        let evening = at("2026-12-07", "20:00");
        let h = hold(&w, true, true, evening, &tz);
        // asleep now, until the morning, when the week wakes it anyway
        assert_eq!(h.until, Some(at("2026-12-08", "07:30").as_second()));
        let held = Week {
            hold: Some(h),
            ..w.clone()
        };
        assert!(asleep(&held, true, evening, &tz));
        assert!(asleep(&held, true, at("2026-12-08", "07:29"), &tz));
        assert!(!asleep(&held, true, at("2026-12-08", "07:30"), &tz));
        // woken at night: awake until the next bedtime
        let h = hold(&w, true, false, at("2026-12-08", "02:00"), &tz);
        assert_eq!(h.until, Some(at("2026-12-08", "22:00").as_second()));
        // the week off: the gesture holds until the other one
        let h = hold(&w, false, true, evening, &tz);
        assert_eq!(h.until, None);
        let held = Week {
            hold: Some(h),
            ..w.clone()
        };
        assert!(asleep(&held, false, at("2027-01-01", "12:00"), &tz));
        // the week off and no hand: awake
        assert!(!asleep(&w, false, at("2026-12-08", "03:00"), &tz));
    }

    #[test]
    fn hours_are_read_and_written_as_typed() {
        let d: Day = serde_json::from_str(r#"{"wake":"07:05","sleep":"23:45"}"#).unwrap();
        assert_eq!(d.wake, HourMinute::new(7, 5));
        assert_eq!(
            serde_json::to_string(&d).unwrap(),
            r#"{"wake":"07:05","sleep":"23:45"}"#
        );
        for bad in [r#""24:00""#, r#""7""#, r#""07:60""#, r#""a:b""#] {
            assert!(serde_json::from_str::<HourMinute>(bad).is_err(), "{bad}");
        }
    }
}
