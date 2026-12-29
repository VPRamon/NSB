// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Frame-preserving observing targets and time-dependent resolution.
//!
//! NSB accepts fixed equatorial (mean J2000) and fixed geometric horizontal
//! targets through one query API. Physical components always evaluate an
//! instantaneous [`Target`] (`Direction<EquatorialMeanJ2000>`). Equatorial
//! targets resolve identically at every instant; horizontal targets transform
//! through true-of-date equatorial coordinates using Siderust's IAU 2000/2006
//! path (TT for precession/nutation, UT1 via EOP for Earth rotation).
//!
//! Horizontal coordinates are geometric: altitude above the local astronomical
//! horizon and azimuth from North increasing clockwise through East. NSB does
//! not apply atmospheric refraction to query targets.

use crate::error::{NsbError, Result};
use crate::evaluator::{Observer, Target};
use siderust::astro::nutation::Iau2000B;
use siderust::coordinates::cartesian;
use siderust::coordinates::centers::{Geocentric, Topocentric};
use siderust::coordinates::frames::{EclipticMeanJ2000, EquatorialMeanJ2000, Horizontal};
use siderust::coordinates::spherical::{self, direction, Direction as SphericalDirection};
use siderust::coordinates::transform::{AstroContext, SphericalDirectionAstroExt};
use siderust::event::horizontal::{
    equatorial_to_horizontal_true_of_date_with_ctx,
    geocentric_j2000_to_apparent_topocentric_with_ctx, star_horizontal,
};
use siderust::qtty::{AstronomicalUnits, Degrees, LengthUnit, Meter, Quantity};
use siderust::time::JulianDate;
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
    /// Equatorial targets return the stored direction. Horizontal targets use
    /// Siderust `Horizontal → EquatorialTrueOfDate → EquatorialMeanJ2000` with
    /// TT/UT1 handled by Siderust's default EOP-aware transform.
    ///
    /// # Errors
    /// Fails for invalid coordinates and for times beyond the UT1 predictions.
    pub fn resolve(self, observer: Observer, time: Time<UTC>) -> Result<Target> {
        crate::time_range::validate_time(time)?;
        resolve_target_direction(self, observer, time)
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

/// Where `observer` sees a fixed direction, without refraction.
///
/// Siderust expects ICRS coordinates here, as in its search for risings and settings. Those
/// of the mean equator of J2000 are 0.023″ away, or more than a millisecond at the horizon.
pub(crate) fn horizontal_direction(
    target: Target,
    observer: &Observer,
    time: JulianDate,
) -> HorizontalTarget {
    use siderust::coordinates::transform::TransformFrame;
    let star: direction::ICRS = TransformFrame::to_frame(&target);
    let seen_at = |dec: Degrees| star_horizontal(star.ra(), dec, observer, time);
    let direction = seen_at(star.dec());
    if direction.alt().is_finite() {
        return direction;
    }
    // At the zenith, the nadir and the celestial poles, rounding can make a sine larger than
    // one, and then Siderust 0.15 gives no number. It does 0.04″ away.
    seen_at(star.dec() + Degrees::new(1.0e-5))
}

/// Where `observer` sees a body of the solar system, without refraction.
///
/// The nutation is that of [`horizontal_direction`]. The longer series that Siderust uses
/// here by default moves the body by less than 0.001″ and takes ten times longer.
pub(crate) fn horizontal_position<U: LengthUnit>(
    body: cartesian::Position<Geocentric, EclipticMeanJ2000, U>,
    observer: &Observer,
    time: JulianDate,
) -> spherical::Position<Topocentric, Horizontal, U>
where
    Quantity<U>: From<Quantity<Meter>> + From<AstronomicalUnits>,
{
    use siderust::coordinates::transform::TransformFrame;
    let context: AstroContext = AstroContext::default();
    let context = context.with_model::<Iau2000B>();
    let equatorial: cartesian::Position<Geocentric, EquatorialMeanJ2000, U> = body.to_frame();
    let apparent =
        geocentric_j2000_to_apparent_topocentric_with_ctx(&equatorial, *observer, time, &context);
    equatorial_to_horizontal_true_of_date_with_ctx(&apparent, *observer, time, &context)
}

/// Resolve a frame-preserving target to mean equator/equinox J2000 at `time`.
pub(crate) fn resolve_target_direction(
    target: TargetDirection,
    observer: Observer,
    time: Time<UTC>,
) -> Result<Target> {
    validate_target_direction(observer, target)?;
    match target {
        TargetDirection::Equatorial(direction) => Ok(direction),
        TargetDirection::Horizontal(direction) => {
            let jd_tt = time.to::<TT>().to::<JD>();
            // Siderust's TT-only path derives UT1 from the active EOP table.
            // Do not substitute UTC for UT1 or TT.
            let true_of_date = direction.to_equatorial(&jd_tt, &observer);
            let mean_j2000: SphericalDirection<EquatorialMeanJ2000> = true_of_date.to_frame(&jd_tt);
            if !mean_j2000.ra().is_finite() || !mean_j2000.dec().is_finite() {
                return Err(NsbError::OutOfRange(
                    "horizontal target resolved to a non-finite equatorial direction".into(),
                ));
            }
            Ok(mean_j2000)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DEG;
    use siderust::catalogs::observatories::{EL_PARANAL, ROQUE_DE_LOS_MUCHACHOS};
    use siderust::coordinates::frames::EquatorialTrueOfDate;
    use siderust::qtty::Meters;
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
        let true_of_date: SphericalDirection<EquatorialTrueOfDate> = equatorial.to_frame(&jd_tt);
        let recovered = true_of_date.to_horizontal(&jd_tt, &observer);
        assert!((recovered.alt().value() - original.alt().value()).abs() < 1.0e-6);
        let az_err =
            (recovered.az().value() - original.az().value() + 180.0).rem_euclid(360.0) - 180.0;
        assert!(az_err.abs() < 1.0e-6);
    }

    #[test]
    fn the_evaluator_sees_a_target_where_the_search_does() {
        use siderust::coordinates::transform::TransformFrame;
        use siderust::event::altitude::AltitudeProvider;
        use siderust::qtty::Degree;
        use siderust::time::ModifiedJulianDate;
        for site in [EL_PARANAL, ROQUE_DE_LOS_MUCHACHOS] {
            let observer = site.geodetic();
            for step in 0..200 {
                let time = ModifiedJulianDate::new(61_000.0 + 0.37 * f64::from(step));
                let target = Target::new(
                    f64::from(step) * 7.3 * DEG,
                    (f64::from(step) * 0.8 - 80.0) * DEG,
                );
                let star: direction::ICRS = TransformFrame::to_frame(&target);
                let searched = star.altitude_at(&observer, time).to::<Degree>();
                let evaluated = horizontal_direction(target, &observer, time.to::<JD>()).alt();
                assert!((searched - evaluated).abs() < Degrees::new(1.0e-9));
            }
        }
    }

    #[test]
    fn the_zenith_and_the_poles_have_an_altitude_everywhere() {
        // Rounding decides which places fail, so this needs many of them.
        for step in 0..4_000 {
            let latitude = f64::from(step) * 0.044 - 88.0;
            let observer = Observer::new_raw(
                f64::from(step) * 0.09 * DEG,
                latitude * DEG,
                Meters::new(0.0),
            );
            let time = JulianDate::new(2_460_000.5 + 0.37 * f64::from(step));
            let altitude = |target| horizontal_direction(target, &observer, time).alt().value();
            for vertical in [90.0, -90.0] {
                let local = HorizontalTarget::new(vertical * DEG, 0.0 * DEG);
                let target = local.to_equatorial(&time, &observer).to_frame(&time);
                assert!((altitude(target) - vertical).abs() < 2.0e-5, "{latitude}");
            }
            for pole in [90.0, -90.0] {
                let of_date =
                    SphericalDirection::<EquatorialTrueOfDate>::new(0.0 * DEG, pole * DEG);
                let expected = latitude.copysign(latitude * pole);
                assert!((altitude(of_date.to_frame(&time)) - expected).abs() < 2.0e-5);
            }
        }
    }

    #[test]
    fn the_shorter_nutation_series_leaves_the_moon_where_the_full_one_does() {
        use siderust::bodies::Moon;
        use siderust::ephemeris::{Ephemeris, Vsop87Ephemeris};
        use siderust::qtty::Kilometer;
        for site in [EL_PARANAL, ROQUE_DE_LOS_MUCHACHOS] {
            let observer = site.geodetic();
            // From 1961 to 2033.
            for step in 0..300 {
                let time = JulianDate::new(2_437_400.5 + 88.13 * f64::from(step));
                let moon = Vsop87Ephemeris::moon_geocentric(time);
                let short = horizontal_position(moon, &observer, time).direction();
                let full = Moon::get_horizontal::<Kilometer>(time, observer).direction();
                let altitude = (short.alt() - full.alt()).value().abs();
                let azimuth = short.az().abs_separation(full.az()).value() * full.alt().cos();
                assert!(
                    altitude.max(azimuth) < 3.0e-7,
                    "{time}: {altitude} {azimuth}"
                );
            }
        }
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
