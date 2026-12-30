// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Frame-preserving observing targets and time-dependent resolution.
//!
//! NSB accepts fixed equatorial (mean J2000) and fixed geometric horizontal
//! targets through one query API. Physical components always evaluate both
//! descriptions of one instantaneous direction. An equatorial target keeps its
//! place among the stars and a horizontal one its place in the local sky; the
//! other follows from Siderust's IAU 2006 precession, IAU 2000B nutation and
//! apparent sidereal time (TT for precession/nutation, UT1 via EOP for Earth
//! rotation).
//!
//! Horizontal coordinates are geometric: altitude above the local astronomical
//! horizon and azimuth from North increasing clockwise through East. NSB does
//! not apply atmospheric refraction to query targets.

use super::orientation::{Orientation, Sight};
use crate::error::{NsbError, Result};
use crate::evaluator::{Observer, Target};
use siderust::coordinates::frames::Horizontal;
use siderust::coordinates::spherical::Direction as SphericalDirection;
use siderust::qtty::Degrees;
use tempoch::{Time, JD, TT, UTC};

/// Fixed geometric altitude/azimuth direction for a ground observer.
///
/// Altitude is above the local astronomical horizon (`[-90°, +90°]`). Azimuth
/// is measured from North, increasing clockwise through East, and is wrapped
/// into `[0°, 360°)`` on construction where Siderust canonicalizes the
/// spherical direction. Values are geometric; atmospheric refraction is not
/// applied.
pub type HorizontalTarget = SphericalDirection<Horizontal>;

/// Observing target that preserves the caller-selected reference frame.
///
/// Use [`TargetDirection::Equatorial`] for a fixed celestial direction and
/// [`TargetDirection::Horizontal`] for a fixed local Alt/Az pointing. Query
/// constructors accept either variant (or the underlying Siderust directions)
/// through [`Into<TargetDirection>`].
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub enum TargetDirection {
    /// Fixed celestial direction in mean equator/equinox J2000.
    Equatorial(Target),
    /// Fixed geometric horizontal pointing for the query observer.
    Horizontal(HorizontalTarget),
}

impl TargetDirection {
    /// Construct a fixed equatorial (mean J2000) target.
    pub fn equatorial(target: Target) -> Self {
        Self::Equatorial(target)
    }

    /// Construct a fixed geometric horizontal target.
    pub fn horizontal(target: HorizontalTarget) -> Self {
        Self::Horizontal(target)
    }

    /// Return true when the stored direction is fixed in the horizontal frame.
    pub const fn is_horizontal(self) -> bool {
        matches!(self, Self::Horizontal(_))
    }

    /// Return true when the stored direction is fixed in mean J2000.
    pub const fn is_equatorial(self) -> bool {
        matches!(self, Self::Equatorial(_))
    }

    /// Altitude of a horizontal target, if that frame is stored.
    pub fn altitude(self) -> Option<Degrees> {
        match self {
            Self::Horizontal(direction) => Some(direction.alt()),
            Self::Equatorial(_) => None,
        }
    }

    /// Azimuth of a horizontal target, if that frame is stored.
    pub fn azimuth(self) -> Option<Degrees> {
        match self {
            Self::Horizontal(direction) => Some(direction.az()),
            Self::Equatorial(_) => None,
        }
    }

    /// Mean-J2000 direction of an equatorial target, if that frame is stored.
    pub fn as_equatorial(self) -> Option<Target> {
        match self {
            Self::Equatorial(direction) => Some(direction),
            Self::Horizontal(_) => None,
        }
    }

    /// Resolve this target to the internal scientific frame at `time`.
    ///
    /// Equatorial targets return the stored direction. Horizontal targets turn
    /// with the Earth, with the UT1 of Siderust's Earth orientation data.
    ///
    /// # Errors
    /// Fails for invalid coordinates and for times beyond the UT1 predictions.
    pub fn resolve(self, observer: Observer, time: Time<UTC>) -> Result<Target> {
        Ok(self.sight(observer, time)?.target)
    }

