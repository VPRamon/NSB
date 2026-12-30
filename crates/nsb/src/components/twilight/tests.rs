// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Twilight against the measurements behind it and against independent ones.

use super::*;
use crate::spectra::BAND;

const TOWARDS_SUN: f64 = 0.0;
const AWAY_FROM_SUN: f64 = 180.0;

/// A direction with its altitude and its azimuth from the Sun, in degrees.
fn towards(altitude: f64, azimuth: f64) -> HorizontalTarget {
    HorizontalTarget::new(Degrees::new(altitude), Degrees::new(250.0 + azimuth))
}

/// Twilight at Paranal for an altitude of the Sun in degrees.
fn paranal(sun: f64) -> Result<TwilightSky> {
    TwilightSky::new(towards(sun, TOWARDS_SUN), PARANAL_PRESSURE)
}

fn radiance(sky: &TwilightSky, altitude: f64, azimuth: f64) -> f64 {
    let light = sky.light(towards(altitude, azimuth)).unwrap();
    light.integrated.value()
}

/// Magnitude of the zenith per square arcsecond, from the ratio of the sky to the Sun.
fn magnitude(sky: &TwilightSky, filter: &Filter) -> f64 {
    let sample = (filter.wavelength - BAND[0]).value() as usize;
    let per_steradian = sky.zenith.at(sample).value() / solar::photons()[sample];
    let per_square_arcsecond = per_steradian * SquareArcseconds::new(1.0).to::<Steradian>().value();
    filter.sun - 2.5 * per_square_arcsecond.log10()
}

fn add_magnitudes(a: f64, b: f64) -> f64 {
    -2.5 * (10.0_f64.powf(-0.4 * a) + 10.0_f64.powf(-0.4 * b)).log10()
}

#[test]
fn zenith_with_the_dark_sky_follows_the_measured_twilight() {
    for tenths in -150..=-110 {
        let sun = f64::from(tenths) / 10.0;
        let sky = paranal(sun).unwrap();
        for filter in &FILTERS {
            let x = -sun - 5.0;
            let [a, b, c] = filter.twilight;
            let measured = a + b * x + c * x * x;
            let model = add_magnitudes(magnitude(&sky, filter), filter.dark);
            let error = model - measured;
            // The measurements scatter by 0.12 to 0.29 mag around their own curve.
            assert!(
                error.abs() < 0.2,
                "Sun {sun}°, {}: {error}",
                filter.wavelength
            );
        }
    }
}

#[test]
fn level_agrees_with_the_independent_fit_of_yoachim() {
    // Flux of the twilight at the zenith with the Sun at −12°, in units of the dark sky
    // (Yoachim et al. 2016, Table 4). The model takes only the decay from that table.
    let sky = paranal(-12.0).unwrap();
    for (filter, ratio) in FILTERS.iter().zip([13.40, 15.49, 4.78, 3.35_f64]) {
        let theirs = filter.dark - 2.5 * ratio.log10();
        let error = magnitude(&sky, filter) - theirs;
        assert!(error.abs() < 0.13, "{}: {error}", filter.wavelength);
    }
}

#[test]
fn sky_is_brighter_towards_the_sun_and_near_the_horizon() {
    let sky = paranal(-13.0).unwrap();
    let zenith = radiance(&sky, 90.0, TOWARDS_SUN);
    let relative = |altitude: f64, azimuth: f64| radiance(&sky, altitude, azimuth) / zenith;
    // 1.99 airmasses, 0.99 more than the zenith: 10^(0.99·0.62) and 10^(0.99·0.30).
    assert!((relative(30.0, TOWARDS_SUN) - 4.12).abs() < 0.01);
    assert!((relative(30.0, AWAY_FROM_SUN) - 1.98).abs() < 0.01);
    // Nothing changes behind the observer, and both sides of the Sun are equal.
    assert_eq!(relative(40.0, 90.0), relative(40.0, AWAY_FROM_SUN));
    assert!((relative(40.0, 50.0) - relative(40.0, -50.0)).abs() < 1.0e-12);
    // The zenith has no azimuth, and it is the darkest direction.
    assert!((relative(90.0, AWAY_FROM_SUN) - 1.0).abs() < 1.0e-6);
    for altitude in 24..90 {
        for azimuth in (0..360).step_by(15) {
            assert!(relative(f64::from(altitude), f64::from(azimuth)) > 1.0);
        }
    }
}

#[test]
fn lower_sites_have_a_brighter_twilight() {
    let at = |pressure| {
        let sun = towards(-11.0, TOWARDS_SUN);
        let sky = TwilightSky::new(sun, Hectopascals::new(pressure)).unwrap();
        radiance(&sky, 90.0, TOWARDS_SUN)
    };
    // Crimea against Paranal: 0.27 ± 0.03 mag (Patat et al. 2006, Sect. 4).
    let difference = 2.5 * (at(961.0) / at(743.0)).log10();
    assert!((difference - 0.27).abs() < 0.03, "{difference}");
}

#[test]
fn twilight_fades_without_a_step_until_it_is_negligible() {
    let zenith = |sun: f64| radiance(&paranal(sun).unwrap(), 90.0, TOWARDS_SUN);
    // Radiance from 300 to 650 nm. A dark sky has about 0.25.
    for (sun, expected) in [
        (-11.0, 4.79),
        (-14.0, 0.309),
        (-16.0, 0.050),
        (-18.0, 0.0081),
    ] {
        let error = zenith(sun) / expected - 1.0;
        assert!(error.abs() < 0.01, "Sun {sun}°: {}", zenith(sun));
    }
    for tenths in -400..-110 {
        let sun = f64::from(tenths) / 10.0;
        let ratio = zenith(sun + 0.1) / zenith(sun);
        // Between the slowest and the fastest decay of the four filters.
        assert!((1.093..1.103).contains(&ratio), "Sun {sun}°: {ratio}");
    }
    assert!(zenith(-90.0) > 0.0);
}

#[test]
fn parts_of_the_band_add_up() {
    let (sky, direction) = (paranal(-12.5).unwrap(), towards(50.0, 30.0));
    let edges = [300.0, 366.0, 366.5, 480.25, 650.0].map(Nanometers::new);
    let parts = edges.windows(2).map(|edge| {
        let part = sky.between(direction, [edge[0], edge[1]]).unwrap();
        part.value()
    });
    let whole = sky.light(direction).unwrap().integrated;
    assert!((parts.sum::<f64>() / whole.value() - 1.0).abs() < 1.0e-12);
    assert_eq!(sky.between(direction, BAND).unwrap(), whole);
}

#[test]
fn sky_outside_the_model_is_an_error() {
    let fails = |sun, altitude| {
        let light = paranal(sun).and_then(|sky| sky.light(towards(altitude, TOWARDS_SUN)));
        matches!(light, Err(NsbError::OutOfRange(_)))
    };
    assert!(!fails(-11.0, 24.0));
    // A search may stop a little beyond the edge.
    assert!(!fails(-11.0 + 1.0e-5, 90.0));
    assert!(fails(-10.999, 90.0));
    assert!(fails(40.0, 90.0));
    assert!(fails(-12.0, 23.99));
    assert!(fails(-12.0, -5.0));
}
