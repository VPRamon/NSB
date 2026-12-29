// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Window searches with twilight.
use super::discovery_tests::{assert_matches, reference};
use super::{intervals, prepare, threshold};
use crate::components::sun::SunPosition;
use crate::evaluator::{HorizontalTarget, Orientation};
use crate::units::radiometry::PhotonsPerSquareCentimeterNanosecondSteradian as Radiance;
use crate::{
    ComponentMask, NsbError, Observer, PointQuery, Target, TargetDirection, ThresholdQuery, DEG,
};
use siderust::catalogs::observatories::{EL_PARANAL, ROQUE_DE_LOS_MUCHACHOS};
use siderust::qtty::{Degrees, Seconds};
use tempoch::{Period, Time, JD, TT, UTC};

const SKY: ComponentMask = ComponentMask::ALL.union(ComponentMask::TWILIGHT);

fn query(observer: Observer, target: TargetDirection, threshold: f64) -> ThresholdQuery {
    let start = "2026-04-14T12:00:00Z".parse::<chrono::DateTime<chrono::Utc>>();
    let start = Time::<UTC>::from_chrono(start.unwrap());
    ThresholdQuery::new(
        observer,
        target,
        Period::new(start, start + Seconds::new(86_400.0)),
        Radiance::new(threshold),
    )
    .with_components(SKY)
    .with_sun_altitude_ceiling(None)
    .with_target_altitude_floor(Some(Degrees::new(30.5)))
}

/// Two targets that stay up at dusk or dawn, and three fixed directions.
fn targets() -> [TargetDirection; 5] {
    let fixed = |alt: f64, az: f64| HorizontalTarget::new(alt * DEG, az * DEG).into();
    [
        Target::new(266.41683 * DEG, -29.00781 * DEG).into(),
        Target::new(150.0 * DEG, 5.0 * DEG).into(),
        fixed(40.0, 250.0),
        fixed(60.0, 10.0),
        fixed(90.0, 0.0),
    ]
}

fn sun_altitude(observer: Observer, time: Time<UTC>) -> Degrees {
    let jd = time.to::<TT>().to::<JD>();
    let sun = SunPosition::at(jd).seen_from(&Orientation::at(observer, jd));
    sun.alt()
}

#[test]
fn searches_with_twilight_match_an_exact_scan() {
    let evaluator = super::test_fixtures::continuum_default_evaluator();
    let mut in_twilight = 0;
    for site in [EL_PARANAL.geodetic(), ROQUE_DE_LOS_MUCHACHOS.geodetic()] {
        for (i, target) in targets().into_iter().enumerate() {
            for (threshold, ceiling) in [(0.35, None), (0.7, Some(-9.0)), (2.0, Some(-13.0))] {
                let mut q = query(site, target, threshold)
                    .with_sun_altitude_ceiling(ceiling.map(Degrees::new));
                if matches!(target, TargetDirection::Horizontal(_)) {
                    // The pixels of the star map that cross a fixed direction make too many
                    // short periods for the scan.
                    q.components -= ComponentMask::STARLIGHT;
                }
                let context = evaluator.prepare_site_window_context(&q).unwrap();
                let prepared = prepare::prepare_target_threshold(&evaluator, &context, &q).unwrap();
                let found = evaluator
                    .periods_below_threshold_with_context(&context, &q)
                    .unwrap()
                    .periods;
                let periods = found.iter().copied();
                let actual: Vec<_> = periods.map(intervals::utc_period_to_tt_mjd).collect();
                let expected = reference(&evaluator, &prepared, &q, 60.0);
                let label = format!("target {i}, limit {threshold}");
                assert_matches(&actual, &expected, &label);
                for edge in found.iter().flat_map(|period| [period.start, period.end]) {
                    let sun = sun_altitude(site, edge);
                    let highest = Degrees::new(ceiling.unwrap_or(-11.0).min(-11.0) + 1.0e-4);
                    assert!(sun <= highest, "{sun}");
                    in_twilight += usize::from(sun > Degrees::new(-17.5));
                }
            }
        }
    }
    assert!(in_twilight > 20, "{in_twilight}");
}

#[test]
fn a_search_has_the_twilight_of_a_point() {
    let evaluator = super::test_fixtures::continuum_default_evaluator();
    let site = EL_PARANAL.geodetic();
    for target in targets() {
        let q = query(site, target, 0.5);
        let context = evaluator.prepare_site_window_context(&q).unwrap();
        let prepared = prepare::prepare_target_threshold(&evaluator, &context, &q).unwrap();
        for window in &prepared.candidate_windows {
            for fraction in [0.0, 0.01, 0.03, 0.5, 0.96, 1.0] {
                let instant = window.start + window.length() * fraction;
                let time = intervals::tt_mjd_to_utc_time(instant);
                let search = threshold::evaluate_integrated(&evaluator, &prepared, instant);
                let point = PointQuery::new(site, time, target).with_components(SKY);
                let point = evaluator.evaluate(&point).unwrap();
                let error = search.unwrap().value() / point.integrated.value() - 1.0;
                assert!(error.abs() < 1.0e-9, "{error}");
                let twilight = point.components.last().unwrap();
                assert_eq!(twilight.name, "twilight");
                assert!(twilight.integrated.value() > 0.0);
            }
        }
    }
}

#[test]
fn a_search_without_a_sun_limit_never_accepts_the_day() {
    let evaluator = super::test_fixtures::continuum_default_evaluator();
    let site = EL_PARANAL.geodetic();
    // Up from dusk to dawn, so only the light of the sky limits the night.
    let zenith = HorizontalTarget::new(90.0 * DEG, 0.0 * DEG).into();
    let mut with_twilight = query(site, zenith, 0.6);
    with_twilight.components = SKY - ComponentMask::STARLIGHT - ComponentMask::MOON;
    let mut without = with_twilight.clone();
    without.components -= ComponentMask::TWILIGHT;
    let hours = |q: &ThresholdQuery| {
        let periods = evaluator.periods_below_threshold(q).unwrap().periods;
        let seconds = periods.iter().map(|p| (p.end - p.start).value());
        (periods.len(), seconds.sum::<f64>() / 3600.0)
    };
    // The other components do not know that it is day. Only the zodiacal light beside the
    // Sun is too bright.
    assert!(hours(&without).1 > 23.0);
    let (nights, dark) = hours(&with_twilight);
    assert_eq!(nights, 1);
    // From about −14° to −14°: longer than the astronomical night, shorter than −11°.
    let limited = |sun: f64| {
        let limit = Some(Degrees::new(sun));
        hours(&without.clone().with_sun_altitude_ceiling(limit)).1
    };
    assert!(limited(-14.5) < dark && dark < limited(-13.0), "{dark}");
}

#[test]
fn a_limit_brighter_than_the_twilight_model_needs_a_lower_sun() {
    let evaluator = super::test_fixtures::continuum_default_evaluator();
    let site = EL_PARANAL.geodetic();
    let search = |threshold: f64, ceiling: Option<f64>| {
        let q = query(site, targets()[0], threshold)
            .with_sun_altitude_ceiling(ceiling.map(Degrees::new));
        evaluator.periods_below_threshold(&q)
    };
    // The zenith has 4.8 with the Sun at −11°, where the model ends.
    assert!(search(4.7, None).is_ok());
    assert!(matches!(search(4.9, None), Err(NsbError::OutOfRange(_))));
    let high = search(4.9, Some(-10.9));
    assert!(matches!(high, Err(NsbError::OutOfRange(_))));
    assert!(search(4.9, Some(-11.0)).is_ok());
}
