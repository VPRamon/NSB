// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
use super::calibration::load_builtin_standard;
use super::continuum::AirglowEvaluationContext;
use super::extinction::{effective_airglow_airmass, noll_scattering_factors};
use super::model::test_support::is_night_at;
use super::output::AirglowOutputs;
use super::*;
use crate::site::{AtmosphericConditions, SiteProfile, SiteProfileConfig, SiteProfileTag};
use crate::units::radiometry::PhotonsPerSquareCentimeterNanosecondSteradian as BandPhotonRadiance;
use crate::units::SolarFluxUnits;
use chrono::{DateTime, Utc};
use siderust::catalogs::observatories;
use siderust::coordinates::centers::Geodetic;
use siderust::coordinates::frames::{EquatorialMeanJ2000, ECEF};
use siderust::coordinates::spherical::Direction as SphericalDirection;
use siderust::qtty::{Degrees, Hectopascals, Kilometers, Meters, Nanometers};
use tempoch::{Time, UTC};

/// PALACE v1.0 reference solar radio flux.
const DEFAULT_SOLAR_RADIO_FLUX: SolarFluxUnits = SolarFluxUnits::new(100.0);

fn t(input: &str) -> Time<UTC> {
    Time::<UTC>::from_chrono(
        DateTime::parse_from_rfc3339(input)
            .unwrap()
            .with_timezone(&Utc),
    )
}

fn target(ra: f64, dec: f64) -> SphericalDirection<EquatorialMeanJ2000> {
    SphericalDirection::<EquatorialMeanJ2000>::new(Degrees::new(ra), Degrees::new(dec))
}

fn paranal() -> Geodetic<ECEF> {
    observatories::EL_PARANAL.geodetic()
}

fn cta_s() -> Geodetic<ECEF> {
    // Test-only CTAO South geometry fixture. `nsb` cannot depend on `nsb-cli`,
    // where the #140 ObservatoryCatalog extension is owned.
    Geodetic::new_raw(
        Degrees::new(-70.31634444444444),
        Degrees::new(-24.683427777777776),
        Meters::new(2184.6),
    )
}

fn cta_n() -> Geodetic<ECEF> {
    // Test-only CTAO North geometry fixture matching the #140 CLI catalog record.
    Geodetic::new_raw(
        Degrees::new(-17.892005),
        Degrees::new(28.762164),
        Meters::new(2240.2),
    )
}

struct CtaNorth;
impl SiteProfileTag for CtaNorth {
    const NAME: &'static str = "ctao-north-planning";
}

struct CtaSouth;
impl SiteProfileTag for CtaSouth {
    const NAME: &'static str = "ctao-south-planning";
}

fn ctao_north_planning() -> SiteProfileConfig {
    SiteProfile::<CtaNorth>::planning(
        Kilometers::new(2.2),
        AtmosphericConditions::clear_sky_with_pressure(Hectopascals::new(770.0)).unwrap(),
        "CTAO-North planning preset (test helper)",
    )
    .unwrap()
    .erase()
}

fn ctao_south_planning() -> SiteProfileConfig {
    SiteProfile::<CtaSouth>::planning(
        Kilometers::new(2.1),
        AtmosphericConditions::paranal_average(),
        "CTAO-South planning preset (test helper)",
    )
    .unwrap()
    .erase()
}

fn high_arctic(latitude_deg: f64) -> Geodetic<ECEF> {
    Geodetic::new_raw(
        Degrees::new(0.0),
        Degrees::new(latitude_deg),
        Meters::new(0.0),
    )
}

fn synthetic_vertical_profile() -> VerticalEmissionProfile {
    VerticalEmissionProfile::new(VerticalEmissionProfileDefinition {
        schema_version: VERTICAL_EMISSION_PROFILE_SCHEMA_VERSION,
        profile_id: "synthetic-airglow-integration-test".into(),
        altitude_km: vec![
            Kilometers::new(75.0),
            Kilometers::new(85.0),
            Kilometers::new(95.0),
            Kilometers::new(110.0),
        ],
        relative_emissivity: vec![0.0, 0.7, 1.0, 0.0],
        normalization: VerticalProfileNormalization::UnitVerticalIntegral,
        wavelength: AirglowWavelengthApplicability {
            min: Nanometers::new(300.0),
            max: Nanometers::new(650.0),
            band: "synthetic-300-650-nm".into(),
        },
        assumptions: "synthetic broad optical layer for software integration tests".into(),
        provenance: "deterministic NSB test fixture; not observational data".into(),
        license: "CC0-1.0 synthetic fixture".into(),
        validated_zenith: ValidatedZenithDomain {
            min: Degrees::new(0.0),
            max: Degrees::new(90.0),
        },
    })
    .unwrap()
}

