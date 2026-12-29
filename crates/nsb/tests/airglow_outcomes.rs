// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! What airglow says when it has no light to give, when it cannot answer, and which model
//! and calibration answered. The table of outcomes is in the airglow guide.

use nsb::components::airglow::{
    AirglowEvaluationOutcome, AirglowGeometryModel, AirglowPhysicalOutcome,
    AirglowPhysicalZeroReason, AirglowSelection, AirglowWavelengthApplicability,
    ValidatedZenithDomain, VerticalEmissionProfile, VerticalEmissionProfileDefinition,
};
use nsb::site::airglow_profile::{AirglowCalibrationProfile, AirglowCalibrationRequest};
use nsb::site::GenericClearSky;
use nsb::units::radiometry::PhotonsPerSquareCentimeterNanosecondSteradian as Radiance;
use nsb::{
    AirglowModel, CalibrationStatus, ComponentCalibrationStatus, ComponentMask, HorizontalTarget,
    NsbComponent, NsbError, NsbEvaluator, NsbModelConfig, Observer, PointQuery, SiteProfile,
    SolarFluxUnits, DEG,
};
use siderust::qtty::{Degrees, Kilometers, Meters, Nanometers};
use tempoch::{Time, UTC};

const NIGHT: &str = "2023-09-04T01:48:00Z";
const DAY: &str = "2023-09-04T16:00:00Z";
const BAND: [Nanometers; 2] = [Nanometers::new(400.0), Nanometers::new(600.0)];

/// The place of the example calibration.
fn paranal() -> Observer {
    Observer::new_raw(-70.4044 * DEG, -24.6275 * DEG, Meters::new(2635.0))
}

fn pointing(time: &str, altitude: f64) -> PointQuery {
    PointQuery::new(
        paranal(),
        Time::<UTC>::from_chrono(time.parse().unwrap()),
        HorizontalTarget::new(altitude * DEG, 120.0 * DEG),
    )
    .with_components(ComponentMask::AIRGLOW)
}

fn continuum() -> NsbModelConfig {
    NsbModelConfig::generic_clear_sky().with_airglow_model(AirglowModel::ParanalPalaceV1)
}

fn evaluator(config: NsbModelConfig) -> NsbEvaluator {
    NsbEvaluator::with_config(config).unwrap()
}

fn airglow(evaluator: &NsbEvaluator, query: &PointQuery) -> NsbComponent {
    let mut components = evaluator.evaluate(query).unwrap().components;
    components.remove(0)
}

fn outcome(component: &NsbComponent) -> &AirglowEvaluationOutcome {
    component.metadata.airglow_evaluation.as_ref().unwrap()
}

/// A zero for the whole band and for a part of it, with its reason.
fn assert_zero(
    evaluator: &NsbEvaluator,
    query: &PointQuery,
    expected: (AirglowPhysicalOutcome, AirglowPhysicalZeroReason),
) {
    let whole = airglow(evaluator, query);
    assert_eq!(whole.relative_uncertainty, None);
    let part = evaluator.integrate_band_components(query, BAND[0], BAND[1]);
    let part = part.unwrap().components.remove(0);
    for (integrated, metadata) in [
        (whole.integrated, whole.metadata),
        (part.integrated, part.metadata),
    ] {
        assert_eq!(integrated, Radiance::zero());
        let outcome = metadata.airglow_evaluation.unwrap();
        assert_eq!(outcome.physical_outcome, expected.0);
        assert_eq!(outcome.physical_zero_reason, Some(expected.1));
        for text in [expected.0.as_str(), expected.1.as_str()] {
            assert!(metadata.provenance.contains(text), "{text}");
        }
    }
    let band = evaluator.integrate_band(query, BAND[0], BAND[1]).unwrap();
    assert_eq!(band, Radiance::zero());
}

/// An error for the whole band and for a part of it, by night and by day.
fn assert_always_an_error(
    evaluator: &NsbEvaluator,
    altitude: f64,
    expected: fn(&NsbError) -> bool,
) {
    for time in [NIGHT, DAY] {
        let query = pointing(time, altitude);
        let error = evaluator.evaluate(&query).unwrap_err();
        assert!(expected(&error), "{time}: {error}");
        let error = evaluator
            .integrate_band(&query, BAND[0], BAND[1])
            .unwrap_err();
        assert!(expected(&error), "{time}: {error}");
    }
}

const fn out_of_range(error: &NsbError) -> bool {
    matches!(error, NsbError::OutOfRange(_))
}

const fn unsupported(error: &NsbError) -> bool {
    matches!(error, NsbError::Unsupported(_))
}

