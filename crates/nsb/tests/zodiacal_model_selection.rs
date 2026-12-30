// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
use chrono::{DateTime, Utc};
use nsb::site::AtmosphericConditions;
use nsb::transport::{DirectPathGeometry, TransportModel};
use nsb::{
    ComponentCalibrationStatus, ComponentMask, HorizontalTarget, NsbComponent, NsbEvaluator,
    NsbModelConfig, PointQuery, SiteProfile, SiteProfileTag, Target, ZodiacalExtinction,
    ZodiacalModel, DEG,
};
use siderust::catalogs::observatories;
use siderust::qtty::{Degrees, Hectopascals, Kilometers, Nanometers, OpticalDepths};
use tempoch::{Time, UTC};

const REFERENCE_MODEL: ZodiacalModel = ZodiacalModel::Leinert1998;

fn time() -> Time<UTC> {
    Time::<UTC>::from_chrono(
        DateTime::parse_from_rfc3339("2023-09-04T01:48:00Z")
            .unwrap()
            .with_timezone(&Utc),
    )
}

fn target() -> Target {
    Target::new(266.41683 * DEG, -29.00781 * DEG)
}

fn below_horizon_target() -> Target {
    Target::new(0.0 * DEG, 89.0 * DEG)
}

fn evaluate_zodiacal_for_target(config: NsbModelConfig, target: Target) -> NsbComponent {
    NsbEvaluator::with_config(config)
        .unwrap()
        .evaluate(
            &PointQuery::new(observatories::EL_PARANAL.geodetic(), time(), target)
                .with_components(ComponentMask::ZODIACAL),
        )
        .unwrap()
        .components
        .into_iter()
        .next()
        .unwrap()
}

fn evaluate_zodiacal(config: NsbModelConfig) -> NsbComponent {
    evaluate_zodiacal_for_target(config, target())
}

#[test]
fn zodiacal_model_identity_default_and_builder_are_stable() {
    let default = NsbModelConfig::default();
    assert_eq!(default.zodiacal_model(), REFERENCE_MODEL);
    assert_eq!(default.zodiacal_model(), REFERENCE_MODEL);
    assert_eq!(REFERENCE_MODEL.as_str(), "leinert-1998");

    let explicit = default.with_zodiacal_model(REFERENCE_MODEL);
    assert_eq!(explicit.zodiacal_model(), REFERENCE_MODEL);
}

#[test]
fn explicit_default_model_is_bitwise_identical() {
    let default = evaluate_zodiacal(NsbModelConfig::default());
    let explicit = evaluate_zodiacal(
        NsbModelConfig::default().with_zodiacal_model(ZodiacalModel::Leinert1998),
    );

    assert_eq!(
        default.integrated.value().to_bits(),
        explicit.integrated.value().to_bits()
    );
    assert_eq!(
        default.b_flux_s10.value().to_bits(),
        explicit.b_flux_s10.value().to_bits()
    );
    assert_eq!(
        default.v_flux_s10.value().to_bits(),
        explicit.v_flux_s10.value().to_bits()
    );
}

#[test]
fn zodiacal_extinction_builder_getter_and_identity_are_stable() {
    let default = NsbModelConfig::default();
    assert_eq!(
        default.zodiacal_extinction(),
        ZodiacalExtinction::Noll2012Approx
    );
    assert_eq!(
        ZodiacalExtinction::Noll2012Approx.as_str(),
        "noll-2012-approximation"
    );
    assert_eq!(ZodiacalExtinction::None.as_str(), "none");
    assert_eq!(
        ZodiacalExtinction::DirectRayleighMie.as_str(),
        "direct-rayleigh-mie"
    );

    let none = default.with_zodiacal_extinction(ZodiacalExtinction::None);
    assert_eq!(none.zodiacal_extinction(), ZodiacalExtinction::None);
    assert_eq!(none.zodiacal_model(), REFERENCE_MODEL);
}

#[test]
fn explicit_default_extinction_is_bitwise_identical() {
    let default = evaluate_zodiacal(NsbModelConfig::default());
    let explicit = evaluate_zodiacal(
        NsbModelConfig::default().with_zodiacal_extinction(ZodiacalExtinction::Noll2012Approx),
    );

    assert_eq!(
        default.integrated.value().to_bits(),
        explicit.integrated.value().to_bits()
    );
    assert_eq!(
        default.b_flux_s10.value().to_bits(),
        explicit.b_flux_s10.value().to_bits()
    );
    assert_eq!(
        default.v_flux_s10.value().to_bits(),
        explicit.v_flux_s10.value().to_bits()
    );
}

