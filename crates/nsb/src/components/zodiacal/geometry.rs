// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Zodiacal-light geometry: derive ecliptic coordinates and zenith distance
//! from observational inputs.
//!
//! # Ecliptic convention
//!
//! The target direction is converted to `EclipticMeanJ2000` (mean ecliptic
//! and equinox of J2000.0) using siderust's `TransformFrame`. The solar
//! longitude `λ_sun` ([`SunPosition`]) is in the same mean ecliptic of J2000.0.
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

use crate::components::sun::SunPosition;
use crate::evaluator::{Sight, Target};
use crate::units::angular::{Degrees, Radians};
use siderust::coordinates::frames::EclipticMeanJ2000;
use siderust::coordinates::spherical::Direction as SphericalDirection;
use siderust::coordinates::transform::TransformFrame;
use siderust::qtty::{AstronomicalUnits, Radian};

use crate::error::{NsbError, Result};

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

/// Zodiacal geometry of a direction, for the Sun of that instant.
pub(super) fn compute_observed(sight: Sight, sun: SunPosition) -> Result<ZodiacalGeometry> {
    let (beta, delta_lambda) = ecliptic_geometry_with_longitude(sight.target, sun.longitude)?;
    let zenith = Degrees::new(90.0) - sight.direction.alt();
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

#[cfg(test)]
pub(super) mod test_support {
    use super::*;
    use tempoch::{Time, JD, TT, UTC};

    pub(in crate::components::zodiacal) fn compute_exoatmospheric(
        time: Time<UTC>,
        target: Target,
    ) -> Result<ZodiacalGeometry> {
        let sun = SunPosition::at(time.to::<TT>().to::<JD>());
        let (beta, delta_lambda) = ecliptic_geometry_with_longitude(target, sun.longitude)?;
        Ok(ZodiacalGeometry {
            beta,
            delta_lambda,
            sun_distance: sun.distance,
            zenith: None,
        })
    }
}
