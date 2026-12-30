// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Observable contract of the default Starlight propagation.
//!
//! The optical factors themselves are checked against an independent quadrature
//! in the unit tests of `components::starlight::propagation`.

mod common;

use chrono::{DateTime, Utc};
use common::starlight_test_provenance;
use nsb::components::starlight::{StarlightMap, StarlightPixel};
use nsb::units::radiometry::PhotonsPerSquareCentimeterNanosecondSteradian as Radiance;
use nsb::units::radiometry::S10s;
use nsb::{
    ComponentCalibrationStatus, ComponentMask, HorizontalTarget, NsbComponent, NsbEvaluator,
    NsbModelConfig, Observer, PointQuery, StarlightExtinction, StarlightProduct, Target,
    TargetDirection, ThresholdQuery, DEG,
};
use siderust::catalogs::observatories::EL_PARANAL;
use siderust::healpix::{HealpixGrid, HealpixOrdering, Nside};
use siderust::qtty::{Degrees, Second};
use tempoch::{Period, Time, UTC};

fn utc(text: &str) -> Time<UTC> {
    Time::<UTC>::from_chrono(text.parse::<DateTime<Utc>>().unwrap())
}

fn galactic_centre() -> Target {
    Target::new(266.41683 * DEG, -29.00781 * DEG)
}

fn config(extinction: StarlightExtinction) -> NsbModelConfig {
    let map = StarlightMap::from_csv_str(
        include_str!("data/starlight_fixture_map.csv"),
        starlight_test_provenance(),
    )
    .unwrap();
    NsbModelConfig::generic_clear_sky()
        .with_starlight_product(StarlightProduct::with_experimental_map(map))
        .with_starlight_extinction(extinction)
}

fn starlight(
    evaluator: &NsbEvaluator,
    time: Time<UTC>,
    target: impl Into<TargetDirection>,
) -> NsbComponent {
    let query = PointQuery::new(EL_PARANAL.geodetic(), time, target)
        .with_components(ComponentMask::STARLIGHT);
    evaluator.evaluate(&query).unwrap().components.remove(0)
}

/// Value printed by NSB 0.3.0 for this direction at any instant.
#[test]
fn no_extinction_reproduces_the_previous_model_exactly() {
    if !StarlightProduct::bundled_production_available() {
        return;
    }
    let config =
        NsbModelConfig::generic_clear_sky().with_starlight_extinction(StarlightExtinction::None);
    let evaluator = NsbEvaluator::with_config(config).unwrap();
    for time in ["00:30", "02:30", "04:15", "06:30", "16:00"] {
        let component = starlight(
            &evaluator,
            utc(&format!("2026-06-14T{time}:00Z")),
            galactic_centre(),
        );
        assert_eq!(component.integrated.value(), 0.12363382703189044, "{time}");
        assert_eq!(
            component.metadata.status,
            ComponentCalibrationStatus::Production
        );
    }
}

#[test]
fn starlight_dims_towards_the_horizon_and_vanishes_below_it() {
    let evaluator =
        NsbEvaluator::with_config(config(StarlightExtinction::SolarShapeFirstOrder)).unwrap();
    let source = NsbEvaluator::with_config(config(StarlightExtinction::None)).unwrap();
    let time = utc("2026-06-14T04:15:00Z");
    // The fixture varies over the sky, so follow one direction through the night.
    let mut fractions = Vec::new();
    for hour in 0..24 {
        let time = time + Second::new(3600.0 * f64::from(hour));
        let ground = starlight(&evaluator, time, galactic_centre()).integrated;
        let above = starlight(&source, time, galactic_centre()).integrated;
        fractions.push(ground / above);
    }
    let highest = fractions.iter().copied().fold(0.0, f64::max);
    assert!(highest > 0.8 && highest < 1.0, "{fractions:?}");
    assert!(fractions.contains(&0.0), "{fractions:?}");
    for altitude in [-60.0, -1.0] {
        let target = HorizontalTarget::new(Degrees::new(altitude), Degrees::new(10.0));
        assert_eq!(starlight(&evaluator, time, target).integrated.value(), 0.0);
        assert!(starlight(&source, time, target).integrated.value() > 0.0);
    }
}