    /// Geometric altitude and azimuth of this target for an observer at `time`.
    ///
    /// Horizontal targets return the stored direction. Equatorial targets move across the
    /// sky as the Earth turns; the sky models see them in this direction.
    ///
    /// # Errors
    /// As [`Self::resolve`].
    pub fn resolve_horizontal(
        self,
        observer: Observer,
        time: Time<UTC>,
    ) -> Result<HorizontalTarget> {
        Ok(self.sight(observer, time)?.direction)
    }

    fn sight(self, observer: Observer, time: Time<UTC>) -> Result<Sight> {
        crate::time_range::validate_time(time)?;
        validate_target_direction(observer, self)?;
        let orientation = Orientation::at(observer, time.to::<TT>().to::<JD>());
        Ok(orientation.sight(self))
    }
}

impl From<Target> for TargetDirection {
    fn from(value: Target) -> Self {
        Self::Equatorial(value)
    }
}

impl From<HorizontalTarget> for TargetDirection {
    fn from(value: HorizontalTarget) -> Self {
        Self::Horizontal(value)
    }
}

pub(crate) fn validate_observer(observer: Observer) -> Result<()> {
    if !observer.lon.is_finite() || !observer.lat.is_finite() || !observer.height.is_finite() {
        return Err(NsbError::OutOfRange(
            "observer and target coordinates must be finite".into(),
        ));
    }
    Ok(())
}

