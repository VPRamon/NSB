// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Positions of the Sun, the Moon and the observer during a search.
//!
//! The series of these positions take most of the time of an evaluation, and all the
//! targets of a search need the same ones. So each series is evaluated once, at the nodes
//! of the Chebyshev polynomials that then replace it. They repeat it within its own
//! rounding error: about 1e-11 of the distance of the Sun, 1e-10 of that of the Moon and
//! 1e-12 in the orientation of the observer.

use crate::components::moonlight::MoonPosition;
use crate::components::sun::SunPosition;
use crate::evaluator::{ComponentMask, Observer, Orientation, Target};
use rayon::prelude::*;
use siderust::coordinates::cartesian::Position;
use siderust::ephemeris::{Ephemeris, Vsop87Ephemeris};
use siderust::qtty::{AstronomicalUnits, Days, Degrees, Kilometers};
use siderust::time::{Interval, ModifiedJulianDate};
use siderust::JulianDate;
use tempoch::JD;

/// Coefficients of a polynomial.
const TERMS: usize = 12;
/// Time that one polynomial follows the Earth around the Sun.
const EARTH_SEGMENT: Days = Days::new(8.0);
/// Time that one polynomial follows the Moon around the Earth.
const MOON_SEGMENT: Days = Days::new(4.0);
/// Time that one polynomial follows the turn of the Earth.
const ORIENTATION_SEGMENT: Days = Days::new(0.25);
/// Shortest step of a search for rises and sets.
const MILLISECOND: Days = Days::new(0.001 / 86_400.0);

/// The observer, the Sun and, for moonlight, the Moon.
#[derive(Debug)]
pub(crate) struct WindowEphemeris {
    window: Interval<ModifiedJulianDate>,
    /// The observer at the start of the window.
    start: Orientation,
    orientation: Path<f64, 9>,
    earth: Path<AstronomicalUnits, 3>,
    moon: Option<Path<Kilometers, 3>>,
}

impl WindowEphemeris {
    pub fn new(
        window: Interval<ModifiedJulianDate>,
        observer: Observer,
        components: ComponentMask,
    ) -> Self {
        Self {
            window,
            start: Orientation::at(observer, window.start.to::<JD>()),
            orientation: Path::new(window, ORIENTATION_SEGMENT, |time| {
                Orientation::at(observer, time).elements()
            }),
            earth: Path::new(window, EARTH_SEGMENT, |time| {
                *Vsop87Ephemeris::earth_heliocentric(time).as_array()
            }),
            moon: components.contains(ComponentMask::MOON).then(|| {
                Path::new(window, MOON_SEGMENT, |time| {
                    *Vsop87Ephemeris::moon_geocentric(time).as_array()
                })
            }),
        }
    }

    pub fn orientation(&self, time: ModifiedJulianDate) -> Orientation {
        self.start.with_elements(self.orientation.at(time))
    }

    pub fn sun(&self, time: ModifiedJulianDate) -> SunPosition {
        SunPosition::opposite_to(Position::from_array_origin(self.earth.at(time)))
    }

    pub fn moon(&self, time: ModifiedJulianDate) -> MoonPosition {
        let moon = self.moon.as_ref().expect("moonlight is selected");
        Position::from_array_origin(moon.at(time))
    }

    /// When the Sun is lower than an altitude.
    pub fn sun_below(&self, altitude: Degrees) -> Vec<Interval<ModifiedJulianDate>> {
        self.above_zero(1.0, |time| {
            altitude - self.sun(time).seen_from(&self.orientation(time)).alt()
        })
    }

    /// When the Moon is above the horizon.
    pub fn moon_up(&self) -> Vec<Interval<ModifiedJulianDate>> {
        self.above_zero(1.0, |time| {
            let moon = self.orientation(time).position_of(self.moon(time));
            moon.direction().alt()
        })
    }

    /// When a target is higher than an altitude.
    pub fn target_above(
        &self,
        target: Target,
        altitude: Degrees,
    ) -> Vec<Interval<ModifiedJulianDate>> {
        self.above_zero(target.dec().cos(), |time| {
            self.orientation(time).direction_of(target).alt() - altitude
        })
    }

    /// When an altitude is positive. No change of sign is lost, unless it lasts less than a
    /// millisecond.
    ///
    /// The speed of an altitude has a limit. The Earth turns 361 degrees per day, of which
    /// less counts for an observer or a target near a pole. The motion of the Moon adds up
    /// to 16 degrees and its parallax up to 7. So an altitude keeps its sign for some time
    /// after each instant, and the search steps over that time.
    fn above_zero(
        &self,
        cos_declination: f64,
        altitude: impl Fn(ModifiedJulianDate) -> Degrees,
    ) -> Vec<Interval<ModifiedJulianDate>> {
        let nearest_pole = self.start.observer().lat.cos().min(cos_declination);
        let fastest = Degrees::new(370.0 * nearest_pole + 17.0);
        let (zero, end) = (Degrees::new(0.0), self.window.end);
        let (mut time, mut here) = (self.window.start, altitude(self.window.start));
        let mut start = (here > zero).then_some(time);
        let mut periods = Vec::new();
        while time < end {
            let quiet = Days::new(here.abs() / fastest);
            let next = (time + quiet.max(MILLISECOND)).min(end);
            let there = altitude(next);
            if (there > zero) != (here > zero) {
                // An altitude is a straight line during a millisecond.
                let edge = time + (next - time) * (here / (here - there));
                match start.take() {
                    Some(start) => periods.push(Interval::new(start, edge)),
                    None => start = Some(edge),
                }
            }
            (time, here) = (next, there);
        }
        periods.extend(start.map(|start| Interval::new(start, end)));
        periods
    }
}

