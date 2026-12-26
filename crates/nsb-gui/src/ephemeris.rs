// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Sun and Moon positions for one site, in plain degrees.

use crate::model::{library_time, Site};
use chrono::{DateTime, NaiveDate, Utc};
use siderust::bodies::{Moon, Sun};
use siderust::ephemeris::Vsop87Ephemeris;
use siderust::event::lunar::phase::moon_phase_geocentric;
use siderust::qtty::Kilometer;
use siderust::time::JulianDate;
use std::ops::RangeInclusive;
use tempoch::{ModifiedJulianDate, DELTA_T_PREDICTION_HORIZON_MJD, JD, TT, UTC};

/// Sun altitude that starts astronomical night.
pub const ASTRONOMICAL_NIGHT: f64 = -18.0;

/// Evenings whose whole night can be computed.
///
/// UTC starts in 1961, and the rotation of the Earth is only predicted some years
/// ahead. A night ends up to two days after its date, and NSB needs more than
/// three days of predictions after that.
pub fn supported_nights() -> RangeInclusive<NaiveDate> {
    let predictions_end = ModifiedJulianDate::<UTC>::try_new(DELTA_T_PREDICTION_HORIZON_MJD)
        .ok()
        .and_then(|end| end.to_chrono())
        .expect("the built-in predictions end on a calendar date")
        .date_naive();
    let first = NaiveDate::from_ymd_opt(1961, 1, 2).expect("valid date");
    first..=predictions_end - chrono::Days::new(6)
}

pub fn julian_date(time: DateTime<Utc>) -> JulianDate {
    library_time(time).to::<TT>().to::<JD>()
}

pub fn sun_alt_az(site: &Site, time: DateTime<Utc>) -> (f64, f64) {
    let position = Sun::get_horizontal::<Kilometer>(julian_date(time), site.observer());
    (position.alt().value(), position.az().value())
}

pub fn moon_alt_az(site: &Site, time: DateTime<Utc>) -> (f64, f64) {
    let position = Moon::get_horizontal::<Kilometer>(julian_date(time), site.observer());
    (position.alt().value(), position.az().value())
}

/// Illuminated fraction of the lunar disc, `0..=1`.
pub fn moon_illumination(time: DateTime<Utc>) -> f64 {
    moon_phase_geocentric::<Vsop87Ephemeris>(julian_date(time))
        .illuminated_fraction
        .value()
}

pub fn is_astronomical_night(site: &Site, time: DateTime<Utc>) -> bool {
    sun_alt_az(site, time).0 < ASTRONOMICAL_NIGHT
}
