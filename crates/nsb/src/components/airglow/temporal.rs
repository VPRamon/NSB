// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
use crate::units::angular::Degrees;
use chrono::{Datelike, Timelike};
use siderust::bodies::Sun as SunBody;
use siderust::coordinates::centers::Geodetic;
use siderust::coordinates::frames::ECEF;
use siderust::event::altitude::{AltitudeEventsExt, AltitudeProvider, SearchOpts};
use siderust::qtty::{Days, Radian};
use siderust::time::{Interval as TimePeriod, ModifiedJulianDate, TT};
use tempoch::{Time, MJD, UTC};

pub(crate) const ASTRONOMICAL_TWILIGHT: Degrees = Degrees::new(-18.0);

/// How far outside a window its nights are followed.
///
/// The edges of a night do not belong to it, but an edge of the window may.
const NIGHT_MARGIN: Days = Days::new(1.0);

/// PALACE month and one-hour local-mean-solar-time bin for the planning proxy.
///
/// PALACE's climatology was fitted at Cerro Paranal. For arbitrary-location
/// planning, NSB transfers that climatology by local mean solar clock: the
/// observer's local solar month/hour selects the equivalent PALACE bin. This is
/// an explicit spatial-transfer assumption, not evidence that PALACE was fitted
/// at the observer longitude. Bins 1..=12 cover 18:00..06:00; astronomical-night
/// samples outside that interval use the nearest endpoint bin.
pub(crate) fn palace_climatology_coordinates(
    time: Time<UTC>,
    location: Geodetic<ECEF>,
) -> Option<(u32, usize)> {
    let dt = observer_local_mean_solar_datetime(time, location)?;
    let hour = dt.hour();
    let bin = match hour {
        18..=23 => (hour - 17) as usize,
        0..=5 => (hour + 7) as usize,
        6..=11 => 12,
        12..=17 => 1,
        _ => unreachable!("chrono hour is always 0..=23"),
    };
    Some((dt.month(), bin))
}

/// Return every local-mean-solar hour boundary strictly inside a TT window.
///
/// PALACE selects a discrete climatology row from calendar month and local
/// mean solar hour. Threshold scans must therefore treat these boundaries as
/// potential discontinuities.
pub(crate) fn palace_climatology_boundaries_for_window(
    window: TimePeriod<ModifiedJulianDate>,
    location: Geodetic<ECEF>,
) -> Vec<ModifiedJulianDate> {
    if window.start >= window.end {
        return Vec::new();
    }

    let start_utc = Time::<TT>::from(window.start).to::<UTC>();
    let end_utc = Time::<TT>::from(window.end).to::<UTC>();
    let Some(start_local) = observer_local_mean_solar_datetime(start_utc, location) else {
        return Vec::new();
    };
    let Some(end_local) = observer_local_mean_solar_datetime(end_utc, location) else {
        return Vec::new();
    };
    let Some(mut boundary_local) = start_local
        .with_minute(0)
        .and_then(|dt| dt.with_second(0))
        .and_then(|dt| dt.with_nanosecond(0))
    else {
        return Vec::new();
    };
    if boundary_local <= start_local {
        boundary_local += chrono::Duration::hours(1);
    }

    let offset_seconds = local_mean_solar_offset_seconds(location);
    let mut boundaries = Vec::new();
    while boundary_local < end_local {
        let boundary_utc =
            Time::<UTC>::from_chrono(boundary_local - chrono::Duration::seconds(offset_seconds));
        boundaries.push(utc_time_to_tt_mjd(boundary_utc));
        boundary_local += chrono::Duration::hours(1);
    }
    boundaries
}

/// Whether the Sun is low enough for airglow to be evaluated.
///
/// Siderust's event search solves for the edges of a night with this same
/// altitude.
pub(crate) fn is_astronomical_night(time: Time<UTC>, location: Geodetic<ECEF>) -> bool {
    SunBody.altitude_at(&location, utc_time_to_tt_mjd(time)) < ASTRONOMICAL_TWILIGHT.to::<Radian>()
}

pub(crate) fn is_astronomical_twilight(threshold: Degrees) -> bool {
    (threshold - ASTRONOMICAL_TWILIGHT).abs() <= Degrees::new(f64::EPSILON)
}

/// Astronomical nights that overlap a window, not clipped to it.
///
/// A night that is under way at an edge of the window extends beyond that edge.
pub(crate) fn astronomical_nights_for_window(
    window: TimePeriod<ModifiedJulianDate>,
    location: Geodetic<ECEF>,
) -> Vec<TimePeriod<ModifiedJulianDate>> {
    if window.start >= window.end {
        return Vec::new();
    }
    let search = TimePeriod::new(window.start - NIGHT_MARGIN, window.end + NIGHT_MARGIN);
    sun_below_threshold_periods(search, location, ASTRONOMICAL_TWILIGHT)
        .into_iter()
        .filter(|night| night.end > window.start && night.start < window.end)
        .collect()
}

/// Delegate solar-event discovery, exact validation, and fallback to Siderust.
pub(crate) fn sun_below_threshold_periods(
    window: TimePeriod<ModifiedJulianDate>,
    location: Geodetic<ECEF>,
    threshold: Degrees,
) -> Vec<TimePeriod<ModifiedJulianDate>> {
    SunBody.below_threshold(&location, window, threshold, SearchOpts::default())
}

