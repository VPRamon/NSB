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
use crate::evaluator::{ComponentMask, Observer, Orientation};
use rayon::prelude::*;
use siderust::coordinates::cartesian::Position;
use siderust::ephemeris::{Ephemeris, Vsop87Ephemeris};
use siderust::qtty::{AstronomicalUnits, Days, Kilometers};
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

/// Where the observer looks, and what the selected components need to know about the Sun
/// and the Moon.
#[derive(Debug)]
pub(crate) struct WindowEphemeris {
    orientation: Path<f64, 9>,
    earth: Option<Path<AstronomicalUnits, 3>>,
    moon: Option<Path<Kilometers, 3>>,
}

impl WindowEphemeris {
    pub fn new(
        window: Interval<ModifiedJulianDate>,
        observer: Observer,
        components: ComponentMask,
    ) -> Self {
        let needs_moon = components.contains(ComponentMask::MOON);
        // The phase of the Moon depends on the Sun.
        let needs_sun = needs_moon || components.contains(ComponentMask::ZODIACAL);
        Self {
            orientation: Path::new(window, ORIENTATION_SEGMENT, |time| {
                Orientation::at(observer, time).elements()
            }),
            earth: needs_sun.then(|| {
                Path::new(window, EARTH_SEGMENT, |time| {
                    *Vsop87Ephemeris::earth_heliocentric(time).as_array()
                })
            }),
            moon: needs_moon.then(|| {
                Path::new(window, MOON_SEGMENT, |time| {
                    *Vsop87Ephemeris::moon_geocentric(time).as_array()
                })
            }),
        }
    }

    pub fn orientation(&self, time: ModifiedJulianDate) -> Orientation {
        Orientation::from_elements(self.orientation.at(time))
    }

    pub fn sun(&self, time: ModifiedJulianDate) -> SunPosition {
        let earth = self.earth.as_ref().expect("a component needs the Sun");
        SunPosition::opposite_to(Position::from_array_origin(earth.at(time)))
    }

    pub fn moon(&self, time: ModifiedJulianDate) -> MoonPosition {
        let moon = self.moon.as_ref().expect("a component needs the Moon");
        Position::from_array_origin(moon.at(time))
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
    use siderust::catalogs::observatories::EL_PARANAL;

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

    #[test]
    fn only_the_selected_components_cost_series() {
        let start = ModifiedJulianDate::new(61_041.0);
        let window = Interval::new(start, start + Days::new(1.0));
        let prepared = |components| {
            let ephemeris = WindowEphemeris::new(window, EL_PARANAL.geodetic(), components);
            (ephemeris.earth.is_some(), ephemeris.moon.is_some())
        };
        assert_eq!(prepared(ComponentMask::AIRGLOW), (false, false));
        assert_eq!(prepared(ComponentMask::ZODIACAL), (true, false));
        assert_eq!(prepared(ComponentMask::MOON), (true, true));
    }
}
