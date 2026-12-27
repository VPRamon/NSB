// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Zodiacal-light geometry: derive ecliptic coordinates and zenith distance
//! from observational inputs.
//!
//! # Ecliptic convention
//!
//! The target direction is converted to `EclipticMeanJ2000` (mean ecliptic
//! and equinox of J2000.0) using siderust's `TransformFrame`. The solar
//! longitude `λ_sun` is opposite to the heliocentric longitude of the Earth
//! (`Vsop87Ephemeris::earth_heliocentric`), in the same mean ecliptic of J2000.0.
//! Both quantities therefore share the same reference frame and can be directly
//! subtracted.
//!
//! # Distance to the Sun
//!
//! The brightness table holds for an observer at 1 au. The geometry carries the
//! distance between the Earth and the Sun, which scales it.
//!
//! # Output angles
//!
//! - `beta`: ecliptic latitude of the target, `β ∈ [−π/2, π/2]`.
//! - `delta_lambda`: `|λ_target − λ_sun|` folded into `[0, π]`. The Leinert
//!   table is symmetric about the anti-Sun point, so the full `[0, 2π)` range
//!   reduces to `[0, π]`.
//!
//! # Zenith distance
//!
//! The zenith distance follows from the altitude of the target. It is needed by
//! the Noll atmospheric extinction model. If no location is supplied
//! (exoatmospheric path), the zenith field is absent from the returned
//! [`ZodiacalGeometry`].

use crate::evaluator::{horizontal_direction, Target};
use crate::units::angular::{Degrees, Radians};
use siderust::coordinates::centers::Geodetic;
use siderust::coordinates::frames::{EclipticMeanJ2000, ECEF};
use siderust::coordinates::spherical::Direction as SphericalDirection;
use siderust::coordinates::transform::TransformFrame;
use siderust::ephemeris::{Ephemeris, Vsop87Ephemeris};
use siderust::qtty::{AstronomicalUnits, Radian};
use siderust::JulianDate;
use tempoch::{Time, UTC};

use crate::error::{NsbError, Result};

/// Position of the Sun at one instant. It is the same for every direction and observer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SunPosition {
    /// Geocentric longitude in the mean ecliptic of J2000.0.
    pub longitude: Radians,
    /// Distance from the Earth.
    pub distance: AstronomicalUnits,
}

impl SunPosition {
    /// The Sun is opposite to the heliocentric position of the Earth (VSOP87).
    pub(crate) fn at(jd: JulianDate) -> Self {
        let earth = Vsop87Ephemeris::earth_heliocentric(jd).to_spherical();
        Self {
            longitude: (earth.azimuth.to::<Radian>() + Radians::HALF_TURN).wrap_pos(),
            distance: earth.distance,
        }
    }
}

/// Zodiacal-light geometry derived from observational inputs.
#[derive(Debug, Clone, Copy)]
pub(super) struct ZodiacalGeometry {
    /// Ecliptic latitude of the target, in radians.
    pub beta: Radians,
    /// `|λ_target − λ_sun|` folded to `[0, π]`, in radians.
    pub delta_lambda: Radians,
    /// Distance between the Earth and the Sun.
    pub sun_distance: AstronomicalUnits,
    /// Target zenith distance, in degrees. Present only when a location is
    /// provided (observed path); `None` for the exoatmospheric path.
    pub zenith: Option<Degrees>,
}

/// Compute zodiacal geometry from a UTC time, observer location, and
/// equatorial target direction. Also computes zenith distance for the target.
pub(super) fn compute_observed(
    time: Time<UTC>,
    location: Geodetic<ECEF>,
    target: Target,
) -> Result<ZodiacalGeometry> {
    compute_observed_with_sun(time, location, target, SunPosition::at(to_jd(time)))
}

pub(super) fn compute_observed_with_sun(
    time: Time<UTC>,
    location: Geodetic<ECEF>,
    target: Target,
    sun: SunPosition,
) -> Result<ZodiacalGeometry> {
    let jd = to_jd(time);
    let (beta, delta_lambda) = ecliptic_geometry_with_longitude(target, sun.longitude)?;
    let alt = horizontal_direction(target, &location, jd).alt();
    let zenith = Degrees::new(90.0) - alt;
    Ok(ZodiacalGeometry {
        beta,
        delta_lambda,
        sun_distance: sun.distance,
        zenith: Some(zenith),
    })
}