fn utc_time_to_tt_mjd(time: Time<UTC>) -> ModifiedJulianDate {
    ModifiedJulianDate::from(time.to::<TT>().to::<MJD>())
}

fn local_mean_solar_offset_seconds(location: Geodetic<ECEF>) -> i64 {
    (location.lon.value() / 15.0 * 3600.0).round() as i64
}

fn observer_local_mean_solar_datetime(
    time: Time<UTC>,
    location: Geodetic<ECEF>,
) -> Option<chrono::DateTime<chrono::Utc>> {
    let dt = time.to_chrono()?;
    Some(dt + chrono::Duration::seconds(local_mean_solar_offset_seconds(location)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::units::angular::Degrees;
    use chrono::{TimeZone, Utc};
    use siderust::coordinates::centers::Geodetic;
    use siderust::coordinates::frames::ECEF;
    use siderust::qtty::Meters;

    fn utc(year: i32, month: u32, day: u32) -> Time<UTC> {
        Time::<UTC>::from_chrono(
            Utc.with_ymd_and_hms(year, month, day, 12, 0, 0)
                .single()
                .unwrap(),
        )
    }

    fn equator() -> Geodetic<ECEF> {
        Geodetic::new_raw(Degrees::new(0.0), Degrees::new(0.0), Meters::new(0.0))
    }

    fn cta_south() -> Geodetic<ECEF> {
        Geodetic::new_raw(
            Degrees::new(-70.3147),
            Degrees::new(-24.6834),
            Meters::new(2_147.0),
        )
    }

    fn period(start: (i32, u32, u32), days: i64) -> TimePeriod<ModifiedJulianDate> {
        let start = utc(start.0, start.1, start.2);
        let end =
            Time::<UTC>::from_chrono(start.to_chrono().unwrap() + chrono::Duration::days(days));
        TimePeriod::new(utc_time_to_tt_mjd(start), utc_time_to_tt_mjd(end))
    }

    /// The Sun crosses the threshold within one second of each edge found.
    fn assert_edges_match_the_solar_altitude(
        location: Geodetic<ECEF>,
        window: TimePeriod<ModifiedJulianDate>,
        threshold: Degrees,
    ) {
        let second = Days::new(1.0 / 86_400.0);
        let below = |time| SunBody.altitude_at(&location, time) < threshold.to::<Radian>();
        let periods = sun_below_threshold_periods(window, location, threshold);
        let mut edges = 0;
        for period in &periods {
            if period.start > window.start {
                assert!(!below(period.start - second) && below(period.start + second));
                edges += 1;
            }
            if period.end < window.end {
                assert!(below(period.end - second) && !below(period.end + second));
                edges += 1;
            }
        }
        assert!(edges > 0, "no edge of {threshold} to check");
    }

    #[test]
    fn palace_planning_transfer_uses_observer_local_mean_solar_clock() {
        let time = Time::<UTC>::from_chrono(
            Utc.with_ymd_and_hms(2026, 9, 15, 22, 0, 0)
                .single()
                .unwrap(),
        );
        let greenwich = Geodetic::new_raw(Degrees::new(0.0), Degrees::new(0.0), Meters::new(0.0));
        let east_30 = Geodetic::new_raw(Degrees::new(30.0), Degrees::new(0.0), Meters::new(0.0));

        assert_eq!(
            palace_climatology_coordinates(time, greenwich),
            Some((9, 5))
        );
        assert_eq!(palace_climatology_coordinates(time, east_30), Some((9, 7)));
    }

    #[test]
    fn edges_of_a_night_match_the_solar_altitude_at_one_instant() {
        for (location, window, threshold) in [
            (cta_south(), period((2026, 1, 1), 31), Degrees::new(-18.0)),
            (cta_south(), period((2026, 6, 1), 31), Degrees::new(0.0)),
            (equator(), period((2026, 3, 15), 20), Degrees::new(-12.0)),
            (equator(), period((2026, 12, 30), 5), Degrees::new(0.0)),
            (
                Geodetic::new_raw(
                    Degrees::new(18.9553),
                    Degrees::new(69.6492),
                    Meters::new(0.0),
                ),
                // The last nights of the season.
                period((2026, 3, 10), 40),
                Degrees::new(-18.0),
            ),
        ] {
            assert_edges_match_the_solar_altitude(location, window, threshold);
        }
    }

    #[test]
    fn nights_under_way_at_a_window_edge_extend_beyond_it() {
        let pole = Geodetic::new_raw(Degrees::new(0.0), Degrees::new(89.0), Meters::new(0.0));
        let hours = |hours: f64| Days::new(hours / 24.0);
        // Midnight at both sites: the first night has two edges, the second none.
        for (location, day) in [(equator(), (2026, 3, 20)), (pole, (2026, 12, 21))] {
            let midnight = period(day, 1).start + hours(12.0);
            let window = TimePeriod::new(midnight - hours(1.0), midnight + hours(1.0));
            let nights = astronomical_nights_for_window(window, location);
            assert_eq!(nights.len(), 1);
            assert!(nights[0].start < window.start && window.end < nights[0].end);
        }
        let noon = period((2026, 3, 20), 1).start;
        let daylight = TimePeriod::new(noon - hours(1.0), noon + hours(1.0));
        assert!(astronomical_nights_for_window(daylight, equator()).is_empty());
        assert!(astronomical_nights_for_window(TimePeriod::new(noon, noon), equator()).is_empty());
    }
}