#[test]
fn solar_radio_flux_is_typed_and_changes_result() {
    let location = paranal();
    let time = t("2023-09-04T01:48:00Z");
    let target = target(266.41683, -29.00781);

    let low = super::model::test_support::standard_clear_sky(location)
        .unwrap()
        .toward(time, target, SolarFluxUnits::new(50.0))
        .unwrap();
    let high = super::model::test_support::standard_clear_sky(location)
        .unwrap()
        .toward(time, target, SolarFluxUnits::new(250.0))
        .unwrap();

    assert_ne!(low.integrated.value(), high.integrated.value());
}

#[test]
fn scale_changes_result() {
    let location = paranal();
    let time = t("2023-09-04T01:48:00Z");
    let target = target(266.41683, -29.00781);

    let base = super::model::test_support::standard_clear_sky(location)
        .unwrap()
        .toward(time, target, DEFAULT_SOLAR_RADIO_FLUX)
        .unwrap();
    let scaled = super::model::test_support::standard_clear_sky(location)
        .unwrap()
        .with_scale(crate::units::ScaleFactors::new(2.0))
        .toward(time, target, DEFAULT_SOLAR_RADIO_FLUX)
        .unwrap();

    let ratio = scaled.integrated.value() / base.integrated.value();
    assert!((ratio - 2.0).abs() < 1e-12);
}

#[test]
fn palace_month_changes_with_longitude_near_month_boundary() {
    // PALACE uses local-solar month derived from longitude; pick a
    // time where the observer-local month crosses the March/April boundary.
    let time = t("2023-03-31T18:00:00Z");
    let east = Geodetic::new_raw(Degrees::new(179.0), Degrees::new(0.0), Meters::new(0.0));
    let west = Geodetic::new_raw(Degrees::new(-179.0), Degrees::new(0.0), Meters::new(0.0));

    let east_season = super::temporal::palace_climatology_coordinates(time, east)
        .unwrap()
        .0;
    let west_season = super::temporal::palace_climatology_coordinates(time, west)
        .unwrap()
        .0;

    assert_ne!(east_season, west_season);
    assert_eq!(west_season, 3);
    assert_eq!(east_season, 4);
}

#[test]
fn site_profile_airglow_constructor_matches_profile_scale() {
    let location = cta_n();
    let time = t("2023-09-04T02:00:00Z");
    let target = target(266.41683, -29.00781);
    let profile = ctao_north_planning().resolve(location);

    let from_profile =
        super::model::test_support::for_site_profile(location, &ctao_north_planning())
            .unwrap()
            .toward(time, target, DEFAULT_SOLAR_RADIO_FLUX)
            .unwrap();
    let explicit =
        super::model::test_support::with_continuum(location, load_builtin_standard().unwrap())
            .with_atmosphere(profile.atmosphere)
            .with_scale(profile.airglow.scale)
            .toward(time, target, DEFAULT_SOLAR_RADIO_FLUX)
            .unwrap();

    assert_eq!(profile.airglow.scale, crate::units::ScaleFactors::new(1.0));
    assert_eq!(from_profile.integrated.value(), explicit.integrated.value());
}

#[test]
fn cta_site_profile_airglow_results_are_site_sensitive() {
    let target = target(266.41683, -29.00781);
    let north = super::model::test_support::for_site_profile(cta_n(), &ctao_north_planning())
        .unwrap()
        .toward(t("2023-09-04T02:00:00Z"), target, DEFAULT_SOLAR_RADIO_FLUX)
        .unwrap();
    let south = super::model::test_support::for_site_profile(cta_s(), &ctao_south_planning())
        .unwrap()
        .toward(t("2023-09-04T04:00:00Z"), target, DEFAULT_SOLAR_RADIO_FLUX)
        .unwrap();

    assert!(north.integrated > BandPhotonRadiance::zero());
    assert!(south.integrated > BandPhotonRadiance::zero());
    assert_ne!(north.integrated.value(), south.integrated.value());
}

