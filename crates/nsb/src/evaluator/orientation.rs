// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! How the horizon of an observer lies among the stars.

use super::target::{HorizontalTarget, TargetDirection};
use super::{Observer, Target};
use siderust::affn::Rotation3;
use siderust::astro::nutation::nutation_iau2000b;
use siderust::astro::precession::precession_nutation_matrix;
use siderust::astro::sidereal::gast_iau2006;
use siderust::coordinates::cartesian::{Direction, Position};
use siderust::coordinates::centers::{Geocentric, Topocentric};
use siderust::coordinates::frames::{EclipticMeanJ2000, EquatorialMeanJ2000, Horizontal, ICRS};
use siderust::coordinates::spherical;
use siderust::coordinates::transform::TransformFrame;
use siderust::qtty::{LengthUnit, Meter, Meters, Radian, Radians};
use siderust::time::JulianDate;
use tempoch::{TimeContext, UT1};

/// Turns of the Earth among the stars in one day of UT1 (IAU 2000 Resolution B1.8).
const TURNS_PER_DAY: f64 = 1.002_737_811_911_354_5;

/// The horizon of an observer at one instant, as a rotation of the stars.
///
/// It is the rotation of [`siderust::event::horizontal::star_horizontal`]: precession,
/// IAU 2000B nutation and apparent sidereal time, without polar motion, aberration or
/// refraction. One matrix serves every direction of an instant, and gives the zenith and
/// the poles an altitude too.
///
/// The matrix comes from `affn`, on which the coordinates of Siderust are built. Siderust
/// offers this rotation for one direction only, and finds the nutation again for each.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Orientation {
    /// From the axes of the ICRS to south, east and zenith.
    rotation: Rotation3,
    observer: Observer,
    /// The observer from the centre of the Earth, towards south, east and zenith.
    place: [Meters; 3],
}

impl Orientation {
    pub(crate) fn at(observer: Observer, time: JulianDate) -> Self {
        let nutation = nutation_iau2000b(time);
        let equator_of_date = precession_nutation_matrix(time, nutation.dpsi, nutation.deps);
        // Straight from TT: an instant inside a step of early UTC has no UTC date.
        let ut1 = time
            .to_with::<UT1>(&TimeContext::with_builtin_eop())
            .expect("queries end before the UT1 predictions");
        let greenwich = gast_iau2006(ut1, time, nutation.dpsi, nutation.mean_obliquity);
        // Sidereal time takes the date as one number, which has a resolution of 40 µs.
        let rest = ut1 - tempoch::JulianDate::new(ut1.raw().value());
        let greenwich = greenwich + Radians::FULL_TURN * (TURNS_PER_DAY * rest.value());
        // From the axes that turn with the Earth to those of the horizon.
        let from_pole = Radians::QUARTER_TURN - observer.lat.to::<Radian>();
        let horizon = Rotation3::ry(-from_pole) * Rotation3::rz(-observer.lon.to::<Radian>());
        Self {
            rotation: horizon * Rotation3::rz(-greenwich) * equator_of_date,
            observer,
            place: horizon * *observer.to_cartesian::<Meter>().as_array(),
        }
    }

    pub(crate) fn observer(&self) -> &Observer {
        &self.observer
    }

    /// The matrix by rows. Its elements are smooth functions of time.
    pub(crate) fn elements(&self) -> [f64; 9] {
        let [south, east, zenith] = *self.rotation.as_matrix();
        [
            south[0], south[1], south[2], east[0], east[1], east[2], zenith[0], zenith[1],
            zenith[2],
        ]
    }