/// Values that change smoothly: one polynomial for each of them and segment of time.
#[derive(Debug)]
struct Path<T, const VALUES: usize> {
    start: ModifiedJulianDate,
    segment: Days,
    polynomials: Vec<[[T; TERMS]; VALUES]>,
}

impl<T: cheby::ChebyScalar + Send, const VALUES: usize> Path<T, VALUES> {
    fn new(
        window: Interval<ModifiedJulianDate>,
        segment: Days,
        series: impl Fn(JulianDate) -> [T; VALUES] + Sync,
    ) -> Self {
        let nodes: [f64; TERMS] = cheby::nodes();
        let segments = ((window.length() / segment).ceil() as usize).max(1);
        let samples: Vec<_> = (0..segments * TERMS)
            .into_par_iter()
            .map(|i| {
                let elapsed = (i / TERMS) as f64 + 0.5 * (1.0 + nodes[i % TERMS]);
                series((window.start + segment * elapsed).to::<JD>())
            })
            .collect();
        let (segments, _) = samples.as_chunks::<TERMS>();
        let polynomials = segments
            .iter()
            .map(|nodes| {
                std::array::from_fn(|value| cheby::fit_coeffs(&nodes.map(|sample| sample[value])))
            })
            .collect();
        Self {
            start: window.start,
            segment,
            polynomials,
        }
    }