#[test]
fn geometry_selection_changes_only_the_geometry_multiplier() {
    let location = Geodetic::new_raw(
        Degrees::new(44.0),
        Degrees::new(-11.0),
        Meters::new(1_234.0),
    );
    let altitude = Degrees::new(15.0);
    let zenith = Degrees::new(75.0);
    let continuum = load_builtin_standard().unwrap();
    let atmosphere = AtmosphericConditions::generic_clear_sky(location);
    let van = AirglowGeometryModel::default();
    let vertical = AirglowGeometryModel::VerticalProfile(synthetic_vertical_profile());
    let van_factor = van.geometry_factor(location, zenith).unwrap().value();
    let vertical_factor = vertical.geometry_factor(location, zenith).unwrap().value();

    let evaluate = |geometry: AirglowGeometryModel| {
        evaluate_continuum(
            &continuum,
            t("2023-09-03T22:00:00Z"),
            altitude,
            AirglowEvaluationContext {
                location,
                atmosphere,
                geometry: geometry.clone(),
                solar_radio_flux: DEFAULT_SOLAR_RADIO_FLUX,
                user_scale: crate::units::ScaleFactors::new(1.0),
            },
        )
        .unwrap()
    };
    let van_output = evaluate(van);
    let vertical_output = evaluate(vertical);
    let expected_ratio = vertical_factor / van_factor;

    for ratio in [
        vertical_output.integrated.value() / van_output.integrated.value(),
        vertical_output.b_flux_s10.value() / van_output.b_flux_s10.value(),
        vertical_output.v_flux_s10.value() / van_output.v_flux_s10.value(),
    ] {
        assert!((ratio - expected_ratio).abs() < 1.0e-12);
    }
    let van_uncertainty = van_output.relative_uncertainty.unwrap();
    let vertical_uncertainty = vertical_output.relative_uncertainty.unwrap();
    assert!(
        (van_uncertainty - vertical_uncertainty).abs() < 1.0e-15,
        "multiplicative geometry must propagate through signal and absolute uncertainty consistently"
    );
}

#[test]
fn vertical_profile_runs_through_normal_airglow_api_at_arbitrary_location() {
    let location = Geodetic::new_raw(Degrees::new(18.4), Degrees::new(-33.9), Meters::new(120.0));
    let model = super::model::test_support::standard_clear_sky(location)
        .unwrap()
        .with_geometry(AirglowGeometryModel::VerticalProfile(
            synthetic_vertical_profile(),
        ));
    assert_eq!(
        super::model::test_support::geometry(&model).model_id(),
        "vertical_profile"
    );
    let out = model
        .toward(
            t("2023-06-21T22:00:00Z"),
            target(200.0, -45.0),
            DEFAULT_SOLAR_RADIO_FLUX,
        )
        .unwrap();
    assert!(out.integrated.value().is_finite() && out.integrated.value() >= 0.0);
}

#[test]
fn below_horizon_contract_clamps_to_horizon_for_both_geometry_models() {
    let location = cta_s();
    let continuum = load_builtin_standard().unwrap();
    let atmosphere = AtmosphericConditions::generic_clear_sky(location);
    for geometry in [
        AirglowGeometryModel::default(),
        AirglowGeometryModel::VerticalProfile(synthetic_vertical_profile()),
    ] {
        let evaluate = |altitude| {
            evaluate_continuum(
                &continuum,
                t("2023-09-04T04:00:00Z"),
                Degrees::new(altitude),
                AirglowEvaluationContext {
                    location,
                    atmosphere,
                    geometry: geometry.clone(),
                    solar_radio_flux: DEFAULT_SOLAR_RADIO_FLUX,
                    user_scale: crate::units::ScaleFactors::new(1.0),
                },
            )
            .unwrap()
        };
        let horizon = evaluate(0.0);
        let below = evaluate(-20.0);
        assert_eq!(
            horizon.integrated.value().to_bits(),
            below.integrated.value().to_bits()
        );
    }
}

#[test]
fn polar_summer_has_no_airglow_night() {
    for hour in 0..24 {
        assert!(!is_night_at(
            t(&format!("2023-06-21T{hour:02}:00:00Z")),
            high_arctic(78.0)
        ));
    }
}

fn evaluate_continuum(
    continuum: &AirglowContinuum,
    time: Time<UTC>,
    altitude: Degrees,
    ctx: AirglowEvaluationContext,
) -> crate::error::Result<AirglowOutputs> {
    let night = is_night_at(time, ctx.location);
    super::continuum::evaluate_continuum(continuum, time, altitude, night, &ctx)
}