#[test]
fn a_direction_that_ends_on_the_ground_is_physically_dark() {
    let expected = (
        AirglowPhysicalOutcome::PhysicalZero,
        AirglowPhysicalZeroReason::TargetBelowHorizon,
    );
    let continuum = evaluator(continuum());
    // It is dark for the ground and not for the hour.
    for time in [NIGHT, DAY] {
        for altitude in [0.0, -0.5, -45.0, -90.0] {
            assert_zero(&continuum, &pointing(time, altitude), expected);
        }
    }
    let low = airglow(&continuum, &pointing(NIGHT, 0.5));
    assert!(low.integrated > Radiance::zero());
}

#[test]
fn the_day_is_outside_the_model_and_not_dark() {
    let expected = (
        AirglowPhysicalOutcome::OutsideModelDomain,
        AirglowPhysicalZeroReason::OutsideAstronomicalNight,
    );
    for config in [NsbModelConfig::generic_clear_sky(), continuum()] {
        let evaluator = evaluator(config);
        assert_zero(&evaluator, &pointing(DAY, 60.0), expected);
        let night = airglow(&evaluator, &pointing(NIGHT, 60.0));
        assert!(night.integrated > Radiance::zero());
        assert!(night.relative_uncertainty.is_some());
        assert_eq!(
            outcome(&night).physical_outcome,
            AirglowPhysicalOutcome::Evaluated
        );
        assert_eq!(outcome(&night).physical_zero_reason, None);
    }
}

#[test]
fn directions_outside_the_selected_model_are_errors_at_any_time() {
    // The oxygen lines are defined down to 30° of altitude. Below the horizon too, the
    // limit is what the model says.
    let oxygen = evaluator(NsbModelConfig::generic_clear_sky());
    for altitude in [29.0, -20.0] {
        assert_always_an_error(&oxygen, altitude, out_of_range);
    }

    let layer = VerticalEmissionProfile::new(
        VerticalEmissionProfileDefinition::new(
            "test-layer",
            [80.0, 90.0, 100.0].map(Kilometers::new).to_vec(),
            vec![0.0, 1.0, 0.0],
            AirglowWavelengthApplicability::new(
                Nanometers::new(300.0),
                Nanometers::new(650.0),
                "300-650-nm",
            ),
            ValidatedZenithDomain::new(Degrees::new(0.0), Degrees::new(75.0)),
        )
        .with_assumptions("synthetic")
        .with_provenance("test")
        .with_license("test"),
    )
    .unwrap();
    let config = continuum().with_airglow_geometry(AirglowGeometryModel::VerticalProfile(layer));
    let layer = evaluator(config);
    assert!(layer.evaluate(&pointing(NIGHT, 15.0)).is_ok());
    for altitude in [14.0, -20.0] {
        assert_always_an_error(&layer, altitude, unsupported);
    }
}

#[test]
fn an_invalid_input_is_an_error_even_where_the_value_would_be_zero() {
    for flux in [f64::NAN, f64::INFINITY, 0.0, -100.0] {
        let config = continuum().with_solar_radio_flux(SolarFluxUnits::new(flux));
        for altitude in [60.0, -20.0] {
            assert_always_an_error(&evaluator(config.clone()), altitude, out_of_range);
        }
    }
    for altitude in [f64::NAN, 91.0, -91.0] {
        // Built from its parts, because the constructor folds an angle into its range.
        let mut query = pointing(DAY, 60.0);
        query.target = nsb::TargetDirection::Horizontal(HorizontalTarget::new_unchecked(
            altitude * DEG,
            120.0 * DEG,
        ));
        let error = evaluator(continuum()).evaluate(&query).unwrap_err();
        assert!(out_of_range(&error), "{altitude}: {error}");
    }
}

/// The example calibration: 1.2 times the continuum of the generic model.
fn calibration() -> AirglowCalibrationProfile {
    let request: AirglowCalibrationRequest =
        toml::from_str(include_str!("../examples/airglow-calibration/request.toml")).unwrap();
    AirglowCalibrationProfile::fit(request).unwrap()
}

fn at_100_sfu(config: NsbModelConfig) -> NsbModelConfig {
    config.with_solar_radio_flux(SolarFluxUnits::new(100.0))
}

