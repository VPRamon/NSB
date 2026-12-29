// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Public-API regression for experimental Oxygen F10.7 domain diagnostics (#294).

use chrono::{DateTime, Utc};
use nsb::components::airglow::{
    AirglowModel, OxygenF107DomainDiagnostic, OxygenF107NumericalRange,
};
use nsb::solar_activity::{resolve_f107, SolarActivitySource};
use nsb::{
    ComponentMask, HorizontalTarget, NsbComponent, NsbEvaluator, NsbModelConfig, PointQuery,
    SolarFluxUnits, Target, DEG,
};
use siderust::coordinates::centers::Geodetic;
use siderust::coordinates::frames::ECEF;
use siderust::qtty::{Degrees, Meters, Seconds};
use tempoch::{Time, UTC};

fn observer() -> Geodetic<ECEF> {
    Geodetic::new_raw(
        Degrees::new(-70.4044),
        Degrees::new(-24.6275),
        Meters::new(2_635.0),
    )
}

fn parse_time(value: &str) -> Time<UTC> {
    Time::<UTC>::from_chrono(
        DateTime::parse_from_rfc3339(value)
            .unwrap()
            .with_timezone(&Utc),
    )
}

fn evaluate_airglow(config: NsbModelConfig, time: Time<UTC>) -> NsbComponent {
    let location = observer();
    // Oxygen requires zenith distance ≤ 60°. Sweep RA at the observer latitude
    // so date-specific Automatic F10.7 cases still have a supported geometry.
    let evaluator = NsbEvaluator::with_config(config).unwrap();
    for step in 0..24 {
        let ra = (step as f64) * 15.0 * DEG;
        let target = Target::new(ra, location.lat());
        match evaluator.evaluate(
            &PointQuery::new(location, time, target).with_components(ComponentMask::AIRGLOW),
        ) {
            Ok(result) => return result.components.into_iter().next().unwrap(),
            Err(nsb::NsbError::OutOfRange(message)) if message.contains("zenith distance") => {}
            Err(error) => panic!("unexpected airglow evaluation error: {error}"),
        }
    }
    panic!("no RA at observer latitude satisfied Oxygen zenith <= 60 deg");
}

#[test]
fn continuum_only_omits_oxygen_f107_domain_diagnostic() {
    let config = NsbModelConfig::generic_clear_sky()
        .with_airglow_model(AirglowModel::ParanalPalaceV1)
        .with_solar_radio_flux(SolarFluxUnits::new(200.0));
    let air = evaluate_airglow(config, parse_time("2023-09-04T01:48:00Z"));
    assert!(air.metadata.solar_activity.is_some());
    assert!(air.metadata.oxygen_f107_domain.is_none());
    assert_ne!(air.metadata.status.as_str(), "experimental");
}

#[test]
fn explicit_above_range_marks_numerical_extrapolation() {
    let config = NsbModelConfig::generic_clear_sky()
        .with_airglow_model(AirglowModel::ParanalPalaceOxygenV1)
        .with_solar_radio_flux(SolarFluxUnits::new(166.001));
    let air = evaluate_airglow(config, parse_time("2023-09-04T01:48:00Z"));
    let domain = air
        .metadata
        .oxygen_f107_domain
        .as_ref()
        .expect("oxygen domain");
    assert_eq!(
        domain.numerical_range(),
        OxygenF107NumericalRange::AboveTrainingInterval
    );
    assert_eq!(air.metadata.status.as_str(), "experimental");
}

#[test]
fn explicit_endpoints_are_within_training_interval() {
    for value in [67.0, 100.0, 166.0] {
        let config = NsbModelConfig::generic_clear_sky()
            .with_airglow_model(AirglowModel::ParanalPalaceOxygenV1)
            .with_solar_radio_flux(SolarFluxUnits::new(value));
        let air = evaluate_airglow(config, parse_time("2023-09-04T01:48:00Z"));
        let domain = air
            .metadata
            .oxygen_f107_domain
            .as_ref()
            .expect("oxygen domain");
        assert_eq!(
            domain.numerical_range(),
            OxygenF107NumericalRange::WithinTrainingInterval,
            "value={value}"
        );
        assert_eq!(domain.training_range_low_sfu, 67.0);
        assert_eq!(domain.training_range_high_sfu, 166.0);
    }
}