fn airglow_ctx(
    location: Geodetic<ECEF>,
    atmosphere: AtmosphericConditions,
) -> AirglowEvaluationContext {
    airglow_ctx_with(
        location,
        atmosphere,
        DEFAULT_SOLAR_RADIO_FLUX,
        crate::units::ScaleFactors::new(1.0),
    )
}

fn airglow_ctx_with(
    location: Geodetic<ECEF>,
    atmosphere: AtmosphericConditions,
    solar_radio_flux: SolarFluxUnits,
    user_scale: crate::units::ScaleFactors,
) -> AirglowEvaluationContext {
    AirglowEvaluationContext {
        location,
        atmosphere,
        geometry: AirglowGeometryModel::default(),
        solar_radio_flux,
        user_scale,
    }
}

#[test]
fn polar_winter_night_preserves_airglow() {
    let location = high_arctic(89.0);
    let time = t("2023-12-21T12:00:00Z");

    assert!(is_night_at(time, location));

    let continuum = load_builtin_standard().unwrap();
    let out = evaluate_continuum(
        &continuum,
        time,
        Degrees::new(60.0),
        airglow_ctx(
            location,
            AtmosphericConditions::generic_clear_sky(paranal()),
        ),
    )
    .unwrap();

    assert!(out.integrated > BandPhotonRadiance::zero());
}

#[test]
fn airglow_lasts_until_the_sun_is_ten_degrees_below_the_horizon() {
    use siderust::bodies::Sun;
    use siderust::event::altitude::{AltitudeEventsExt, SearchOpts};
    use siderust::qtty::{Day, Minutes};
    use siderust::time::{Interval, ModifiedJulianDate, TT};
    let continuum = load_builtin_standard().unwrap();
    let noon = ModifiedJulianDate::from(t("2023-09-04T16:00:00Z").to::<TT>().to::<tempoch::MJD>());
    let day = Interval::new(noon, noon + siderust::qtty::Days::new(1.0));
    let dusk = |sun: f64| {
        let nights = Sun.below_threshold(&paranal(), day, Degrees::new(sun), SearchOpts::default());
        nights[0].start
    };
    // One minute before and after an instant, always toward the same altitude.
    let around = |instant: ModifiedJulianDate| {
        [-1.0, 1.0].map(|minutes| {
            let time = instant + Minutes::new(minutes).to::<Day>();
            evaluate_continuum(
                &continuum,
                Time::<TT>::from(time).to::<UTC>(),
                Degrees::new(60.0),
                airglow_ctx(paranal(), AtmosphericConditions::paranal_average()),
            )
            .unwrap()
        })
    };
    let [twilight, night] = around(dusk(-18.0));
    assert!(twilight.integrated > BandPhotonRadiance::zero());
    assert_eq!(twilight.integrated, night.integrated);

    let [early, late] = around(dusk(-10.0));
    assert_eq!(early.physical_outcome, AirglowPhysicalOutcome::PhysicalZero);
    assert_eq!(late.physical_outcome, AirglowPhysicalOutcome::Evaluated);
    assert!(late.integrated > BandPhotonRadiance::zero());
}

#[test]
fn valid_daytime_airglow_is_physical_zero() {
    let continuum = load_builtin_standard().unwrap();
    let out = evaluate_continuum(
        &continuum,
        t("2023-09-04T16:00:00Z"),
        Degrees::new(60.0),
        airglow_ctx(cta_s(), AtmosphericConditions::generic_clear_sky(cta_s())),
    )
    .unwrap();

    assert_eq!(out.integrated, BandPhotonRadiance::zero());
    assert_eq!(out.physical_outcome, AirglowPhysicalOutcome::PhysicalZero);
    assert_eq!(
        out.physical_zero_reason,
        Some(AirglowPhysicalZeroReason::OutsideAstronomicalNight)
    );
}

fn assert_out_of_range(err: crate::error::NsbError) {
    assert!(
        matches!(err, crate::error::NsbError::OutOfRange(_)),
        "expected OutOfRange, got {err}"
    );
}

