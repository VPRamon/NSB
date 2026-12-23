// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Sun and Moon positions for one site, in plain degrees.

use crate::model::{library_time, Site};
use chrono::{DateTime, Utc};
use siderust::bodies::{Moon, Sun};
use siderust::ephemeris::Vsop87Ephemeris;
use siderust::event::lunar::phase::moon_phase_geocentric;
use siderust::qtty::Kilometer;
use siderust::time::JulianDate;
use tempoch::{JD, TT};

/// Sun altitude that starts astronomical night.
pub const ASTRONOMICAL_NIGHT: f64 = -18.0;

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