    /// The same observer when the matrix has these elements, also with small errors.
    pub(crate) fn with_elements(self, [a, b, c, d, e, f, g, h, i]: [f64; 9]) -> Self {
        Self {
            rotation: Rotation3::from_matrix_unchecked([[a, b, c], [d, e, f], [g, h, i]]),
            ..self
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

    /// Where the observer sees a body of the solar system, without refraction.
    ///
    /// The body is where it was at this instant: the time of its light is left out.
    pub(crate) fn position_of<U: LengthUnit>(
        &self,
        body: Position<Geocentric, EclipticMeanJ2000, U>,
    ) -> spherical::Position<Topocentric, Horizontal, U> {
        let body: Position<Geocentric, ICRS, U> = body.to_frame();
        let [south, east, up] = self.rotation * *body.as_array();
        let [to_south, to_east, to_up] = self.place.map(|length| length.to::<U>());
        let from_observer = [to_south - south, east - to_east, up - to_up];
        Position::<Topocentric, Horizontal, U>::from_array(self.observer, from_observer)
            .to_spherical()
    }

    /// Altitude and azimuth of a target, without refraction.
    pub(crate) fn direction_of(&self, target: Target) -> HorizontalTarget {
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
    use crate::components::sun::SunPosition;
    use crate::DEG;
    use siderust::catalogs::observatories::{EL_PARANAL, ROQUE_DE_LOS_MUCHACHOS};
    use siderust::coordinates::frames::EquatorialTrueOfDate;
    use siderust::coordinates::spherical::{direction, Direction as SphericalDirection};
    use siderust::coordinates::transform::SphericalDirectionAstroExt;
    use siderust::ephemeris::{Ephemeris, Vsop87Ephemeris};
    use siderust::event::altitude::AltitudeProvider;
    use siderust::event::horizontal::star_horizontal;
    use siderust::qtty::{Days, Degree, Meters};
    use siderust::time::ModifiedJulianDate;
    use tempoch::{JD, TT, UTC};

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

    /// Azimuth and altitude without refraction from JPL Horizons (DE441), retrieved on
    /// 2026 December 26. Credit: NASA/JPL Solar System Dynamics,
    /// <https://ssd.jpl.nasa.gov/horizons>.
    #[test]
    fn the_moon_and_the_sun_are_where_horizons_puts_them() {
        let site = |lon: f64, lat: f64, height: f64| {
            Observer::new(lon * DEG, lat * DEG, Meters::new(height))
        };
        let dome_c = site(123.35, -75.1, 3_233.0);
        let gamsberg = site(16.5003, -23.2717, 1_800.0);
        let mauna_kea = site(-155.4681, 19.8260, 4_205.0);
        let paranal = site(-70.4045, -24.6272, 2_635.0);
        let roque = site(-17.8925, 28.7543, 2_396.0);
        // Universal time as a modified Julian date.
        let moon = [
            (dome_c, 49_967.656_985, 338.158_86, 21.874_71),
            (site(0.0, 0.0, 0.0), 50_659.236_647, 65.919_64, 40.358_10),
            (roque, 52_042.080_970, 126.658_31, 13.966_56),
            (gamsberg, 52_733.345_632, 67.402_74, 14.110_96),
            (mauna_kea, 54_808.454_617, 274.839_24, 20.872_73),
            (paranal, 57_574.869_263, 310.038_46, 30.707_14),
            (roque, 59_649.978_248, 278.077_97, 49.753_47),
            (paranal, 61_032.822_572, 353.725_30, 83.916_68),
        ];
        let sun = [
            (paranal, 49_275.981_323, 254.899_47, -10.993_65),
            (roque, 51_350.090_308, 16.189_08, -36.044_49),
            (gamsberg, 60_341.242_910, 102.193_56, 16.155_87),
        ];
        let error = |(observer, date, azimuth, altitude), see: &dyn Fn(&_, _) -> _| {
            let date = tempoch::ModifiedJulianDate::<UTC>::try_new(Days::new(date)).unwrap();
            let time = date.to::<TT>().to::<JD>();
            let seen: HorizontalTarget = see(&Orientation::at(observer, time), time);
            let expected = HorizontalTarget::new(altitude * DEG, azimuth * DEG);
            expected.angular_separation(&seen)
        };
        for case in moon {
            let error = error(case, &|observer: &Orientation, time| {
                let moon = Vsop87Ephemeris::moon_geocentric(time);
                observer.position_of(moon).direction()
            });
            assert!(error < 0.001 * DEG, "Moon, {}: {error}", case.1);
        }
        for case in sun {
            // Aberration, which is left out, moves the Sun by 20.5″ (0.0057°).
            let error = error(case, &|observer: &Orientation, time| {
                SunPosition::at(time).seen_from(observer)
            });
            assert!(error < 0.007 * DEG, "Sun, {}: {error}", case.1);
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
