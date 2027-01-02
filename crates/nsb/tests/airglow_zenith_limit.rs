// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! A target at the zenith limit of an airglow model belongs to its domain.
//!
//! The altitude of a target is computed from equatorial coordinates. A pointing at exactly
//! the limit, or the edge of a search down to it, can come out a rounding error beyond it.

use chrono::{DateTime, Utc};
use nsb::components::airglow::{
    AirglowGeometryModel, AirglowWavelengthApplicability, AirglowZenithDomainDiagnostic,
    ValidatedZenithDomain, VerticalEmissionProfile, VerticalEmissionProfileDefinition,
};
use nsb::site::airglow_profile::AirglowCalibrationProfile;
use nsb::units::radiometry::PhotonsPerSquareCentimeterNanosecondSteradian as Radiance;
use nsb::{
    AirglowModel, ComponentMask, HorizontalTarget, NsbEvaluator, NsbModelConfig, Observer,
    PointQuery, SolarFluxUnits, Target, ThresholdQuery, DEG,
};
use siderust::catalogs::observatories::{EL_PARANAL, ROQUE_DE_LOS_MUCHACHOS};
use siderust::coordinates::centers::Geodetic;
use siderust::qtty::{Degrees, Kilometers, Meters, Nanometers};
use tempoch::{Period, Time, UTC};

fn time(text: &str) -> Time<UTC> {
    Time::<UTC>::from_chrono(text.parse::<DateTime<Utc>>().unwrap())
}

fn pointing(observer: Observer, at: Time<UTC>, altitude: f64, azimuth: f64) -> PointQuery {
    PointQuery::new(
        observer,
        at,
        HorizontalTarget::new(altitude * DEG, azimuth * DEG),
    )
    .with_components(ComponentMask::AIRGLOW)
}

/// Every direction at the limit has a value, and none a little further does.
fn assert_limit(evaluator: &NsbEvaluator, observer: Observer, at: Time<UTC>, limit: f64) {
    let band = [Nanometers::new(400.0), Nanometers::new(600.0)];
    for step in 0..18 {
        let azimuth = 20.0 * f64::from(step);
        let query = pointing(observer, at, limit, azimuth);
        let total = evaluator.evaluate(&query).unwrap().integrated;
        let part = evaluator.integrate_band(&query, band[0], band[1]).unwrap();
        assert!(total > part && part > Radiance::new(0.0));

        let beyond = pointing(observer, at, limit - 1.0e-4, azimuth);
        assert!(evaluator.evaluate(&beyond).is_err());
        assert!(evaluator.integrate_band(&beyond, band[0], band[1]).is_err());
    }
}

/// The lines have no limit of their own: they reach the horizon like the continuum, and
/// say where their scattering is extrapolated.
#[test]
fn oxygen_lines_reach_the_horizon_and_say_where_they_are_extrapolated() {
    let evaluator = NsbEvaluator::new().unwrap();
    let continuum = NsbEvaluator::with_config(
        NsbModelConfig::generic_clear_sky().with_airglow_model(AirglowModel::ParanalPalaceV1),
    )
    .unwrap();
    let observer = EL_PARANAL.geodetic();
    let at = time("2026-06-19T03:00:00Z");
    let band = [Nanometers::new(400.0), Nanometers::new(600.0)];
    let mut previous: Option<Radiance> = None;
    for altitude in [
        90.0, 60.0, 30.0001, 30.0, 29.9999, 20.0, 10.0, 5.0, 1.0, 0.01,
    ] {
        let query = pointing(observer, at, altitude, 40.0);
        let result = evaluator.evaluate(&query).unwrap();
        let total = result.integrated;
        let part = evaluator.integrate_band(&query, band[0], band[1]).unwrap();
        let base = continuum.evaluate(&query).unwrap().integrated;
        assert!(total.value().is_finite() && total > part && part > Radiance::new(0.0));
        assert!(total > base, "the lines add to the continuum at {altitude}");

        let domain = result.components[0].metadata.airglow_zenith_domain.as_ref();
        let domain = domain.unwrap();
        assert!((domain.zenith_distance_deg - (90.0 - altitude)).abs() < 1.0e-6);
        assert_eq!(domain.extrapolated(), altitude < 30.0, "{altitude}");
        let restricted = evaluator
            .integrate_band_components(&query, band[0], band[1])
            .unwrap();
        assert_eq!(
            restricted.components[0].metadata.airglow_zenith_domain,
            Some(domain.clone())
        );
        assert_eq!(
            result.components[0]
                .metadata
                .provenance
                .contains(AirglowZenithDomainDiagnostic::LIMITATION),
            altitude < 30.0
        );

        // No step at the edge of the fit.
        if (29.9999..=30.0001).contains(&altitude) {
            if let Some(previous) = previous {
                if altitude < 30.0001 {
                    assert!((total.value() / previous.value() - 1.0).abs() < 1.0e-4);
                }
            }
        }
        previous = Some(total);
    }
}