#[test]
fn explicit_below_range_marks_numerical_extrapolation() {
    let config = NsbModelConfig::generic_clear_sky()
        .with_airglow_model(AirglowModel::ParanalPalaceOxygenV1)
        .with_solar_radio_flux(SolarFluxUnits::new(66.999));
    let air = evaluate_airglow(config, parse_time("2023-09-04T01:48:00Z"));
    let domain = air
        .metadata
        .oxygen_f107_domain
        .as_ref()
        .expect("oxygen domain");
    assert_eq!(
        domain.numerical_range(),
        OxygenF107NumericalRange::BelowTrainingInterval
    );
}

#[test]
fn automatic_climatology_does_not_claim_actual_in_domain() {
    // After the last month with a prediction.
    let time = parse_time("2032-04-09T01:48:00Z");
    let resolved = resolve_f107(time, &SolarActivitySource::Automatic).unwrap();
    assert_eq!(resolved.record.kind.as_str(), "climatology");
    assert!((resolved.value.value() - 129.20671119074768).abs() < 1e-9);

    let config = NsbModelConfig::generic_clear_sky(); // Automatic → Oxygen
    let air = evaluate_airglow(config, time);
    assert_eq!(air.metadata.status.as_str(), "experimental");
    let domain = air
        .metadata
        .oxygen_f107_domain
        .as_ref()
        .expect("oxygen domain on Automatic evaluation");
    assert_eq!(
        domain.numerical_range(),
        OxygenF107NumericalRange::WithinTrainingInterval
    );
    assert!(air
        .metadata
        .provenance
        .contains(OxygenF107DomainDiagnostic::LIMITATION));
}

#[test]
fn automatic_uses_the_observed_month_of_past_decades() {
    for (label, sfu, provider, range) in [
        (
            "1964-07-09T01:48:00Z",
            67.03,
            "noaa-ncei",
            OxygenF107NumericalRange::WithinTrainingInterval,
        ),
        (
            "2000-04-09T01:48:00Z",
            184.16,
            "noaa-ncei",
            OxygenF107NumericalRange::AboveTrainingInterval,
        ),
        (
            "2019-11-09T01:48:00Z",
            70.18,
            "noaa-swpc",
            OxygenF107NumericalRange::WithinTrainingInterval,
        ),
    ] {
        let time = parse_time(label);
        let resolved = resolve_f107(time, &SolarActivitySource::Automatic).unwrap();
        assert_eq!(resolved.record.kind.as_str(), "observed", "{label}");
        assert_eq!(resolved.record.provider, provider, "{label}");
        assert_eq!(resolved.value.value(), sfu, "{label}");
        let air = evaluate_airglow(NsbModelConfig::generic_clear_sky(), time);
        let domain = air.metadata.oxygen_f107_domain.as_ref().unwrap();
        assert_eq!(domain.numerical_range(), range, "{label}");
        assert_eq!(domain.applied_sfu, sfu, "{label}");
    }
}

#[test]
fn automatic_with_monthly_observed_coverage_stays_experimental_and_nonmatching_covariate() {
    let time = parse_time("2023-09-04T01:48:00Z");
    let resolved = resolve_f107(time, &SolarActivitySource::Automatic).unwrap();
    assert_eq!(resolved.record.kind.as_str(), "observed");
    assert!(resolved.value.value() > 0.0);

    let config = NsbModelConfig::generic_clear_sky();
    let air = evaluate_airglow(config, time);
    let domain = air
        .metadata
        .oxygen_f107_domain
        .as_ref()
        .expect("oxygen domain");
    assert_eq!(domain.applied_sfu, resolved.value.value());
    assert_eq!(air.metadata.status.as_str(), "experimental");
}