/// Validate observer and target coordinates without resolving frames.
pub(crate) fn validate_target_direction(observer: Observer, target: TargetDirection) -> Result<()> {
    validate_observer(observer)?;
    match target {
        TargetDirection::Equatorial(direction) => {
            if !direction.ra().is_finite() || !direction.dec().is_finite() {
                return Err(NsbError::OutOfRange(
                    "observer and target coordinates must be finite".into(),
                ));
            }
        }
        TargetDirection::Horizontal(direction) => {
            let alt = direction.alt();
            let az = direction.az();
            if !alt.is_finite() || !az.is_finite() {
                return Err(NsbError::OutOfRange(
                    "observer and target coordinates must be finite".into(),
                ));
            }
            if alt.value() < -90.0 || alt.value() > 90.0 {
                return Err(NsbError::OutOfRange(
                    "horizontal target altitude must be within [-90, 90] degrees".into(),
                ));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DEG;
    use siderust::catalogs::observatories::{EL_PARANAL, ROQUE_DE_LOS_MUCHACHOS};
    use siderust::coordinates::frames::EquatorialTrueOfDate;
    use siderust::coordinates::transform::SphericalDirectionAstroExt;
    use tempoch::Time;

    fn utc(s: &str) -> Time<UTC> {
        Time::<UTC>::from_chrono(
            chrono::DateTime::parse_from_rfc3339(s)
                .expect("valid RFC3339")
                .with_timezone(&chrono::Utc),
        )
    }

    #[test]
    fn equatorial_resolution_is_identity() {
        let target = Target::new(83.633 * DEG, 22.014 * DEG);
        let resolved = TargetDirection::from(target)
            .resolve(
                ROQUE_DE_LOS_MUCHACHOS.geodetic(),
                utc("2024-01-15T02:00:00Z"),
            )
            .unwrap();
        assert!((resolved.ra().value() - target.ra().value()).abs() < 1.0e-15);
        assert!((resolved.dec().value() - target.dec().value()).abs() < 1.0e-15);
    }

    #[test]
    fn horizontal_resolution_is_time_dependent() {
        let horizontal = HorizontalTarget::new(60.0 * DEG, 130.0 * DEG);
        let observer = ROQUE_DE_LOS_MUCHACHOS.geodetic();
        let early = TargetDirection::from(horizontal)
            .resolve(observer, utc("2024-01-15T00:00:00Z"))
            .unwrap();
        let late = TargetDirection::from(horizontal)
            .resolve(observer, utc("2024-01-15T06:00:00Z"))
            .unwrap();
        let separation = early.angular_separation(&late).value();
        assert!(
            separation > 1.0,
            "fixed Alt/Az must sweep celestial coordinates over six hours; got {separation} deg"
        );
    }

    #[test]
    fn same_horizontal_differs_across_observers() {
        let horizontal = HorizontalTarget::new(45.0 * DEG, 90.0 * DEG);
        let time = utc("2024-06-21T00:00:00Z");
        let orm = TargetDirection::from(horizontal)
            .resolve(ROQUE_DE_LOS_MUCHACHOS.geodetic(), time)
            .unwrap();
        let paranal = TargetDirection::from(horizontal)
            .resolve(EL_PARANAL.geodetic(), time)
            .unwrap();
        assert!(orm.angular_separation(&paranal).value() > 0.1);
    }

    #[test]
    fn horizontal_round_trip_near_identity() {
        let observer = ROQUE_DE_LOS_MUCHACHOS.geodetic();
        let time = utc("2024-03-20T03:30:00Z");
        let jd_tt = time.to::<TT>().to::<JD>();
        let original = HorizontalTarget::new(35.0 * DEG, 210.0 * DEG);
        let equatorial = TargetDirection::from(original)
            .resolve(observer, time)
            .unwrap();
        // Mean J2000 → true of date → horizontal.
        let true_of_date: SphericalDirection<EquatorialTrueOfDate> =
            SphericalDirectionAstroExt::to_frame(&equatorial, &jd_tt);
        let siderust = true_of_date.to_horizontal(&jd_tt, &observer);
        let nsb = TargetDirection::from(equatorial)
            .resolve_horizontal(observer, time)
            .unwrap();
        for recovered in [siderust, nsb] {
            assert!(recovered.angular_separation(&original).value() < 1.0e-6);
        }
        let stored = TargetDirection::from(original).resolve_horizontal(observer, time);
        let stored = stored.unwrap();
        assert_eq!([stored.alt(), stored.az()], [original.alt(), original.az()]);
    }

    #[test]
    fn rejects_nonfinite_and_out_of_range_altitude() {
        let observer = ROQUE_DE_LOS_MUCHACHOS.geodetic();
        // Siderust's Direction::new canonicalizes |alt|>90; exercise the NSB
        // range guard with an unchecked out-of-range payload.
        let bad_alt = HorizontalTarget::new_unchecked(Degrees::new(95.0), 10.0 * DEG);
        let err = validate_target_direction(observer, TargetDirection::from(bad_alt)).unwrap_err();
        assert!(matches!(err, NsbError::OutOfRange(_)));

        let nan = HorizontalTarget::new_unchecked(Degrees::new(f64::NAN), 10.0 * DEG);
        let err = validate_target_direction(observer, TargetDirection::from(nan)).unwrap_err();
        assert!(matches!(err, NsbError::OutOfRange(_)));
        let time = utc("2024-06-21T00:00:00Z");
        for bad in [bad_alt, nan].map(TargetDirection::from) {
            let err = bad.resolve_horizontal(observer, time).unwrap_err();
            assert!(matches!(err, NsbError::OutOfRange(_)));
        }
    }

    #[test]
    fn constructors_and_frame_accessors_preserve_identity() {
        let equatorial = Target::new(10.0 * DEG, 20.0 * DEG);
        let horizontal = HorizontalTarget::new(55.0 * DEG, 200.0 * DEG);
        let eq = TargetDirection::equatorial(equatorial);
        let hz = TargetDirection::horizontal(horizontal);
        assert!(eq.is_equatorial());
        assert!(!eq.is_horizontal());
        assert!(hz.is_horizontal());
        assert!(!hz.is_equatorial());
        assert!(eq.altitude().is_none());
        assert!(eq.azimuth().is_none());
        assert!((hz.altitude().unwrap().value() - 55.0).abs() < 1e-12);
        assert!((hz.azimuth().unwrap().value() - 200.0).abs() < 1e-12);
        assert!(eq.as_equatorial().is_some());
        assert!(hz.as_equatorial().is_none());
    }
}