#[test]
fn the_light_of_one_instant_reproduces_each_evaluation() {
    let ground =
        NsbEvaluator::with_config(config(StarlightExtinction::SolarShapeFirstOrder)).unwrap();
    let source = NsbEvaluator::with_config(config(StarlightExtinction::None)).unwrap();
    let (observer, time) = (EL_PARANAL.geodetic(), utc("2026-06-14T04:15:00Z"));
    let air = ground.starlight_propagation(observer, time).unwrap();
    let mut scattered = Vec::new();
    for (altitude, azimuth) in [(15.0, 200.0), (15.0, 20.0), (40.0, 200.0), (89.0, 200.0)] {
        let target = HorizontalTarget::new(Degrees::new(altitude), Degrees::new(azimuth));
        let air = air.towards(target).unwrap();
        let above = starlight(&source, time, target).integrated.value();
        let expected = air.direct.value() * above + air.scattered.value();
        let actual = starlight(&ground, time, target).integrated.value();
        // Aberration moves the evaluated altitude by up to 20 arcseconds.
        assert!((actual / expected - 1.0).abs() < 1e-3, "{altitude}");
        scattered.push(air.scattered.value());
    }
    // The sky is not equally bright on both sides.
    assert!(
        (scattered[0] / scattered[1] - 1.0).abs() > 0.01,
        "{scattered:?}"
    );

    let direction = |altitude| HorizontalTarget::new(Degrees::new(altitude), Degrees::new(10.0));
    let below = air.towards(direction(-5.0)).unwrap();
    assert_eq!((below.direct.value(), below.scattered.value()), (0.0, 0.0));
    assert!(air.towards(direction(f64::NAN)).is_err());
    let above = source.starlight_propagation(observer, time).unwrap();
    let above = above.towards(direction(-5.0)).unwrap();
    assert_eq!((above.direct.value(), above.scattered.value()), (1.0, 0.0));

    let nowhere = Observer::new_raw(observer.lon, Degrees::new(f64::NAN), observer.height);
    assert!(ground.starlight_propagation(nowhere, time).is_err());
    let beyond_predictions = utc("2090-01-01T00:00:00Z");
    assert!(ground
        .starlight_propagation(observer, beyond_predictions)
        .is_err());
}

/// The prediction is linear in the map. Its response to the error of each pixel,
/// or to that of all of them at once, is then the exact uncertainty of an
/// independent error or of a shared one.
#[test]
fn uncertainties_are_the_response_to_the_errors_of_the_map() {
    const PIXELS: usize = 192;
    let statistical = |i: usize| 0.004 * (1 + i % 3) as f64;
    let systematic = |i: usize| 0.003 * (1 + i % 5) as f64;
    let at_ground = |error: &dyn Fn(usize) -> f64| {
        let grid = HealpixGrid::new(Nside::new(4).unwrap(), HealpixOrdering::Ring).unwrap();
        let pixels = (0..PIXELS)
            .map(|i| {
                let value = 0.1 + 0.05 * (i as f64).sin() + error(i);
                let [sigma, shared] = [statistical(i), systematic(i)];
                let [value, sigma, shared, total] =
                    [value, sigma, shared, sigma.hypot(shared)].map(Radiance::new);
                StarlightPixel::new(value, S10s::new(0.0), S10s::new(0.0))
                    .with_uncertainties(sigma, shared, total)
            })
            .collect();
        let map = StarlightMap::from_healpix(grid, pixels, starlight_test_provenance()).unwrap();
        let config = NsbModelConfig::generic_clear_sky()
            .with_starlight_product(StarlightProduct::with_experimental_map(map));
        let target = HorizontalTarget::new(Degrees::new(30.0), Degrees::new(200.0));
        let evaluator = NsbEvaluator::with_config(config).unwrap();
        starlight(&evaluator, utc("2026-06-14T04:15:00Z"), target)
    };
    let nominal = at_ground(&|_| 0.0);
    let response = |error: &dyn Fn(usize) -> f64| {
        at_ground(error).integrated.value() - nominal.integrated.value()
    };
    let independent = (0..PIXELS)
        .map(|k| response(&|i| if i == k { statistical(i) } else { 0.0 }).powi(2))
        .sum::<f64>()
        .sqrt();
    let shared = response(&systematic);
    let close = |actual: Option<Radiance>, expected: f64, tolerance: f64| {
        let actual = actual.unwrap().value();
        assert!(
            (actual / expected - 1.0).abs() < tolerance,
            "{actual} {expected}"
        );
    };
    // The formula leaves out that the pixel also scatters its light. That adds 0.8 % with
    // these 192 pixels, and a thousand times less with those of the bundled map.
    close(nominal.statistical_uncertainty, independent, 1e-2);
    close(nominal.systematic_uncertainty, shared, 1e-9);
    close(nominal.total_uncertainty, independent.hypot(shared), 1e-2);
}