#[test]
fn describe_components_does_not_invent_oxygen_f107_domain_without_resolved_solar() {
    let location = observer();
    let descriptors = NsbEvaluator::with_config(NsbModelConfig::generic_clear_sky())
        .unwrap()
        .describe_components(location, ComponentMask::AIRGLOW)
        .unwrap();
    let air = descriptors
        .into_iter()
        .find(|d| d.name == "airglow")
        .expect("airglow descriptor");
    assert!(air.metadata.solar_activity.is_none());
    assert!(air.metadata.oxygen_f107_domain.is_none());
    assert_eq!(air.metadata.status.as_str(), "experimental");
}

#[test]
fn oxygen_radiance_is_deterministic_with_domain_diagnostic_present() {
    let config = NsbModelConfig::generic_clear_sky()
        .with_airglow_model(AirglowModel::ParanalPalaceOxygenV1)
        .with_solar_radio_flux(SolarFluxUnits::new(130.0));
    let time = parse_time("2023-09-04T01:48:00Z");
    let a = evaluate_airglow(config.clone(), time);
    let b = evaluate_airglow(config, time);
    assert_eq!(
        a.integrated.value().to_bits(),
        b.integrated.value().to_bits()
    );
    assert!(a.metadata.oxygen_f107_domain.is_some());
    assert!(a.integrated.value().is_finite() && a.integrated.value() > 0.0);
}

#[test]
fn dataset_forecast_keeps_temporal_provenance_and_numerical_range_separate() {
    let store = std::sync::Arc::new(nsb::solar_activity::bundled_f107_store().unwrap().clone());
    let source = SolarActivitySource::Dataset(store.clone());
    let time = parse_time("2027-01-09T01:48:00Z");
    let resolved = resolve_f107(time, &source).unwrap();
    assert_eq!(resolved.record.kind.as_str(), "forecast");
    let config = NsbModelConfig::generic_clear_sky().with_f107_store(store);
    let air = evaluate_airglow(config, time);
    let solar = air.metadata.solar_activity.as_ref().unwrap();
    assert_eq!(solar, &resolved);
    assert_eq!(solar.record.cadence.as_deref(), Some("monthly"));
    let domain = air.metadata.oxygen_f107_domain.as_ref().unwrap();
    assert_eq!(domain.applied_sfu, resolved.value.value());
    assert!(air
        .metadata
        .provenance
        .contains(OxygenF107DomainDiagnostic::LIMITATION));
    assert_eq!(air.metadata.status.as_str(), "experimental");
}

/// The bundled F10.7 of November and December 2024 is close to 200 sfu. The
/// linear PALACE fit of the red oxygen lines is negative there early in the
/// night, and the default evaluation used to fail.
#[test]
fn default_airglow_covers_the_nights_of_the_2024_solar_maximum() {
    let evaluator = NsbEvaluator::new().unwrap();
    let la_palma = Geodetic::<ECEF>::new_raw(
        Degrees::new(-17.892),
        Degrees::new(28.762),
        Meters::new(2_200.0),
    );
    for (site, night) in [
        (la_palma, "2024-11-15T12:00:00Z"),
        (la_palma, "2024-12-15T12:00:00Z"),
        (observer(), "2024-11-01T16:00:00Z"),
        (observer(), "2024-12-15T16:00:00Z"),
    ] {
        let mut dark = 0;
        for step in 0..72 {
            let time = parse_time(night) + Seconds::new(1200.0 * f64::from(step));
            let target = HorizontalTarget::new(80.0 * DEG, 0.0 * DEG);
            let query = PointQuery::new(site, time, target).with_components(ComponentMask::AIRGLOW);
            let result = evaluator
                .evaluate(&query)
                .unwrap_or_else(|error| panic!("{night} + {step}: {error}"));
            let air = &result.components[0];
            let domain = air.metadata.oxygen_f107_domain.as_ref().unwrap();
            assert_eq!(
                domain.numerical_range(),
                OxygenF107NumericalRange::AboveTrainingInterval
            );
            dark += i32::from(air.integrated.value() > 0.0);
        }
        assert!(dark > 20, "{night}: {dark} dark samples");
    }
}