#[test]
fn without_a_calibration_the_generic_model_answers_and_says_so() {
    // The coordinates are those of a calibration that exists. They do not select it.
    let generic = evaluator(at_100_sfu(continuum()));
    let result = airglow(&generic, &pointing(NIGHT, 60.0));
    assert_eq!(
        outcome(&result).physical_outcome,
        AirglowPhysicalOutcome::Evaluated
    );
    assert_eq!(
        result.metadata.status,
        ComponentCalibrationStatus::GenericClearSky
    );
    assert_eq!(
        generic.config().airglow_calibration_status(),
        CalibrationStatus::GenericFallback
    );
    let selection = result.metadata.airglow_selection.as_ref().unwrap();
    assert!(!selection.used_automatic_fallback);
    assert_eq!(selection.fallback_reason, None);
    let calibration = calibration();
    let provenance = &result.metadata.provenance;
    assert!(provenance.contains("not site-calibrated"));
    assert!(!provenance.contains(calibration.checksum_sha256()));

    let config = at_100_sfu(continuum())
        .with_airglow_calibration(calibration.clone())
        .unwrap();
    let calibrated = airglow(&evaluator(config), &pointing(NIGHT, 60.0));
    assert!(calibrated.integrated > 1.1 * result.integrated);
    let provenance = &calibrated.metadata.provenance;
    assert!(provenance.contains(calibration.checksum_sha256()));
}

#[test]
fn a_selected_calibration_answers_or_fails() {
    let calibrated =
        |config: NsbModelConfig| evaluator(config.with_airglow_calibration(calibration()).unwrap());
    let evaluator = calibrated(at_100_sfu(continuum()));
    assert!(evaluator.evaluate(&pointing(NIGHT, 60.0)).is_ok());

    // Another place, another year, a lower target and a stronger Sun than those of the
    // fit. The calibration also fails by day and below the horizon.
    for time in [NIGHT, DAY] {
        let mut elsewhere = pointing(time, 60.0);
        elsewhere.observer.lon += 1.0 * DEG;
        let error = evaluator.evaluate(&elsewhere).unwrap_err();
        assert!(out_of_range(&error), "{error}");

        let later = pointing(&time.replace("2023", "2024"), 60.0);
        assert!(out_of_range(&evaluator.evaluate(&later).unwrap_err()));
    }
    for altitude in [5.0, -20.0] {
        assert_always_an_error(&evaluator, altitude, out_of_range);
    }
    let active = calibrated(continuum().with_solar_radio_flux(SolarFluxUnits::new(200.0)));
    assert_always_an_error(&active, 60.0, out_of_range);
}

#[test]
fn a_calibration_file_that_cannot_be_used_is_a_data_error() {
    let file = include_str!("../examples/airglow-calibration/calibration.toml");
    assert!(AirglowCalibrationProfile::from_toml_str(file).is_ok());
    for (old, new) in [
        ("schema_version = 1", "schema_version = 2"),
        ("night-sandwich-v2", "night-sandwich-v1"),
        ("\nscale = 1.", "\nscale = 2."),
        ("max_zenith_deg = 60.0", "max_zenith_deg = 80.0"),
        ("schema_version = 1", "schema_version ="),
    ] {
        let damaged = file.replacen(old, new, 1);
        assert_ne!(damaged, file, "{old}");
        let error = AirglowCalibrationProfile::from_toml_str(&damaged).unwrap_err();
        assert!(
            matches!(error, NsbError::DataParse { .. }),
            "{new}: {error}"
        );
    }
}

#[test]
fn the_last_site_profile_or_calibration_is_the_one_that_counts() {
    let generic = || SiteProfile::<GenericClearSky>::generic_clear_sky();
    let radiance = |config: NsbModelConfig| {
        let result = airglow(&evaluator(config), &pointing(NIGHT, 60.0));
        result.integrated
    };
    let base = at_100_sfu(continuum());
    let calibrated =
        |config: NsbModelConfig| config.with_airglow_calibration(calibration()).unwrap();
    let fitted = radiance(calibrated(base.clone()));
    assert_eq!(
        radiance(calibrated(base.clone().with_site_profile(generic()))),
        fitted
    );
    // A profile chosen afterwards takes the calibration away with the rest of the site.
    let replaced = calibrated(base.clone()).with_site_profile(generic());
    assert_eq!(radiance(replaced), radiance(base));
}

#[test]
fn an_explicit_model_is_never_replaced() {
    for model in [
        AirglowModel::ParanalPalaceV1,
        AirglowModel::ParanalPalaceOxygenV1,
    ] {
        let config = NsbModelConfig::generic_clear_sky().with_airglow_model(model);
        let result = airglow(&evaluator(config), &pointing(NIGHT, 60.0));
        let selection = result.metadata.airglow_selection.unwrap();
        assert_eq!(selection.requested_model, Some(model));
        assert_eq!(selection.resolved_model, Some(model));
        assert!(!selection.used_automatic_fallback);
    }
    let automatic = NsbModelConfig::generic_clear_sky().airglow_selection();
    assert_eq!(automatic, AirglowSelection::Automatic);
}
