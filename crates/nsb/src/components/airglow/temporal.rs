// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
use super::climatology::ClimatologyCell;
use crate::evaluator::HorizontalTarget;
use crate::time_range::{civil_time, tt_mjd_to_utc_time, utc_time_to_tt_mjd};
use crate::units::angular::Degrees;
use crate::Result;
use chrono::{Datelike, NaiveDateTime, TimeDelta, Timelike};
use siderust::coordinates::centers::Geodetic;
use siderust::coordinates::frames::ECEF;
use siderust::time::{Interval as TimePeriod, ModifiedJulianDate};
use tempoch::{Time, UTC};

/// Airglow is evaluated while the Sun is lower than this.
///
/// The climatologies of PALACE cover solar zenith angles of 100° and more (Noll et al.
/// 2025, Sects. 2 and 6.2). In astronomical twilight the airglow is that of the night.
pub(crate) const HIGHEST_SUN: Degrees = Degrees::new(-10.0);

/// Month and hour of the night in the climatology of PALACE.
///
/// PALACE's climatology was fitted at Cerro Paranal. For arbitrary-location
/// planning, NSB transfers that climatology by local mean solar clock: the
/// observer's local solar month/hour selects the equivalent PALACE cell. This is
/// an explicit spatial-transfer assumption, not evidence that PALACE was fitted
/// at the observer longitude. The hours cover 18:00..06:00; night samples outside
/// that interval use the nearest one.
pub(crate) fn palace_climatology_cell(
    civil: NaiveDateTime,
    location: Geodetic<ECEF>,
) -> ClimatologyCell {
    let local = civil + local_mean_solar_offset(location);
    let hour = match local.hour() {
        evening @ 18.. => evening - 17,
        morning @ ..6 => morning + 7,
        6..12 => 12,
        12..18 => 1,
    };
    ClimatologyCell::new(local.month(), hour)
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
        Ok(civil_time(tt_mjd_to_utc_time(edge))? + offset)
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

/// How far the mean solar clock of a place is ahead of UTC.
pub(crate) fn local_mean_solar_offset(location: Geodetic<ECEF>) -> TimeDelta {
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

        let expected = [(greenwich, 5), (east_30, 7)];
        for (place, hour) in expected {
            let cell = palace_climatology_cell(civil, place);
            assert_eq!(cell, ClimatologyCell::new(9, hour));
        }
    }

    #[test]
    fn every_hour_of_the_day_has_a_climatology_hour() {
        let greenwich = Geodetic::new_raw(Degrees::new(0.0), Degrees::new(0.0), Meters::new(0.0));
        let expected = [
            7, 8, 9, 10, 11, 12, 12, 12, 12, 12, 12, 12, 1, 1, 1, 1, 1, 1, 1, 2, 3, 4, 5, 6,
        ];
        for (hour, expected) in (0..).zip(expected) {
            let day = chrono::NaiveDate::from_ymd_opt(2026, 3, 9).unwrap();
            let civil = day.and_hms_opt(hour, 59, 59).unwrap();
            let cell = palace_climatology_cell(civil, greenwich);
            assert_eq!(cell, ClimatologyCell::new(3, expected), "{hour}");
        }
    }
}