#[test]
fn none_extinction_dispatches_through_evaluator_and_metadata_is_truthful() {
    let noll = evaluate_zodiacal(NsbModelConfig::default());
    let none = evaluate_zodiacal(
        NsbModelConfig::default().with_zodiacal_extinction(ZodiacalExtinction::None),
    );

    assert!(none.integrated.value() >= noll.integrated.value());
    assert!(none.b_flux_s10.value() >= noll.b_flux_s10.value());
    assert!(none.v_flux_s10.value() >= noll.v_flux_s10.value());

    assert!(noll
        .metadata
        .provenance
        .contains("scientific model leinert-1998"));
    assert!(noll.metadata.provenance.contains("noll-2012-approximation"));
    assert!(noll.metadata.provenance.contains("Noll+2012"));

    assert!(none
        .metadata
        .provenance
        .contains("scientific model leinert-1998"));
    assert!(none
        .metadata
        .provenance
        .contains("atmospheric propagation none"));
    assert!(!none.metadata.provenance.contains("Noll+2012"));
    assert!(none
        .metadata
        .validated_domain
        .contains("no atmospheric attenuation applied"));
    assert!(none.metadata.validated_domain.contains("ground-observer"));
    assert!(!none.metadata.validated_domain.contains("exoatmospheric"));
}

#[test]
fn every_extinction_preserves_ground_observer_horizon_gating() {
    for extinction in [
        ZodiacalExtinction::None,
        ZodiacalExtinction::DirectRayleighMie,
    ] {
        let below = evaluate_zodiacal_for_target(
            NsbModelConfig::default().with_zodiacal_extinction(extinction),
            below_horizon_target(),
        );

        assert_eq!(below.integrated.value(), 0.0);
        assert_eq!(below.b_flux_s10.value(), 0.0);
        assert_eq!(below.v_flux_s10.value(), 0.0);
        assert!(below.metadata.validated_domain.contains("horizon gating"));
        assert!(!below.metadata.validated_domain.contains("exoatmospheric"));
    }
}

struct HazyCoast;

impl SiteProfileTag for HazyCoast {
    const NAME: &'static str = "hazy-coast";
}

#[test]
fn direct_transmission_uses_the_atmosphere_of_the_site_profile() {
    let observer = observatories::EL_PARANAL.geodetic();
    let mut haze =
        AtmosphericConditions::clear_sky_with_pressure(Hectopascals::new(1013.25)).unwrap();
    haze.mie_params.tau0 = OpticalDepths::new(0.3);
    let coast =
        SiteProfile::<HazyCoast>::planning(Kilometers::new(0.0), haze, "test atmosphere").unwrap();
    let generic = NsbModelConfig::generic_clear_sky();
    let mut transmissions = Vec::new();
    for (config, atmosphere) in [
        (
            generic.clone(),
            AtmosphericConditions::generic_clear_sky(observer),
        ),
        (generic.with_site_profile(coast), haze),
    ] {
        let evaluator = |extinction| {
            NsbEvaluator::with_config(config.clone().with_zodiacal_extinction(extinction)).unwrap()
        };
        let direct = evaluator(ZodiacalExtinction::DirectRayleighMie);
        let source = evaluator(ZodiacalExtinction::None);
        for altitude in [90.0, 30.0, 10.0] {
            let target = HorizontalTarget::new(altitude * DEG, 180.0 * DEG);
            let query =
                PointQuery::new(observer, time(), target).with_components(ComponentMask::ZODIACAL);
            let zenith = DirectPathGeometry::new(Degrees::new(90.0 - altitude)).unwrap();
            for wavelength in [350.0, 500.0, 640.0] {
                let band = |evaluator: &NsbEvaluator| {
                    let [lower, upper] = [-0.01, 0.01].map(|d| Nanometers::new(wavelength + d));
                    evaluator
                        .integrate_band(&query, lower, upper)
                        .unwrap()
                        .value()
                };
                let expected = TransportModel::direct_rayleigh_mie()
                    .transmission(Nanometers::new(wavelength), zenith, atmosphere)
                    .unwrap()
                    .value();
                let error = band(&direct) / band(&source) / expected - 1.0;
                // The band is narrower than the lines of the solar spectrum.
                assert!(
                    error.abs() < 1.0e-4,
                    "{altitude}°, {wavelength} nm: {error}"
                );
                transmissions.push(expected);
            }
        }
        let result = direct
            .evaluate(
                &PointQuery::new(observer, time(), target())
                    .with_components(ComponentMask::ZODIACAL),
            )
            .unwrap();
        let metadata = &result.components[0].metadata;
        assert!(metadata.provenance.contains("direct-rayleigh-mie"));
        assert!(metadata.provenance.contains(config.site_profile_name()));
        assert!(!metadata.provenance.contains("Noll+2012"));
        assert!(metadata.validated_domain.contains("too faint"));
        // The profile of a site says nothing about the brightness of the zodiacal light.
        assert_eq!(metadata.status, ComponentCalibrationStatus::GenericClearSky);
    }
    let (mountain, coast) = transmissions.split_at(transmissions.len() / 2);
    assert!(mountain.iter().zip(coast).all(|(m, c)| *c < 0.9 * m));
}