#[test]
fn metadata_names_the_propagation_and_does_not_claim_production() {
    let evaluator = NsbEvaluator::new().unwrap();
    if !StarlightProduct::bundled_production_available() {
        return;
    }
    let component = starlight(&evaluator, utc("2026-06-14T04:15:00Z"), galactic_centre());
    let described = evaluator
        .describe_components(EL_PARANAL.geodetic(), ComponentMask::STARLIGHT)
        .unwrap()
        .remove(0);
    assert_eq!(component.metadata, described.metadata);
    assert_eq!(
        component.metadata.status,
        ComponentCalibrationStatus::GenericClearSky
    );
    assert!(component
        .metadata
        .provenance
        .contains("solar-shape-first-order"));
    assert!(component
        .metadata
        .validated_domain
        .contains("solar spectral shape"));
}

/// Every minute of a day must agree with the periods found by the search.
#[test]
fn windows_agree_with_point_evaluations_for_both_kinds_of_target() {
    let evaluator =
        NsbEvaluator::with_config(config(StarlightExtinction::SolarShapeFirstOrder)).unwrap();
    let start = utc("2026-06-14T00:00:00Z");
    let window = Period::new(start, start + Second::new(86_400.0));
    let targets: [TargetDirection; 2] = [
        galactic_centre().into(),
        HorizontalTarget::new(Degrees::new(40.0), Degrees::new(120.0)).into(),
    ];
    for target in targets {
        let samples: Vec<_> = (0..1440)
            .map(|minute| {
                let time = start + Second::new(60.0 * f64::from(minute) + 7.0);
                (time, starlight(&evaluator, time, target).integrated)
            })
            .collect();
        let brightest = samples
            .iter()
            .map(|(_, value)| value.value())
            .fold(0.0, f64::max);
        for share in [0.5, 0.9] {
            let threshold = Radiance::new(brightest * share);
            let query = ThresholdQuery::new(EL_PARANAL.geodetic(), target, window, threshold)
                .with_components(ComponentMask::STARLIGHT)
                .with_sun_altitude_ceiling(None)
                .with_target_altitude_floor(None);
            let periods = evaluator.periods_below_threshold(&query).unwrap().periods;
            assert!(!periods.is_empty());
            let below = samples.iter().filter(|(_, v)| *v <= threshold).count();
            assert!(below > 0 && below < samples.len(), "{share}: {below}");
            for (time, value) in &samples {
                // Boundaries may move inwards by the refinement tolerance.
                let near_edge = periods.iter().any(|p| {
                    (*time - p.start).value().abs() < 0.5 || (*time - p.end).value().abs() < 0.5
                });
                let inside = periods.iter().any(|p| p.start <= *time && *time <= p.end);
                assert!(
                    near_edge || inside == (*value <= threshold),
                    "{target:?} {time:?} {value:?}"
                );
            }
        }
    }
}
