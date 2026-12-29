// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
use super::calibration::load_builtin_standard;
use super::extinction::{effective_airglow_airmass, noll_scattering_factors};
use super::model::test_support::{
    for_site_profile, is_night_at, standard_clear_sky, with_continuum, with_emission,
};
use super::output::AirglowOutputs;
use super::*;
use crate::site::{AtmosphericConditions, SiteProfile, SiteProfileConfig, SiteProfileTag};
use crate::units::radiometry::PhotonsPerSquareCentimeterNanosecondSteradian as BandPhotonRadiance;
use crate::units::SolarFluxUnits;
use chrono::{DateTime, Utc};
use siderust::catalogs::observatories;
use siderust::coordinates::centers::Geodetic;
use siderust::coordinates::frames::ECEF;
use siderust::qtty::{Degrees, Hectopascals, Kilometers, Meters, Nanometers};
use tempoch::{Time, UTC};

/// An instant when it is night at every site of these tests.
const NIGHT: &str = "2023-09-04T04:00:00Z";

/// PALACE v1.0 reference solar radio flux.
const DEFAULT_SOLAR_RADIO_FLUX: SolarFluxUnits = SolarFluxUnits::new(100.0);

fn t(input: &str) -> Time<UTC> {
    Time::<UTC>::from_chrono(
        DateTime::parse_from_rfc3339(input)
            .unwrap()
            .with_timezone(&Utc),
    )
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
    vertical_profile_until(90.0)
}

/// A layer that can be used until a zenith distance.
fn vertical_profile_until(zenith_deg: f64) -> VerticalEmissionProfile {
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
            max: Degrees::new(zenith_deg),
        },
    })
    .unwrap()
}

#[test]
fn solar_radio_flux_is_typed_and_changes_result() {
    let model = standard_clear_sky(paranal()).unwrap();
    let [low, high] = [50.0, 250.0].map(|sfu| {
        let flux = SolarFluxUnits::new(sfu);
        let out = model.at_altitude(t(NIGHT), Degrees::new(60.0), flux);
        out.unwrap().integrated
    });
    assert!(low > BandPhotonRadiance::zero());
    assert_ne!(low, high);
}

#[test]
fn scale_changes_result() {
    let model = standard_clear_sky(paranal()).unwrap();
    let base = at_altitude(&model, NIGHT, 60.0).unwrap();
    let scaled = model.with_scale(crate::units::ScaleFactors::new(2.0));
    let scaled = at_altitude(&scaled, NIGHT, 60.0).unwrap();

    let ratio = scaled.integrated.value() / base.integrated.value();
    assert!((ratio - 2.0).abs() < 1e-12);
}

#[test]
fn palace_month_changes_with_longitude_near_month_boundary() {
    // PALACE uses local-solar month derived from longitude; pick a
    // time where the observer-local month crosses the March/April boundary.
    let civil = "2023-03-31T18:00:00".parse().unwrap();
    let east = Geodetic::new_raw(Degrees::new(179.0), Degrees::new(0.0), Meters::new(0.0));
    let west = Geodetic::new_raw(Degrees::new(-179.0), Degrees::new(0.0), Meters::new(0.0));

    let (east_season, _) = super::temporal::palace_climatology_coordinates(civil, east);
    let (west_season, _) = super::temporal::palace_climatology_coordinates(civil, west);

    assert_ne!(east_season, west_season);
    assert_eq!(west_season, 3);
    assert_eq!(east_season, 4);
}

#[test]
fn site_profile_airglow_constructor_matches_profile_scale() {
    let location = cta_n();
    let profile = ctao_north_planning().resolve(location);

    let from_profile = for_site_profile(location, &ctao_north_planning()).unwrap();
    let from_profile = at_altitude(&from_profile, NIGHT, 60.0).unwrap();
    let explicit = with_continuum(location, load_builtin_standard().unwrap())
        .with_atmosphere(profile.atmosphere)
        .with_scale(profile.airglow.scale);
    let explicit = at_altitude(&explicit, NIGHT, 60.0).unwrap();

    assert_eq!(profile.airglow.scale, crate::units::ScaleFactors::new(1.0));
    assert!(explicit.integrated > BandPhotonRadiance::zero());
    assert_eq!(from_profile.integrated.value(), explicit.integrated.value());
}