#[test]
fn airglow_that_is_not_evaluated_has_no_zenith_record() {
    let evaluator = NsbEvaluator::new().unwrap();
    let observer = ROQUE_DE_LOS_MUCHACHOS.geodetic();
    for (at, altitude) in [
        ("2026-01-19T13:00:00Z", 45.0),
        ("2026-01-19T01:00:00Z", -5.0),
    ] {
        let query = pointing(observer, time(at), altitude, 0.0);
        let result = evaluator.evaluate(&query).unwrap();
        assert!(result.components[0]
            .metadata
            .airglow_zenith_domain
            .is_none());
    }
    for descriptor in evaluator
        .describe_components(observer, ComponentMask::AIRGLOW)
        .unwrap()
    {
        assert!(descriptor.metadata.airglow_zenith_domain.is_none());
    }
}

/// A search says whether it can look where airglow is extrapolated.
#[test]
fn a_search_says_whether_it_may_extrapolate_airglow() {
    let window = Period::new(time("2026-06-19T00:00:00Z"), time("2026-06-20T00:00:00Z"));
    let query = ThresholdQuery::new(
        EL_PARANAL.geodetic(),
        HorizontalTarget::new(45.0 * DEG, 0.0 * DEG),
        window,
        Radiance::new(1.0),
    );
    assert!(query.may_extrapolate_airglow());
    let at = |floor| query.clone().with_target_altitude_floor(floor);
    assert!(at(None).may_extrapolate_airglow());
    assert!(!at(Some(Degrees::new(30.0))).may_extrapolate_airglow());
    assert!(!query
        .clone()
        .with_components(ComponentMask::ZODIACAL)
        .may_extrapolate_airglow());
}

#[test]
fn a_vertical_profile_has_a_value_at_the_limit() {
    let profile = VerticalEmissionProfile::new(
        VerticalEmissionProfileDefinition::new(
            "test-layer",
            [80.0, 90.0, 100.0].map(Kilometers::new).to_vec(),
            vec![0.0, 1.0, 0.0],
            AirglowWavelengthApplicability::new(
                Nanometers::new(300.0),
                Nanometers::new(650.0),
                "300-650-nm",
            ),
            ValidatedZenithDomain::new(Degrees::new(0.0), Degrees::new(40.0)),
        )
        .with_assumptions("synthetic")
        .with_provenance("test")
        .with_license("test"),
    )
    .unwrap();
    let evaluator = NsbEvaluator::with_config(
        NsbModelConfig::generic_clear_sky()
            .with_airglow_model(AirglowModel::ParanalPalaceV1)
            .with_airglow_geometry(AirglowGeometryModel::VerticalProfile(profile)),
    )
    .unwrap();
    assert_limit(
        &evaluator,
        EL_PARANAL.geodetic(),
        time("2026-06-19T03:00:00Z"),
        50.0,
    );
}

#[test]
fn a_registered_calibration_has_a_value_at_the_limit() {
    let calibration = AirglowCalibrationProfile::from_toml_str(include_str!(
        "../examples/airglow-calibration/calibration.toml"
    ))
    .unwrap();
    let evaluator = NsbEvaluator::with_config(
        NsbModelConfig::generic_clear_sky()
            .with_solar_radio_flux(SolarFluxUnits::new(100.0))
            .with_airglow_model(AirglowModel::ParanalPalaceV1)
            .with_airglow_calibration(calibration)
            .unwrap(),
    )
    .unwrap();
    let observer = Geodetic::new_raw(
        Degrees::new(-70.4044),
        Degrees::new(-24.6275),
        Meters::new(2635.0),
    );
    assert_limit(&evaluator, observer, time("2023-09-04T01:48:00Z"), 30.0);
}

#[test]
fn a_search_down_to_the_limit_finds_periods_that_can_be_evaluated() {
    let evaluator = NsbEvaluator::new().unwrap();
    let window = Period::new(time("2026-06-15T12:00:00Z"), time("2026-06-17T12:00:00Z"));
    for (ra, dec) in [
        (266.4, -29.0),
        (201.4, -43.0),
        (150.0, 10.0),
        (300.0, -60.0),
        (330.0, -5.0),
        (187.7, 12.4),
    ] {
        let query = ThresholdQuery::new(
            EL_PARANAL.geodetic(),
            Target::new(ra * DEG, dec * DEG),
            window,
            Radiance::new(0.5),
        )
        .with_components(ComponentMask::AIRGLOW)
        .with_target_altitude_floor(Some(Degrees::new(30.0)));
        let periods = evaluator.periods_below_threshold(&query).unwrap().periods;
        assert!(!periods.is_empty(), "target {ra} {dec}");
        for edge in periods.iter().flat_map(|period| [period.start, period.end]) {
            let point = PointQuery::new(query.observer, edge, query.target)
                .with_components(query.components);
            assert!(evaluator.evaluate(&point).is_ok());
        }
    }
}
