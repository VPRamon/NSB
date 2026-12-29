// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! How the horizon of an observer lies among the stars.

use super::target::{HorizontalTarget, TargetDirection};
use super::{Observer, Target};
use siderust::affn::Rotation3;
use siderust::astro::earth_rotation::jd_ut1_from_tt_eop;
use siderust::astro::nutation::nutation_iau2000b;
use siderust::astro::precession::precession_nutation_matrix;
use siderust::astro::sidereal::gast_iau2006;
use siderust::coordinates::cartesian::Direction;
use siderust::coordinates::frames::{EquatorialMeanJ2000, Horizontal, ICRS};
use siderust::coordinates::transform::{AstroContext, TransformFrame};
use siderust::qtty::{Radian, Radians};
use siderust::time::JulianDate;

/// Turns of the Earth among the stars in one day of UT1 (IAU 2000 Resolution B1.8).
const TURNS_PER_DAY: f64 = 1.002_737_811_911_354_5;

/// The horizon of an observer at one instant, as a rotation of the stars.
///
/// It is the rotation of [`siderust::event::horizontal::star_horizontal`]: precession,
/// IAU 2000B nutation and apparent sidereal time, without polar motion, aberration or
/// refraction. One matrix serves every direction of an instant, and gives the zenith and
/// the poles an altitude too.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Orientation {
    /// From the axes of the ICRS to south, east and zenith.
    rotation: Rotation3,
}

impl Orientation {
    pub(crate) fn at(observer: Observer, time: JulianDate) -> Self {
        let nutation = nutation_iau2000b(time);
        let equator_of_date = precession_nutation_matrix(time, nutation.dpsi, nutation.deps);
        let context: AstroContext = AstroContext::default();
        let ut1 = jd_ut1_from_tt_eop(time, &context.eop_at_tt(time));
        let greenwich = gast_iau2006(ut1, time, nutation.dpsi, nutation.mean_obliquity);
        // Sidereal time takes the date as one number, which has a resolution of 40 µs.
        let rest = ut1 - tempoch::JulianDate::new(ut1.raw().value());
        let greenwich = greenwich + Radians::FULL_TURN * (TURNS_PER_DAY * rest.value());
        let meridian = greenwich + observer.lon.to::<Radian>();
        let from_pole = Radians::QUARTER_TURN - observer.lat.to::<Radian>();
        Self {
            rotation: Rotation3::ry(-from_pole) * Rotation3::rz(-meridian) * equator_of_date,
        }
    }

    /// The matrix by rows. Its elements are smooth functions of time.
    pub(crate) fn elements(&self) -> [f64; 9] {
        let [south, east, zenith] = *self.rotation.as_matrix();
        [
            south[0], south[1], south[2], east[0], east[1], east[2], zenith[0], zenith[1],
            zenith[2],
        ]
    }

    /// The opposite of [`Self::elements`], also for a matrix with small errors.
    pub(crate) fn from_elements([a, b, c, d, e, f, g, h, i]: [f64; 9]) -> Self {
        Self {
            rotation: Rotation3::from_matrix_unchecked([[a, b, c], [d, e, f], [g, h, i]]),
        }
    }

    /// Right ascension of the zenith.
    pub(crate) fn zenith(&self) -> Radians {
        let [_, _, [x, y, _]] = *self.rotation.as_matrix();
        Radians::new(y.atan2(x))
    }

    /// Both descriptions of a target. The one that the caller gave stays as it is.
    pub(crate) fn sight(&self, target: TargetDirection) -> Sight {
        match target {
            TargetDirection::Equatorial(target) => Sight {
                target,
                direction: self.direction_of(target),
            },
            TargetDirection::Horizontal(direction) => Sight {
                target: self.target_at(direction),
                direction,
            },
        }
    }

    fn direction_of(&self, target: Target) -> HorizontalTarget {
        let star: Direction<ICRS> = target.to_cartesian().to_frame();
        let [south, east, up] = self.rotation.apply_array(star.as_array());
        Direction::<Horizontal>::from_array([-south, east, up]).to_spherical()
    }

    fn target_at(&self, direction: HorizontalTarget) -> Target {
        let [north, east, up] = direction.to_cartesian().as_array();
        let star = self.rotation.transpose().apply_array([-north, east, up]);
        let star: Direction<EquatorialMeanJ2000> = Direction::<ICRS>::from_array(star).to_frame();
        star.to_spherical()
    }
}