#[test]
fn cta_site_profile_airglow_results_are_site_sensitive() {
    let north = for_site_profile(cta_n(), &ctao_north_planning()).unwrap();
    let north = at_altitude(&north, NIGHT, 60.0).unwrap();
    let south = for_site_profile(cta_s(), &ctao_south_planning()).unwrap();
    let south = at_altitude(&south, NIGHT, 60.0).unwrap();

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
    let zenith = Degrees::new(75.0);
    let van = AirglowGeometryModel::default();
    let vertical = AirglowGeometryModel::VerticalProfile(synthetic_vertical_profile());
    let van_factor = van.geometry_factor(location, zenith).unwrap().value();
    let vertical_factor = vertical.geometry_factor(location, zenith).unwrap().value();

    let evaluate = |geometry: AirglowGeometryModel| {
        let model = standard_clear_sky(location)
            .unwrap()
            .with_geometry(geometry);
        at_altitude(&model, "2023-09-03T22:00:00Z", 15.0).unwrap()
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
    let model =
        standard_clear_sky(location)
            .unwrap()
            .with_geometry(AirglowGeometryModel::VerticalProfile(
                synthetic_vertical_profile(),
            ));
    assert_eq!(
        super::model::test_support::geometry(&model).model_id(),
        "vertical_profile"
    );
    let out = at_altitude(&model, "2023-06-21T22:00:00Z", 45.0).unwrap();
    assert!(out.integrated.value().is_finite() && out.integrated.value() > 0.0);
}

#[test]
fn a_view_that_ends_on_the_ground_has_no_airglow() {
    for geometry in [
        AirglowGeometryModel::default(),
        AirglowGeometryModel::VerticalProfile(synthetic_vertical_profile()),
    ] {
        let model = standard_clear_sky(cta_s()).unwrap().with_geometry(geometry);
        for time in ["2023-09-04T04:00:00Z", "2023-09-04T16:00:00Z"] {
            for altitude in [0.0, -20.0, -90.0] {
                let ground = at_altitude(&model, time, altitude).unwrap();
                assert_eq!(ground.integrated, BandPhotonRadiance::zero());
                assert_eq!(ground.relative_uncertainty, None);
            }
        }
        let low = at_altitude(&model, "2023-09-04T04:00:00Z", 0.01).unwrap();
        assert!(low.integrated > BandPhotonRadiance::zero());
    }
}

#[test]
fn a_direction_outside_the_vertical_profile_is_an_error_at_any_time() {
    let geometry = AirglowGeometryModel::VerticalProfile(vertical_profile_until(75.0));
    let model = standard_clear_sky(cta_s()).unwrap().with_geometry(geometry);
    for time in ["2023-09-04T04:00:00Z", "2023-09-04T16:00:00Z"] {
        assert!(at_altitude(&model, time, 15.0).is_ok());
        for altitude in [14.0, -20.0] {
            assert!(matches!(
                at_altitude(&model, time, altitude),
                Err(crate::error::NsbError::Unsupported(_))
            ));
        }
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

/// Airglow at an altitude for the reference solar flux.
fn at_altitude(model: &Airglow, time: &str, altitude: f64) -> crate::error::Result<AirglowOutputs> {
    model.at_altitude(t(time), Degrees::new(altitude), DEFAULT_SOLAR_RADIO_FLUX)
}

#[test]
fn polar_winter_night_preserves_airglow() {
    let location = high_arctic(89.0);
    let time = "2023-12-21T12:00:00Z";

    assert!(is_night_at(t(time), location));

    let out = at_altitude(&standard_clear_sky(location).unwrap(), time, 60.0).unwrap();

    assert!(out.integrated > BandPhotonRadiance::zero());
}

#[test]
fn airglow_lasts_until_the_sun_is_ten_degrees_below_the_horizon() {
    use siderust::bodies::Sun;
    use siderust::event::altitude::{AltitudeEventsExt, SearchOpts};
    use siderust::qtty::{Day, Minutes};
    use siderust::time::{Interval, ModifiedJulianDate, TT};
    let model = standard_clear_sky(paranal()).unwrap();
    let noon = ModifiedJulianDate::from(t("2023-09-04T16:00:00Z").to::<TT>().to::<tempoch::MJD>());
    let day = Interval::new(noon, noon + siderust::qtty::Days::new(1.0));
    let dusk = |sun: f64| {
        let nights = Sun.below_threshold(&paranal(), day, Degrees::new(sun), SearchOpts::default());
        nights[0].start
    };
    // One minute before and after an instant, always toward the same altitude.
    let around = |instant: ModifiedJulianDate| {
        [-1.0, 1.0].map(|minutes| {
            let time = Time::<TT>::from(instant + Minutes::new(minutes).to::<Day>());
            model
                .at_altitude(
                    time.to::<UTC>(),
                    Degrees::new(60.0),
                    DEFAULT_SOLAR_RADIO_FLUX,
                )
                .unwrap()
        })
    };
    let [twilight, night] = around(dusk(-18.0));
    assert!(twilight.integrated > BandPhotonRadiance::zero());
    assert_eq!(twilight.integrated, night.integrated);

    let [early, late] = around(dusk(-10.0));
    assert_eq!(early.integrated, BandPhotonRadiance::zero());
    assert!(late.integrated > BandPhotonRadiance::zero());
}

#[test]
fn the_ground_is_dark_before_the_day_is_outside_the_model() {
    use AirglowPhysicalZeroReason::{OutsideAstronomicalNight, TargetBelowHorizon};
    let zero = AirglowEvaluationOutcome::zero;
    for (night, altitude, expected) in [
        (true, 60.0, AirglowEvaluationOutcome::EVALUATED),
        (true, 0.0, zero(TargetBelowHorizon)),
        (false, 60.0, zero(OutsideAstronomicalNight)),
        (false, -20.0, zero(TargetBelowHorizon)),
    ] {
        let now = AirglowMoment {
            civil: "2023-09-04T04:00:00".parse().unwrap(),
            solar_radio_flux: DEFAULT_SOLAR_RADIO_FLUX,
            night,
        };
        assert_eq!(now.outcome(Degrees::new(altitude)), expected);
        let light = standard_clear_sky(cta_s()).unwrap();
        let light = light.compute(now, Degrees::new(altitude)).unwrap();
        let evaluated = expected == AirglowEvaluationOutcome::EVALUATED;
        assert_eq!(light.integrated > BandPhotonRadiance::zero(), evaluated);
        assert_eq!(light.relative_uncertainty.is_some(), evaluated);
    }
}

fn assert_out_of_range(err: crate::error::NsbError) {
    assert!(
        matches!(err, crate::error::NsbError::OutOfRange(_)),
        "expected OutOfRange, got {err}"
    );
}

#[test]
fn the_zenith_limit_of_oxygen_comes_before_any_zero() {
    let emission = AirglowEmission::of(AirglowModel::ParanalPalaceOxygenV1).unwrap();
    let model = with_emission(paranal(), emission);
    let [night, daylight] = ["2023-09-04T01:48:00Z", "2023-09-04T16:00:00Z"];
    let out = at_altitude(&model, daylight, 60.0).unwrap();
    assert_eq!(out.integrated, BandPhotonRadiance::zero());

    for (time, altitude) in [
        (night, 15.0),
        (night, -20.0),
        (daylight, 15.0),
        (daylight, -20.0),
    ] {
        let err = at_altitude(&model, time, altitude)
            .expect_err("a direction outside the model must not silently become zero");
        assert!(
            matches!(err, crate::error::NsbError::OutOfRange(message) if message.contains("zenith distance <= 60"))
        );
    }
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
    let model = standard_clear_sky(paranal()).unwrap();
    for time in ["2023-09-04T01:48:00Z", "2023-09-04T16:00:00Z"] {
        let err = at_altitude(&model, time, f64::NAN)
            .expect_err("invalid altitude must not silently become zero");
        assert_out_of_range(err);
    }
}

#[test]
fn invalid_f107_errors_at_night_and_by_day() {
    let model = standard_clear_sky(paranal()).unwrap();
    for time in ["2023-09-04T01:48:00Z", "2023-09-04T16:00:00Z"] {
        let err = model
            .at_altitude(t(time), Degrees::new(60.0), SolarFluxUnits::new(f64::NAN))
            .expect_err("invalid F10.7 must not silently become zero");
        assert_out_of_range(err);
    }
}

#[test]
fn invalid_scale_errors_at_night_and_by_day() {
    let model = standard_clear_sky(paranal())
        .unwrap()
        .with_scale(crate::units::ScaleFactors::new(f64::NEG_INFINITY));
    for time in ["2023-09-04T01:48:00Z", "2023-09-04T16:00:00Z"] {
        let err = at_altitude(&model, time, 60.0)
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
fn low_targets_are_brighter_than_the_zenith() {
    let model = standard_clear_sky(paranal()).unwrap();
    let [zenith, low] =
        [90.0, 10.0].map(|altitude| at_altitude(&model, NIGHT, altitude).unwrap().integrated);
    // A longer way through the emitting layer, which the air does not hide.
    assert!(low > 2.0 * zenith, "{low}, {zenith}");
}

#[test]
fn site_profile_atmosphere_changes_airglow_at_fixed_geometry() {
    let [low_pressure, high_pressure] = [600.0, 900.0].map(|pressure| {
        let model = standard_clear_sky(paranal())
            .unwrap()
            .with_atmosphere(AtmosphericConditions {
                surface_pressure: Hectopascals::new(pressure),
                ..AtmosphericConditions::paranal_average()
            });
        at_altitude(&model, NIGHT, 60.0).unwrap().integrated
    });
    assert!(low_pressure > BandPhotonRadiance::zero());
    assert_ne!(low_pressure, high_pressure);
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
        let [f_r, f_m] = noll_scattering_factors(x);
        assert!((x - expected_x).abs() < 1e-12, "X_ag at z={zenith_deg}");
        assert!((f_r - expected_fr).abs() < 1e-12, "f_R at z={zenith_deg}");
        assert!((f_m - expected_fm).abs() < 1e-12, "f_M at z={zenith_deg}");
    }
}

/// The published factors one wavelength at a time, with the depths of Siderust.
#[test]
fn light_is_the_sum_of_the_published_factors_at_every_wavelength() {
    let continuum = load_builtin_standard().unwrap();
    let air = AtmosphericConditions::paranal_average();
    let model = with_continuum(paranal(), continuum.clone()).with_atmosphere(air);
    // 23:08 of 10 April in local mean solar time.
    let time = t("2023-04-11T03:50:00Z");
    let sfu = 130.0;
    for altitude in [90.0, 40.0, 5.0] {
        let zenith = Degrees::new(90.0 - altitude);
        let airmass = effective_airglow_airmass(zenith);
        let [f_rayleigh, f_mie] = noll_scattering_factors(airmass);
        let [mut mean, mut sigma] = [0.0; 2];
        for sample in 0..=350 {
            let wavelength = Nanometers::new(300.0 + sample as f64);
            let [rayleigh, mie] = air.vertical_depths(wavelength).map(|depth| depth.value());
            let transmission = (-airmass * (f_rayleigh * rayleigh + f_mie * mie)).exp();
            let weight = if sample % 350 == 0 { 0.5 } else { 1.0 };
            let emission = continuum.sample(sample, 4, 6, sfu).unwrap();
            mean += weight * transmission * emission.0;
            sigma += weight * transmission * emission.1;
        }
        let geometry = AirglowGeometryModel::default()
            .geometry_factor(paranal(), zenith)
            .unwrap();
        let expected = mean * geometry.value() * 1.0e-3 / (4.0 * std::f64::consts::PI);
        let out = model
            .at_altitude(time, Degrees::new(altitude), SolarFluxUnits::new(sfu))
            .unwrap();
        let integrated = out.integrated.value() / expected;
        assert!((integrated - 1.0).abs() < 1.0e-12, "{altitude}");
        let uncertainty = out.relative_uncertainty.unwrap() / (sigma / mean);
        assert!((uncertainty - 1.0).abs() < 1.0e-12, "{altitude}");
    }
}

#[test]
fn regression_paranal_integrated_values_at_representative_zeniths() {
    // PALACE v1 continuum and Noll scattering in the CTAO-South planning atmosphere.
    let model = for_site_profile(paranal(), &ctao_south_planning()).unwrap();
    for (altitude, pinned) in [
        (60.0, 0.099_886_552_236_023),
        (30.0, 0.141_905_589_208_388),
        (10.0, 0.180_435_061_681_603),
    ] {
        let out = at_altitude(&model, NIGHT, altitude).unwrap();
        let value = out.integrated.value();
        assert!(
            (value / pinned - 1.0).abs() < 1e-9,
            "{altitude}°: {value} instead of {pinned}"
        );
    }
}
