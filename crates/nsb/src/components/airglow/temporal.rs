// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
use crate::evaluator::HorizontalTarget;
use crate::units::angular::Degrees;
use chrono::{Datelike, Timelike};
use siderust::coordinates::centers::Geodetic;
use siderust::coordinates::frames::ECEF;
use siderust::time::{Interval as TimePeriod, ModifiedJulianDate, TT};
use tempoch::{Time, MJD, UTC};

/// Airglow is evaluated while the Sun is lower than this.
///
/// The climatologies of PALACE cover solar zenith angles of 100° and more (Noll et al.
/// 2025, Sects. 2 and 6.2). In astronomical twilight the airglow is that of the night.
pub(crate) const HIGHEST_SUN: Degrees = Degrees::new(-10.0);

/// PALACE month and one-hour local-mean-solar-time bin for the planning proxy.
///
/// PALACE's climatology was fitted at Cerro Paranal. For arbitrary-location
/// planning, NSB transfers that climatology by local mean solar clock: the
/// observer's local solar month/hour selects the equivalent PALACE bin. This is
/// an explicit spatial-transfer assumption, not evidence that PALACE was fitted
/// at the observer longitude. Bins 1..=12 cover 18:00..06:00; night samples outside
/// that interval use the nearest endpoint bin.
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

/// Whether an observer sees the Sun low enough for airglow to be evaluated.
pub(crate) fn is_airglow_night(sun: HorizontalTarget) -> bool {
    sun.alt() < HIGHEST_SUN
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
    use chrono::{TimeZone, Utc};
    use siderust::qtty::Meters;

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
}
