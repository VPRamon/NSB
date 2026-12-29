// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Positions of the Sun and the Moon during a search.
//!
//! The series of these positions take most of the time of an evaluation, and all the
//! targets of a search need the same ones. So each series is evaluated once, at the nodes
//! of the Chebyshev polynomials that then replace it. They repeat it within its own
//! rounding error, about 1e-11 of the distance of the Sun and 1e-10 of that of the Moon.

use crate::components::moonlight::MoonPosition;
use crate::components::sun::SunPosition;
use crate::evaluator::ComponentMask;
use rayon::prelude::*;
use siderust::coordinates::cartesian::Position;
use siderust::coordinates::centers::ReferenceCenter;
use siderust::coordinates::frames::EclipticMeanJ2000;
use siderust::ephemeris::{Ephemeris, Vsop87Ephemeris};
use siderust::qtty::{AstronomicalUnit, Days, Kilometer, LengthUnit, Quantity};
use siderust::time::{Interval, ModifiedJulianDate};
use siderust::JulianDate;
use tempoch::JD;

/// Coefficients of a polynomial.
const TERMS: usize = 12;
/// Time that one polynomial follows the Earth around the Sun.
const EARTH_SEGMENT: Days = Days::new(8.0);
/// Time that one polynomial follows the Moon around the Earth.
const MOON_SEGMENT: Days = Days::new(4.0);

/// What the selected components need to know about the Sun and the Moon.
#[derive(Debug)]
pub(crate) struct WindowEphemeris {
    earth: Option<Path<AstronomicalUnit>>,
    moon: Option<Path<Kilometer>>,
}

impl WindowEphemeris {
    pub fn new(window: Interval<ModifiedJulianDate>, components: ComponentMask) -> Self {
        let needs_moon = components.contains(ComponentMask::MOON);
        // The phase of the Moon depends on the Sun.
        let needs_sun = needs_moon || components.contains(ComponentMask::ZODIACAL);
        Self {
            earth: needs_sun
                .then(|| Path::new(window, EARTH_SEGMENT, Vsop87Ephemeris::earth_heliocentric)),
            moon: needs_moon
                .then(|| Path::new(window, MOON_SEGMENT, Vsop87Ephemeris::moon_geocentric)),
        }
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

/// Path of a body: one polynomial for each axis and segment of time.
#[derive(Debug)]
struct Path<U: LengthUnit> {
    start: ModifiedJulianDate,
    segment: Days,
    polynomials: Vec<[[Quantity<U>; TERMS]; 3]>,
}

impl<U: LengthUnit + Send> Path<U> {
    fn new<C: ReferenceCenter>(
        window: Interval<ModifiedJulianDate>,
        segment: Days,
        series: fn(JulianDate) -> Position<C, EclipticMeanJ2000, U>,
    ) -> Self {
        let nodes: [f64; TERMS] = cheby::nodes();
        let segments = ((window.length() / segment).ceil() as usize).max(1);
        let positions: Vec<_> = (0..segments * TERMS)
            .into_par_iter()
            .map(|i| {
                let elapsed = (i / TERMS) as f64 + 0.5 * (1.0 + nodes[i % TERMS]);
                *series((window.start + segment * elapsed).to::<JD>()).as_array()
            })
            .collect();
        let (segments, _) = positions.as_chunks::<TERMS>();
        let polynomials = segments
            .iter()
            .map(|nodes| {
                std::array::from_fn(|axis| cheby::fit_coeffs(&nodes.map(|position| position[axis])))
            })
            .collect();
        Self {
            start: window.start,
            segment,
            polynomials,
        }
    }

    fn at(&self, time: ModifiedJulianDate) -> [Quantity<U>; 3] {
        let elapsed = (time - self.start) / self.segment;
        // The end of the search belongs to the last segment.
        let index = (elapsed as usize).min(self.polynomials.len() - 1);
        let x = 2.0 * (elapsed - index as f64) - 1.0;
        debug_assert!(x.abs() < 1.0 + 1.0e-9, "{time} is outside the search");
        self.polynomials[index]
            .each_ref()
            .map(|axis| cheby::evaluate(axis, x))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn polynomials_repeat_the_series_in_every_supported_decade() {
        for start in [37_300.0, 44_000.3, 51_544.5, 61_041.7, 63_500.0] {
            let start = ModifiedJulianDate::new(start);
            for days in [0.02, 37.3] {
                let window = Interval::new(start, start + Days::new(days));
                let ephemeris = WindowEphemeris::new(window, ComponentMask::ALL);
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
                }
            }
        }
    }

    #[test]
    fn only_the_selected_components_cost_series() {
        let start = ModifiedJulianDate::new(61_041.0);
        let window = Interval::new(start, start + Days::new(1.0));
        let prepared = |components| {
            let ephemeris = WindowEphemeris::new(window, components);
            (ephemeris.earth.is_some(), ephemeris.moon.is_some())
        };
        assert_eq!(prepared(ComponentMask::AIRGLOW), (false, false));
        assert_eq!(prepared(ComponentMask::ZODIACAL), (true, false));
        assert_eq!(prepared(ComponentMask::MOON), (true, true));
    }
}
