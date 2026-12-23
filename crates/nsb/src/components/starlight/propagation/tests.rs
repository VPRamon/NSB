// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
use super::*;
use crate::units::radiometry::S10s;
use siderust::atmosphere::MieParams;
use siderust::qtty::{Hectopascals, Kilometers, OpticalDepths};

fn atmosphere(pressure: f64, aerosol: f64) -> AtmosphericConditions {
    AtmosphericConditions {
        surface_pressure: Hectopascals::new(pressure),
        rayleigh_scale_height: Kilometers::new(8.0),
        mie_params: MieParams {
            tau0: OpticalDepths::new(aerosol),
            ..MieParams::PARANAL
        },
    }
}

fn band(propagation: &PropagationTable, altitude: f64) -> Factors {
    let unit = StarlightOutputs::new(BandPhotonRadiance::new(1.0), S10s::new(0.0), S10s::new(0.0));
    let zero = StarlightOutputs::new(BandPhotonRadiance::new(0.0), S10s::new(0.0), S10s::new(0.0));
    let altitude = Degrees::new(altitude);
    Factors {
        direct: propagation.apply(unit, zero, altitude).integrated.value(),
        scattered: propagation.apply(zero, unit, altitude).integrated.value(),
    }
}

/// The fixture comes from `scripts/generate-starlight-propagation-reference.py`,
/// which shares no code and no quadrature nodes with this module.
#[test]
fn factors_match_the_independent_quadrature() {
    let reference: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../tests/data/starlight-propagation-reference.json"
    ))
    .unwrap();
    for case in reference["cases"].as_array().unwrap() {
        let number = |key: &str| case[key].as_f64().unwrap();
        let propagation = PropagationTable::new(atmosphere(
            number("pressure_hpa"),
            number("aerosol_tau_550"),
        ))
        .unwrap();
        for point in case["points"].as_array().unwrap() {
            let zenith = point["zenith_deg"].as_f64().unwrap();
            let expected = |key: &str| point[key].as_f64().unwrap();
            let actual = band(&propagation, 90.0 - zenith);
            let context = format!("{} z={zenith}: {actual:?}", case["name"]);
            assert!(
                (actual.direct - expected("direct")).abs() < 1e-6,
                "{context}"
            );
            assert!(
                (actual.scattered / expected("scattered") - 1.0).abs() < 1e-3,
                "{context}"
            );
        }
    }
}

#[test]
fn transparent_air_leaves_starlight_unchanged() {
    let lines = [Line {
        wavelength: Nanometers::new(450.0),
        weight: 1.0,
        rayleigh: 0.0,
        aerosol: 0.0,
    }];
    let channel = Channel::new(lines.to_vec()).unwrap();
    for zenith in [0.0, 0.7, 1.4] {
        let factors = channel.factors(zenith);
        assert_eq!(factors.direct, 1.0);
        assert_eq!(factors.scattered, 0.0);
    }
}

#[test]
fn light_is_lost_towards_the_horizon_and_never_created() {
    for (pressure, aerosol) in [(600.0, 0.0), (744.0, 0.05), (1013.25, 0.4)] {
        let propagation = PropagationTable::new(atmosphere(pressure, aerosol)).unwrap();
        let mut previous = 1.0;
        for step in 0..=890 {
            let factors = band(&propagation, 90.0 - f64::from(step) / 10.0);
            assert!(factors.direct < previous, "{step}: {factors:?}");
            assert!(factors.scattered > 0.0, "{step}: {factors:?}");
            assert!(
                factors.direct + factors.scattered < 1.0,
                "{step}: {factors:?}"
            );
            previous = factors.direct;
        }
    }
}

/// A fit that oscillates would leave spurious extrema for the window search.
#[test]
fn fitted_scattering_follows_the_integral_between_nodes() {
    let propagation = PropagationTable::new(atmosphere(744.0, 0.05)).unwrap();
    let zeniths = gauss_unit_interval(ZENITH_NODES).unwrap();
    let azimuths = gauss_unit_interval(AZIMUTH_NODES).unwrap();
    for step in 0..=45 {
        let zenith = f64::from(2 * step).min(89.9_f64).to_radians();
        let exact = scattered_fraction(
            &propagation.band.lines,
            zenith,
            airmass_at,
            &zeniths,
            &azimuths,
        );
        let fitted = propagation.band.factors(zenith).scattered;
        assert!(
            (fitted / exact - 1.0).abs() < 1e-4,
            "{step}: {fitted} {exact}"
        );
    }
}

#[test]
fn nothing_arrives_from_the_horizon_or_below() {
    let propagation = PropagationTable::new(atmosphere(744.0, 0.05)).unwrap();
    for altitude in [0.0, -1e-9, -30.0] {
        let factors = band(&propagation, altitude);
        assert_eq!((factors.direct, factors.scattered), (0.0, 0.0));
    }
}

