// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! A target at the zenith limit of an airglow model belongs to its domain.
//!
//! The altitude of a target is computed from equatorial coordinates. A pointing at exactly
//! the limit, or the edge of a search down to it, can come out a rounding error beyond it.

use chrono::{DateTime, Utc};
use nsb::components::airglow::{
    AirglowGeometryModel, AirglowWavelengthApplicability, ValidatedZenithDomain,
    VerticalEmissionProfile, VerticalEmissionProfileDefinition,
};
use nsb::site::airglow_profile::AirglowCalibrationProfile;
use nsb::units::radiometry::PhotonsPerSquareCentimeterNanosecondSteradian as Radiance;
use nsb::{
    AirglowModel, ComponentMask, HorizontalTarget, NsbError, NsbEvaluator, NsbModelConfig,
    Observer, PointQuery, SolarFluxUnits, Target, ThresholdQuery, DEG,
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

#[test]
fn oxygen_lines_have_a_value_at_the_limit() {
    let evaluator = NsbEvaluator::new().unwrap();
    assert_limit(
        &evaluator,
        EL_PARANAL.geodetic(),
        time("2026-06-19T03:00:00Z"),
        30.0,
    );
    assert_limit(
        &evaluator,
        ROQUE_DE_LOS_MUCHACHOS.geodetic(),
        time("2026-01-19T01:00:00Z"),
        30.0,
    );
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

#[test]
fn the_error_beyond_the_limit_names_it() {
    let query = pointing(
        EL_PARANAL.geodetic(),
        time("2026-06-19T03:00:00Z"),
        29.9,
        0.0,
    );
    let error = NsbEvaluator::new().unwrap().evaluate(&query).unwrap_err();
    assert!(matches!(error, NsbError::OutOfRange(message) if message.contains("<= 60 degrees")));
}