    fn at(&self, time: ModifiedJulianDate) -> [T; VALUES] {
        let elapsed = (time - self.start) / self.segment;
        // The end of the search belongs to the last segment.
        let index = (elapsed as usize).min(self.polynomials.len() - 1);
        let x = 2.0 * (elapsed - index as f64) - 1.0;
        debug_assert!(x.abs() < 1.0 + 1.0e-9, "{time} is outside the search");
        self.polynomials[index]
            .each_ref()
            .map(|polynomial| cheby::evaluate(polynomial, x))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::planning::transitions::discover;
    use siderust::catalogs::observatories::{EL_PARANAL, ROQUE_DE_LOS_MUCHACHOS};
    use siderust::qtty::Meters;

    fn place(longitude: f64, latitude: f64) -> Observer {
        let [longitude, latitude] = [longitude, latitude].map(Degrees::new);
        Observer::new(longitude, latitude, Meters::new(0.0))
    }

    #[test]
    fn polynomials_repeat_the_series_in_every_supported_decade() {
        let observer = EL_PARANAL.geodetic();
        for start in [37_300.0, 44_000.3, 51_544.5, 61_041.7, 63_500.0] {
            let start = ModifiedJulianDate::new(start);
            for days in [0.02, 37.3] {
                let window = Interval::new(start, start + Days::new(days));
                let ephemeris = WindowEphemeris::new(window, observer, ComponentMask::ALL);
                for i in 0..=250 {
                    let time = start + Days::new(days) * (f64::from(i) / 250.0);
                    let jd = time.to::<JD>();
                    let (ours, theirs) = (ephemeris.sun(time), SunPosition::at(jd));
                    let longitude = ours.longitude.abs_separation(theirs.longitude).value();
                    let distance = (ours.distance - theirs.distance).value().abs();
                    assert!(longitude < 1.0e-10, "{time}: {longitude} rad");
                    assert!(distance < 1.0e-10, "{time}: {distance} au");
                    let (ours, theirs) =
                        (ephemeris.moon(time), Vsop87Ephemeris::moon_geocentric(jd));
                    let error = ours.distance_to(&theirs) / theirs.distance();
                    assert!(error < 1.0e-9, "{time}: {error}");
                    let ours = ephemeris.orientation(time).elements();
                    let theirs = Orientation::at(observer, jd).elements();
                    for (ours, theirs) in ours.into_iter().zip(theirs) {
                        let error = (ours - theirs).abs();
                        assert!(error < 1.0e-10, "{time}: {error}");
                    }
                }
            }
        }
    }

    /// The instants when a period starts or ends inside its window.
    fn edges(
        periods: &[Interval<ModifiedJulianDate>],
        window: Interval<ModifiedJulianDate>,
    ) -> Vec<ModifiedJulianDate> {
        let edges = periods.iter().flat_map(|period| [period.start, period.end]);
        edges
            .filter(|&edge| edge != window.start && edge != window.end)
            .collect()
    }

    #[test]
    fn events_are_those_of_point_evaluations() {
        let millisecond = Days::new(0.001 / 86_400.0);
        let mut found = 0;
        for (observer, start, days) in [
            (EL_PARANAL.geodetic(), 61_041.0, 45.0),
            (ROQUE_DE_LOS_MUCHACHOS.geodetic(), 44_239.3, 30.0),
            // The last nights of the season, and then a Sun that stays above -18 degrees.
            (place(18.9553, 69.6492), 61_109.5, 40.0),
            // The Moon stays up, or down, for two weeks.
            (place(0.0, 89.0), 61_030.0, 30.0),
        ] {
            let start = ModifiedJulianDate::new(start);
            let window = Interval::new(start, start + Days::new(days));
            let ephemeris = WindowEphemeris::new(window, observer, ComponentMask::MOON);
            let point = |time: ModifiedJulianDate| {
                let time = time.to::<JD>();
                (Orientation::at(observer, time), time)
            };
            let sun_at = |time| {
                let (observer, time) = point(time);
                SunPosition::at(time).seen_from(&observer).alt()
            };
            let moon_at = |time| {
                let (observer, time) = point(time);
                let moon = observer.position_of(Vsop87Ephemeris::moon_geocentric(time));
                moon.direction().alt()
            };
            let mut check = |periods: &[_], is_inside: &dyn Fn(ModifiedJulianDate) -> bool| {
                for edge in edges(periods, window) {
                    assert_ne!(
                        is_inside(edge - millisecond),
                        is_inside(edge + millisecond),
                        "{edge}"
                    );
                    found += 1;
                }
            };
            for limit in [-18.0, -10.0, 0.0].map(Degrees::new) {
                check(&ephemeris.sun_below(limit), &|time| sun_at(time) < limit);
            }
            check(&ephemeris.moon_up(), &|time| {
                moon_at(time) > Degrees::new(0.0)
            });
        }
        assert!(found > 600, "{found}");
    }

    #[test]
    fn a_moon_that_hardly_rises_is_not_missed() {
        // On 2026 January 15 the Moon is up for less and less time towards the north, and
        // north of 61.257 degrees it does not rise.
        let start = ModifiedJulianDate::new(61_055.0);
        let window = Interval::new(start, start + Days::new(1.0));
        let mut visible = Vec::new();
        for step in 0..60 {
            let observer = place(0.0, 61.254 + 0.0001 * f64::from(step));
            let ephemeris = WindowEphemeris::new(window, observer, ComponentMask::MOON);
            let is_up = |time| {
                let moon = ephemeris.moon(time);
                let seen = ephemeris.orientation(time).position_of(moon);
                Ok(seen.direction().alt() > Degrees::new(0.0))
            };
            let expected = discover(&[window], 1.0 / 86_400.0, is_up).unwrap();
            let periods = ephemeris.moon_up();
            assert_eq!(edges(&periods, window).len(), expected.len());
            visible.extend(periods.iter().map(Interval::length));
        }
        assert!((10..50).contains(&visible.len()), "{}", visible.len());
        assert!(visible.is_sorted_by(|a, b| a > b));
        assert!(visible.last().unwrap() < &Days::new(60.0 / 86_400.0));
    }

    /// Siderust 0.15.1 loses some, which depend on the start of the search.
    #[test]
    fn no_rise_or_set_is_lost() {
        let (moon, sun, star) = (Degrees::new(0.0), Degrees::new(-18.0), Degrees::new(30.0));
        let target = Target::new(Degrees::new(83.6), Degrees::new(22.0));
        for (site, observer) in [
            place(-70.3163, -24.6834),
            place(-17.892, 28.762),
            place(18.9553, 69.6492),
            place(100.0, 0.0),
            place(0.0, -90.0),
        ]
        .into_iter()
        .enumerate()
        {
            for run in 0..6 {
                let start = 61_041.000_8 + 60.0 * f64::from(run) + 0.1 * site as f64;
                let start = ModifiedJulianDate::new(start);
                let window = Interval::new(start, start + Days::new(60.0));
                let ephemeris = WindowEphemeris::new(window, observer, ComponentMask::ALL);
                let found = [
                    ephemeris.moon_up(),
                    ephemeris.sun_below(sun),
                    ephemeris.target_above(target, star),
                ];
                for step in 0..60 * 288 {
                    let time = start + Days::new(f64::from(step) / 288.0);
                    let here = ephemeris.orientation(time);
                    let altitudes = [
                        here.position_of(ephemeris.moon(time)).direction().alt() - moon,
                        sun - ephemeris.sun(time).seen_from(&here).alt(),
                        here.direction_of(target).alt() - star,
                    ];
                    for (periods, altitude) in found.iter().zip(altitudes) {
                        let inside = periods.iter().any(|p| p.start <= time && time <= p.end);
                        assert_eq!(inside, altitude > Degrees::new(0.0), "{time}: {altitude}");
                    }
                }
            }
        }
    }
}