#[test]
fn uncertainties_keep_a_valid_triplet_and_absent_values_stay_absent() {
    let propagation = PropagationTable::new(atmosphere(744.0, 0.05)).unwrap();
    let radiance = BandPhotonRadiance::new;
    let pixel = StarlightOutputs::new(radiance(0.2), S10s::new(40.0), S10s::new(60.0))
        .with_uncertainties(radiance(0.02), radiance(0.03), radiance(0.04));
    let mean = StarlightOutputs::new(radiance(0.1), S10s::new(20.0), S10s::new(30.0))
        .with_uncertainties(radiance(0.01), radiance(0.02), radiance(0.03));
    let ground = propagation.apply(pixel, mean, Degrees::new(50.0));
    assert!(ground.is_finite_non_negative());
    assert!(ground.total_uncertainty.unwrap() < radiance(0.04));
    // Redder light crosses the air more easily.
    assert!(ground.v_flux_s10 / pixel.v_flux_s10 > ground.b_flux_s10 / pixel.b_flux_s10);

    let plain = StarlightOutputs::new(radiance(0.2), S10s::new(0.0), S10s::new(0.0));
    let ground = propagation.apply(plain, plain, Degrees::new(50.0));
    assert_eq!(ground.total_uncertainty, None);
    assert_eq!(ground.statistical_uncertainty, None);
}

#[test]
fn factors_are_shared_between_calls_for_the_same_atmosphere() {
    let first = PropagationTable::shared(atmosphere(701.0, 0.05)).unwrap();
    let again = PropagationTable::shared(atmosphere(701.0, 0.05)).unwrap();
    let other = PropagationTable::shared(atmosphere(702.0, 0.05)).unwrap();
    assert!(Arc::ptr_eq(&first, &again));
    assert!(!Arc::ptr_eq(&first, &other));
}

/// The generic plane-parallel solver shares neither the kernel nor the nodes.
/// It is flat, so the kernel uses the flat airmass here. The curved one of the
/// model gives about 1 % more light up to 60° from the zenith. The flat airmass
/// diverges at the horizon, which limits this rule to about 1e-4.
#[test]
fn rayleigh_scattering_matches_the_layered_solver() {
    use crate::transport::single::{
        single_scattering, AerosolPhase, IncidentSky, SkyCoverage, SolverSettings,
    };
    use crate::transport::RadianceOrigin;
    use crate::units::qtty::{Albedos, Meters, Quantity};
    use crate::units::radiometry::PhotonsPerSquareCentimeterNanosecondSteradianNanometer as Spectral;
    use siderust::atmosphere::{AtmosphericOptics, LayeredAtmosphere};
    use siderust::coordinates::spherical::direction::Horizontal;
    use siderust::optica::phase::HenyeyGreensteinPhaseFunction;

    struct Uniform;
    impl IncidentSky for Uniform {
        fn coverage(&self) -> SkyCoverage {
            SkyCoverage {
                identity: "uniform unit sky".into(),
                wavelengths: [360.0, 570.0].map(Nanometers::new),
                full_hemisphere: true,
                origin: RadianceOrigin::TopOfAtmosphere,
            }
        }
        fn radiance(&self, _: Nanometers, _: Horizontal) -> Result<Spectral> {
            Ok(Spectral::new(1.0))
        }
    }

    let phase =
        AerosolPhase::HenyeyGreenstein(HenyeyGreensteinPhaseFunction::try_new(0.0).unwrap());
    let planar = |zenith: f64| zenith.cos().recip();
    let zeniths = gauss_unit_interval(ZENITH_NODES).unwrap();
    let azimuths = gauss_unit_interval(AZIMUTH_NODES).unwrap();
    for wavelength in [380.0, 450.0, 560.0] {
        let line = Line::new(wavelength, 1.0, atmosphere(744.0, 0.0));
        let optics = AtmosphericOptics::from_extinction(
            Quantity::new(line.rayleigh / 1000.0),
            Quantity::new(0.0),
            Albedos::new(1.0),
            Quantity::new(0.0),
        )
        .unwrap();
        let layer = LayeredAtmosphere::try_new(
            &[Meters::new(2600.0), Meters::new(3600.0)],
            [360.0, 570.0].map(Nanometers::new),
            vec![optics],
        )
        .unwrap();
        for zenith in [0.0, 30.0, 60.0_f64] {
            let solved = single_scattering(
                &layer,
                &phase,
                &Uniform,
                line.wavelength,
                Horizontal::new(Degrees::new(90.0 - zenith), Degrees::new(0.0)),
                SolverSettings::default(),
            )
            .unwrap()
            .single
            .value();
            let ours =
                scattered_fraction(&[line], zenith.to_radians(), planar, &zeniths, &azimuths);
            assert!(
                (ours / solved - 1.0).abs() < 3e-4,
                "{wavelength} nm, z={zenith}: {ours} {solved}"
            );
        }
    }
}