/// A target as one observer sees it at one instant. Every component reads this direction.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Sight {
    /// Its place among the stars.
    pub(crate) target: Target,
    /// Its altitude and azimuth, without refraction.
    pub(crate) direction: HorizontalTarget,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DEG;
    use siderust::catalogs::observatories::{EL_PARANAL, ROQUE_DE_LOS_MUCHACHOS};
    use siderust::coordinates::frames::EquatorialTrueOfDate;
    use siderust::coordinates::spherical::{direction, Direction as SphericalDirection};
    use siderust::coordinates::transform::SphericalDirectionAstroExt;
    use siderust::event::altitude::AltitudeProvider;
    use siderust::event::horizontal::star_horizontal;
    use siderust::qtty::{Degree, Meters};
    use siderust::time::ModifiedJulianDate;
    use tempoch::JD;

    /// Times from 1961 to 2033 and directions over the whole sky.
    fn cases() -> impl Iterator<Item = (Observer, ModifiedJulianDate, Target)> {
        let sites = [EL_PARANAL, ROQUE_DE_LOS_MUCHACHOS].map(|site| site.geodetic());
        sites.into_iter().flat_map(|observer| {
            (0..400).map(move |step| {
                let step = f64::from(step);
                let time = ModifiedJulianDate::new(37_300.0 + 66.37 * step);
                let target = Target::new(step * 7.3 * DEG, (step * 0.4 - 80.0) * DEG);
                (observer, time, target)
            })
        })
    }

    #[test]
    fn a_star_is_where_the_searches_of_siderust_see_it() {
        for (observer, time, target) in cases() {
            let star: direction::ICRS = TransformFrame::to_frame(&target);
            let seen = Orientation::at(observer, time.to::<JD>())
                .sight(target.into())
                .direction;
            // Siderust rounds the date to 40 µs, in which the Earth turns 1.7e-7°.
            let searched = star.altitude_at(&observer, time).to::<Degree>();
            assert!((searched - seen.alt()).abs().value() < 2.0e-7, "{time}");
            let expected = star_horizontal(star.ra(), star.dec(), &observer, time.to::<JD>());
            let separation = expected.angular_separation(&seen).value();
            assert!(separation < 2.0e-7, "{time}: {separation}");
        }
    }

    /// Expected directions from ERFA 2.0.1, whose nutation series is longer: `c2t06a`
    /// without polar motion, with the UT1 that Siderust has for each date.
    #[test]
    fn a_star_is_where_erfa_puts_it() {
        let crab = direction::ICRS::new(83.6331 * DEG, 22.0145 * DEG);
        let galactic_center = direction::ICRS::new(266.41683 * DEG, -29.00781 * DEG);
        let (south, north) = (EL_PARANAL, ROQUE_DE_LOS_MUCHACHOS);
        for (site, date, star, altitude, azimuth) in [
            // 1975-03-01, 1999-07-22, 2015-09-28 and 2026-01-14 at 0 h TT.
            (&south, 42_472.0, crab, 43.186_325_1, 354.503_562_5),
            (
                &north,
                51_381.0,
                galactic_center,
                30.546_319_9,
                194.973_528_7,
            ),
            (
                &south,
                57_293.0,
                galactic_center,
                63.731_663_4,
                253.940_736_9,
            ),
            (&north, 61_054.0, crab, 77.812_34, 239.087_750_9),
        ] {
            let star: Target = TransformFrame::to_frame(&star);
            let time = ModifiedJulianDate::new(date).to::<JD>();
            let seen = Orientation::at(site.geodetic(), time)
                .sight(star.into())
                .direction;
            let expected = HorizontalTarget::new(altitude * DEG, azimuth * DEG);
            let separation = expected.angular_separation(&seen).value();
            assert!(separation < 5.0e-7, "{date}: {separation}");
        }
    }

    #[test]
    fn a_horizontal_direction_goes_to_the_stars_and_back() {
        for (observer, time, target) in cases() {
            let orientation = Orientation::at(observer, time.to::<JD>());
            let seen = orientation.sight(target.into()).direction;
            let back = orientation.sight(seen.into());
            assert_eq!(back.direction.alt(), seen.alt());
            assert_eq!(back.direction.az(), seen.az());
            let separation = target.angular_separation(&back.target).value();
            assert!(separation < 2.0e-7, "{time}: {separation}");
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
            let orientation = Orientation::at(observer, time);
            let altitude = |target: Target| orientation.sight(target.into()).direction.alt();
            for vertical in [90.0, -90.0] {
                let local = HorizontalTarget::new(vertical * DEG, 0.0 * DEG);
                let there = orientation.sight(local.into()).target;
                assert!((altitude(there).value() - vertical).abs() < 1.0e-5);
            }
            for pole in [90.0, -90.0] {
                let of_date =
                    SphericalDirection::<EquatorialTrueOfDate>::new(0.0 * DEG, pole * DEG);
                let there = SphericalDirectionAstroExt::to_frame(&of_date, &time);
                let expected = latitude * pole.signum();
                assert!((altitude(there).value() - expected).abs() < 1.0e-6);
            }
        }
    }
}