fn ecliptic_geometry_with_longitude(
    target: Target,
    lambda_sun: Radians,
) -> Result<(Radians, Radians)> {
    let ecl: SphericalDirection<EclipticMeanJ2000> = target.to_frame();
    let beta = ecl.lat().to::<Radian>();
    let ecliptic_lon = ecl.lon().to::<Radian>();
    let delta_lambda = ecliptic_lon.abs_separation(lambda_sun);
    if !beta.is_finite() {
        return Err(NsbError::OutOfRange(format!(
            "computed ecliptic latitude β={} rad is not finite",
            beta.value()
        )));
    }
    if !delta_lambda.is_finite() {
        return Err(NsbError::OutOfRange(format!(
            "computed Δλ={} rad is not finite",
            delta_lambda.value()
        )));
    }
    Ok((beta, delta_lambda))
}

fn to_jd(time: Time<UTC>) -> JulianDate {
    use tempoch::{JD, TT};
    time.to::<TT>().to::<JD>()
}

#[cfg(test)]
pub(super) mod test_support {
    use super::*;

    pub(in crate::components::zodiacal) fn compute_exoatmospheric(
        time: Time<UTC>,
        target: Target,
    ) -> Result<ZodiacalGeometry> {
        let sun = SunPosition::at(to_jd(time));
        let (beta, delta_lambda) = ecliptic_geometry_with_longitude(target, sun.longitude)?;
        Ok(ZodiacalGeometry {
            beta,
            delta_lambda,
            sun_distance: sun.distance,
            zenith: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use siderust::bodies::Sun;

    #[test]
    fn sun_position_agrees_with_the_barycentric_ephemeris() {
        // The upstream longitude comes from the barycentric Sun and Earth.
        for day in [2_437_300.5, 2_451_545.0, 2_460_000.25, 2_461_041.5] {
            let jd = JulianDate::new(day);
            let longitude = SunPosition::at(jd).longitude;
            let error = longitude.abs_separation(Sun::ecliptic_longitude_geocentric(jd));
            assert!(error < Radians::new(1.0e-8), "{error}");
        }
    }

    /// Low-precision formulas of the Astronomical Almanac: longitude in degrees, brought
    /// to the equinox of J2000.0, and distance in astronomical units.
    fn almanac_sun(jd: JulianDate) -> (f64, f64) {
        let days = jd.raw().value() - 2_451_545.0;
        let centuries = days / 36_525.0;
        let mean_longitude = 280.466_46 + 0.985_647_36 * days;
        let g = (357.529_11 + 0.985_600_28 * days).to_radians();
        let longitude_of_date = mean_longitude
            + 1.914_602 * g.sin()
            + 0.019_993 * (2.0 * g).sin()
            + 0.000_289 * (3.0 * g).sin();
        let precession = 1.397 * centuries + 0.000_31 * centuries * centuries;
        let distance = 1.000_14 - 0.016_71 * g.cos() - 0.000_14 * (2.0 * g).cos();
        (longitude_of_date - precession, distance)
    }

    #[test]
    fn sun_position_tracks_the_almanac_over_a_year() {
        let start = JulianDate::new(2_461_041.5); // 2026-01-01
        let mut distances = Vec::new();
        for day in 0..365 {
            let jd = start + siderust::qtty::Days::new(f64::from(day));
            let sun = SunPosition::at(jd);
            let (longitude, distance) = almanac_sun(jd);
            let error = sun.longitude.value().to_degrees() - longitude;
            let error = (error + 180.0).rem_euclid(360.0) - 180.0;
            assert!(error.abs() < 0.02, "day {day}: {error} deg");
            let error = sun.distance.value() - distance;
            assert!(error.abs() < 2.0e-4, "day {day}: {error} au");
            distances.push(sun.distance.value());
        }
        // Perihelion on 3 January and aphelion on 6 July.
        let day = |best: fn(f64, f64) -> bool| {
            (1..365).fold(0, |last, i| {
                if best(distances[i], distances[last]) {
                    i
                } else {
                    last
                }
            })
        };
        assert!((1..=4).contains(&day(|a, b| a < b)));
        assert!((184..=188).contains(&day(|a, b| a > b)));
    }
}