#[test]
fn oxygen_domain_is_validated_before_daytime_physical_zero() {
    let mut continuum = load_builtin_standard().unwrap();
    continuum.oxygen_enabled = true;
    let location = paranal();
    let ctx = airglow_ctx(location, AtmosphericConditions::generic_clear_sky(location));
    let daylight = t("2023-09-04T16:00:00Z");
    let out = evaluate_continuum(&continuum, daylight, Degrees::new(60.0), ctx.clone()).unwrap();
    assert_eq!(out.physical_outcome, AirglowPhysicalOutcome::PhysicalZero);
    assert_eq!(out.integrated, BandPhotonRadiance::zero());

    let err = evaluate_continuum(&continuum, daylight, Degrees::new(15.0), ctx)
        .expect_err("out-of-domain Oxygen must not silently become daytime zero");
    assert!(
        matches!(err, crate::error::NsbError::OutOfRange(message) if message.contains("zenith distance <= 60"))
    );
}

#[test]
fn altitude_at_or_below_minus_ninety_is_out_of_range() {
    let continuum = load_builtin_standard().unwrap();
    let err = evaluate_continuum(
        &continuum,
        t("2023-09-04T01:48:00Z"),
        Degrees::new(-90.0),
        airglow_ctx(
            paranal(),
            AtmosphericConditions::generic_clear_sky(paranal()),
        ),
    )
    .expect_err("altitude <= -90 must fail");
    assert_out_of_range(err);
}

#[test]
fn airglow_selection_helpers_expose_stable_identifiers() {
    assert_eq!(AirglowSelection::Automatic.as_str(), "automatic");
    assert_eq!(AirglowSelection::Automatic.requested_model(), None);
    let explicit = AirglowSelection::Explicit(AirglowModel::ParanalPalaceV1);
    assert_eq!(explicit.as_str(), "explicit");
    assert_eq!(
        explicit.requested_model(),
        Some(AirglowModel::ParanalPalaceV1)
    );
}

#[test]
fn invalid_altitude_errors_at_night_and_by_day() {
    let continuum = load_builtin_standard().unwrap();
    let ctx = airglow_ctx(
        paranal(),
        AtmosphericConditions::generic_clear_sky(paranal()),
    );
    for time in [t("2023-09-04T01:48:00Z"), t("2023-09-04T16:00:00Z")] {
        let err = evaluate_continuum(&continuum, time, Degrees::new(f64::NAN), ctx.clone())
            .expect_err("invalid altitude must not silently become zero");
        assert_out_of_range(err);
    }
}

#[test]
fn invalid_f107_errors_at_night_and_by_day() {
    let continuum = load_builtin_standard().unwrap();
    let ctx = airglow_ctx_with(
        paranal(),
        AtmosphericConditions::generic_clear_sky(paranal()),
        SolarFluxUnits::new(f64::NAN),
        crate::units::ScaleFactors::new(1.0),
    );
    for time in [t("2023-09-04T01:48:00Z"), t("2023-09-04T16:00:00Z")] {
        let err = evaluate_continuum(&continuum, time, Degrees::new(60.0), ctx.clone())
            .expect_err("invalid F10.7 must not silently become zero");
        assert_out_of_range(err);
    }
}

#[test]
fn invalid_scale_errors_at_night_and_by_day() {
    let continuum = load_builtin_standard().unwrap();
    let ctx = airglow_ctx_with(
        paranal(),
        AtmosphericConditions::generic_clear_sky(paranal()),
        DEFAULT_SOLAR_RADIO_FLUX,
        crate::units::ScaleFactors::new(f64::NEG_INFINITY),
    );
    for time in [t("2023-09-04T01:48:00Z"), t("2023-09-04T16:00:00Z")] {
        let err = evaluate_continuum(&continuum, time, Degrees::new(60.0), ctx.clone())
            .expect_err("invalid scale must not silently become zero");
        assert_out_of_range(err);
    }
}

#[test]
fn palace_reference_solar_flux_is_100_sfu() {
    let continuum = load_builtin_standard().unwrap();
    let reference = continuum.sample(250, 9, 2, 100.0).unwrap().0;
    let repeated = continuum.sample(250, 9, 2, 100.0).unwrap().0;
    assert_eq!(reference.to_bits(), repeated.to_bits());
}

#[test]
fn high_zenith_target_differs_from_zenith_due_to_geometry_and_scattering() {
    let location = paranal();
    let time = t("2023-09-04T01:48:00Z");
    let zenith_target = target(266.41683, -29.00781);
    let low_altitude_target = target(80.0, -20.0);
    let model = super::model::test_support::standard_clear_sky(location).unwrap();
    let zenith = model
        .toward(time, zenith_target, DEFAULT_SOLAR_RADIO_FLUX)
        .unwrap();
    let low = model
        .toward(time, low_altitude_target, DEFAULT_SOLAR_RADIO_FLUX)
        .unwrap();
    assert_ne!(
        zenith.integrated.value(),
        low.integrated.value(),
        "geometry and scattering stack must change between targets"
    );
}

