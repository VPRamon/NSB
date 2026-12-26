// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Clock times in the time zone that the user has chosen.

use chrono::{DateTime, Duration, FixedOffset, Local, NaiveDateTime, NaiveTime, Offset, Utc};

/// Time zone of every clock time shown or typed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Zone {
    #[default]
    Utc,
    /// The zone of this computer, with its changes during the year.
    Computer,
    Offset(FixedOffset),
}

impl Zone {
    pub fn offset(self, time: DateTime<Utc>) -> FixedOffset {
        match self {
            Self::Utc => Utc.fix(),
            Self::Computer => time.with_timezone(&Local).offset().fix(),
            Self::Offset(offset) => offset,
        }
    }

    /// `UTC` or `UTC+01:00`, as it applies at `time`.
    pub fn name(self, time: DateTime<Utc>) -> String {
        let offset = self.offset(time);
        if offset == Utc.fix() {
            "UTC".into()
        } else {
            format!("UTC{offset}")
        }
    }

    /// `03:15`.
    pub fn clock(self, time: DateTime<Utc>) -> String {
        self.show(time, "%H:%M")
    }

    /// `2026-12-24 03:15:00`.
    pub fn date_and_clock(self, time: DateTime<Utc>) -> String {
        self.show(time, "%Y-%m-%d %H:%M:%S")
    }

    fn show(self, time: DateTime<Utc>, format: &str) -> String {
        time.with_timezone(&self.offset(time))
            .format(format)
            .to_string()
    }

    /// The first instant when the clocks of this zone show `local`.
    ///
    /// `None` if they skip it, as they do when summer time starts.
    pub fn instant(self, local: NaiveDateTime) -> Option<DateTime<Utc>> {
        instants(local, |time| self.offset(time)).next()
    }

    /// The first instant in the 24 hours from `start` when the clocks show `clock`.
    pub fn instant_after(self, start: DateTime<Utc>, clock: NaiveTime) -> Option<DateTime<Utc>> {
        instant_after(start, clock, |time| self.offset(time))
    }
}

/// The instants when the clocks show `local`, in order.
///
/// There is none if summer time skips it and there are two if winter time repeats it.
fn instants(
    local: NaiveDateTime,
    offset: impl Fn(DateTime<Utc>) -> FixedOffset,
) -> impl Iterator<Item = DateTime<Utc>> {
    // The offset is one of those in force shortly before and after.
    let mut candidates = [-1, 1].map(|day| {
        let near = offset(local.and_utc() + Duration::days(day));
        let time = local.and_utc() - Duration::seconds(near.local_minus_utc().into());
        (time, near)
    });
    candidates.sort_by_key(|(time, _)| *time);
    candidates
        .into_iter()
        .filter(move |(time, assumed)| offset(*time) == *assumed)
        .map(|(time, _)| time)
}

fn instant_after(
    start: DateTime<Utc>,
    clock: NaiveTime,
    offset: impl Fn(DateTime<Utc>) -> FixedOffset,
) -> Option<DateTime<Utc>> {
    // The date of a zone and that of UTC can be one day apart.
    (-1..=2)
        .filter_map(|day| start.date_naive().checked_add_signed(Duration::days(day)))
        .flat_map(|date| instants(date.and_time(clock), &offset))
        .find(|time| (start..start + Duration::days(1)).contains(time))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hours(hours: i32) -> FixedOffset {
        FixedOffset::east_opt(hours * 3600).unwrap()
    }

    fn local(text: &str) -> NaiveDateTime {
        text.parse().unwrap()
    }

    /// Central Europe around the changes of 2026.
    fn europe(time: DateTime<Utc>) -> FixedOffset {
        let summer = "2026-03-29T01:00:00Z".parse::<DateTime<Utc>>().unwrap()
            ..="2026-10-25T00:59:59Z".parse().unwrap();
        hours(if summer.contains(&time) { 2 } else { 1 })
    }

    #[test]
    fn clocks_follow_the_zone() {
        let time = "2026-12-24T22:15:30Z".parse().unwrap();
        assert_eq!(Zone::Utc.clock(time), "22:15");
        assert_eq!(Zone::Utc.name(time), "UTC");
        let india = Zone::Offset(FixedOffset::east_opt(19_800).unwrap());
        assert_eq!(india.date_and_clock(time), "2026-12-25 03:45:30");
        assert_eq!(india.name(time), "UTC+05:30");
        assert_eq!(Zone::Offset(hours(-3)).name(time), "UTC-03:00");
        assert_eq!(Zone::Offset(hours(0)).name(time), "UTC");
    }

    #[test]
    fn every_zone_reads_back_what_it_shows() {
        for zone in [Zone::Utc, Zone::Computer, Zone::Offset(hours(-3))] {
            let time = "2026-06-24T04:15:00Z".parse().unwrap();
            let shown = zone.date_and_clock(time).replace(' ', "T");
            assert_eq!(zone.instant(local(&shown)), Some(time), "{zone:?}");
        }
    }

    #[test]
    fn summer_time_skips_one_hour_and_repeats_another() {
        let at = |text| {
            instants(local(text), europe)
                .next()
                .map(|time| time.to_rfc3339())
        };
        let utc = |text: &str| Some(text.to_owned());
        assert_eq!(at("2026-03-29T01:59:59"), utc("2026-03-29T00:59:59+00:00"));
        assert_eq!(at("2026-03-29T02:30:00"), None);
        assert_eq!(at("2026-03-29T03:00:00"), utc("2026-03-29T01:00:00+00:00"));
        // 02:30 comes twice: at 00:30 and at 01:30 UTC.
        assert_eq!(at("2026-10-25T02:30:00"), utc("2026-10-25T00:30:00+00:00"));
        assert_eq!(at("2026-10-25T03:00:00"), utc("2026-10-25T02:00:00+00:00"));
    }

    #[test]
    fn a_repeated_time_is_the_one_inside_the_day() {
        let first = |start: &str, clock: &str| {
            instant_after(start.parse().unwrap(), clock.parse().unwrap(), europe)
                .map(|time| time.to_rfc3339())
        };
        let utc = |text: &str| Some(text.to_owned());
        // Both 02:30 are in the day, only the second one, and only the first one.
        let half_past_two = [
            ("2026-10-24T12:00:00Z", "2026-10-25T00:30:00+00:00"),
            ("2026-10-25T00:40:00Z", "2026-10-25T01:30:00+00:00"),
            ("2026-10-24T01:00:00Z", "2026-10-25T00:30:00+00:00"),
        ];
        for (start, expected) in half_past_two {
            assert_eq!(first(start, "02:30:00"), utc(expected), "{start}");
        }
        // Summer time starts and skips it.
        assert_eq!(first("2026-03-28T12:00:00Z", "02:30:00"), None);
    }
}
