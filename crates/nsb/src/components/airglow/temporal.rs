// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
use crate::evaluator::HorizontalTarget;
use crate::time_range::civil_time;
use crate::units::angular::Degrees;
use crate::Result;
use chrono::{Datelike, NaiveDateTime, TimeDelta, Timelike};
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
    civil: NaiveDateTime,
    location: Geodetic<ECEF>,
) -> (u32, usize) {
    let dt = civil + local_mean_solar_offset(location);
    let hour = dt.hour();
    let bin = match hour {
        18..=23 => (hour - 17) as usize,
        0..=5 => (hour + 7) as usize,
        6..=11 => 12,
        12..=17 => 1,
        _ => unreachable!("chrono hour is always 0..=23"),
    };
    (dt.month(), bin)
}

/// Return every local-mean-solar hour boundary strictly inside a TT window.
///
/// PALACE selects a discrete climatology row from calendar month and local
/// mean solar hour. Threshold scans must therefore treat these boundaries as
/// potential discontinuities.
pub(crate) fn palace_climatology_boundaries_for_window(
    window: TimePeriod<ModifiedJulianDate>,
    location: Geodetic<ECEF>,
) -> Result<Vec<ModifiedJulianDate>> {
    let offset = local_mean_solar_offset(location);
    let local = |edge: ModifiedJulianDate| -> Result<NaiveDateTime> {
        Ok(civil_time(Time::<TT>::from(edge).to::<UTC>())? + offset)
    };
    let (start, end) = (local(window.start)?, local(window.end)?);
    let hour = start.date().and_hms_opt(start.hour(), 0, 0);
    let hour = hour.expect("the hour of a time of day");
    Ok((1..)
        .map(|i| hour + TimeDelta::hours(i))
        .take_while(|&boundary| boundary < end)
        .map(|boundary| Time::<UTC>::from_chrono((boundary - offset).and_utc()))
        .map(utc_time_to_tt_mjd)
        .collect())
}

/// Whether an observer sees the Sun low enough for airglow to be evaluated.
pub(crate) fn is_airglow_night(sun: HorizontalTarget) -> bool {
    sun.alt() < HIGHEST_SUN
}

fn utc_time_to_tt_mjd(time: Time<UTC>) -> ModifiedJulianDate {
    ModifiedJulianDate::from(time.to::<TT>().to::<MJD>())
}

/// How far the mean solar clock of a place is ahead of UTC.
fn local_mean_solar_offset(location: Geodetic<ECEF>) -> TimeDelta {
    TimeDelta::seconds((location.lon.value() / 15.0 * 3600.0).round() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use siderust::qtty::Meters;

    #[test]
    fn palace_planning_transfer_uses_observer_local_mean_solar_clock() {
        let civil = "2026-09-15T22:00:00".parse().unwrap();
        let greenwich = Geodetic::new_raw(Degrees::new(0.0), Degrees::new(0.0), Meters::new(0.0));
        let east_30 = Geodetic::new_raw(Degrees::new(30.0), Degrees::new(0.0), Meters::new(0.0));

        assert_eq!(palace_climatology_coordinates(civil, greenwich), (9, 5));
        assert_eq!(palace_climatology_coordinates(civil, east_30), (9, 7));
    }
}