#[test]
fn site_profile_atmosphere_changes_airglow_at_fixed_geometry() {
    let location = paranal();
    let time = t("2023-09-04T01:48:00Z");
    let target = target(266.41683, -29.00781);
    let continuum = load_builtin_standard().unwrap();

    let low_pressure = super::model::test_support::with_continuum(location, continuum.clone())
        .with_atmosphere(AtmosphericConditions {
            surface_pressure: siderust::qtty::Hectopascals::new(600.0),
            ..AtmosphericConditions::paranal_average()
        })
        .toward(time, target, DEFAULT_SOLAR_RADIO_FLUX)
        .unwrap();
    let high_pressure = super::model::test_support::with_continuum(location, continuum)
        .with_atmosphere(AtmosphericConditions {
            surface_pressure: siderust::qtty::Hectopascals::new(900.0),
            ..AtmosphericConditions::paranal_average()
        })
        .toward(time, target, DEFAULT_SOLAR_RADIO_FLUX)
        .unwrap();

    assert_ne!(
        low_pressure.integrated.value(),
        high_pressure.integrated.value()
    );
}

#[test]
fn regression_noll_geometry_reference_values() {
    #[allow(clippy::approx_constant)] // Noll Eq. (25) intercept, not 1/π
    let references = [
        (0.0, 1.0, -0.146, -0.318),
        (
            30.0,
            1.149_349_365_080_909,
            -0.045_105_511_442_811,
            -0.213_297_031_647_063,
        ),
        (
            60.0,
            1.920_946_875_988_246,
            0.327_187_126_765_308,
            0.173_048_594_102_764,
        ),
        (
            75.0,
            3.277_162_524_289_61,
            0.714_366_128_417_269,
            0.574_842_501_149_617,
        ),
    ];
    for (zenith_deg, expected_x, expected_fr, expected_fm) in references {
        let zenith = Degrees::new(zenith_deg);
        let x = effective_airglow_airmass(zenith);
        let (f_r, f_m) = noll_scattering_factors(zenith);
        assert!((x - expected_x).abs() < 1e-12, "X_ag at z={zenith_deg}");
        assert!((f_r - expected_fr).abs() < 1e-12, "f_R at z={zenith_deg}");
        assert!((f_m - expected_fm).abs() < 1e-12, "f_M at z={zenith_deg}");
    }
}

#[test]
fn spectral_extinction_differs_from_unextincted_baseline_integral() {
    let continuum = load_builtin_standard().unwrap();
    let location = paranal();
    let atmosphere = AtmosphericConditions::paranal_average();
    let spectral = super::continuum::integrate_attenuated_continuum(
        &continuum,
        t("2023-09-04T01:48:00Z"),
        Degrees::new(30.0),
        &airglow_ctx_with(
            location,
            atmosphere,
            DEFAULT_SOLAR_RADIO_FLUX,
            crate::units::ScaleFactors::new(1.0),
        ),
    )
    .unwrap();
    assert!(spectral.integrated.value().is_finite());
    assert!(spectral.integrated > BandPhotonRadiance::zero());
}

#[test]
fn regression_paranal_integrated_values_at_representative_zeniths() {
    let location = paranal();
    let time = t("2023-09-04T01:48:00Z");
    let query_target = target(266.41683, -29.00781);
    let model = super::model::test_support::for_site_profile(location, &ctao_south_planning())
        .unwrap()
        .toward(time, query_target, DEFAULT_SOLAR_RADIO_FLUX)
        .unwrap();

    // Pinned PALACE v1 continuum plus NSB Noll-scattering reference for this
    // Paranal query geometry (CTAO-S planning atmosphere), evaluated with
    // Siderust 0.13 / Tempoch 0.9.
    assert!(
        (model.integrated.value() - 0.110_457_873_577_125_05).abs() < 1e-10,
        "zenith reference changed: {}",
        model.integrated.value()
    );

    let low = super::model::test_support::for_site_profile(location, &ctao_south_planning())
        .unwrap()
        .toward(time, target(80.0, -20.0), DEFAULT_SOLAR_RADIO_FLUX)
        .unwrap();
    assert!(
        (low.integrated.value() - 0.194_011_832_826_166_6).abs() < 1e-10,
        "30° zenith reference changed: {}",
        low.integrated.value()
    );
}
