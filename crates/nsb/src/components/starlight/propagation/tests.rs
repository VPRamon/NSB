// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
use super::super::harmonics::test_support::{uniform, value, varied};
use super::super::harmonics::Tilt;
use super::super::whole_sky::zenith_from_pole;
use super::super::{Starlight, StarlightPlace};
use super::*;
use crate::evaluator::Orientation;
use siderust::atmosphere::MieParams;
use siderust::qtty::{Hectopascals, Kilometers, OpticalDepths};
use tempoch::{JD, TT};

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

/// What reaches the ground from a uniform unit sky.
fn towards(starlight: &GroundStarlight, altitude: f64) -> StarlightPropagation {
    let direction = HorizontalTarget::new(Degrees::new(altitude), Degrees::new(77.0));
    starlight.towards(direction).unwrap()
}

fn band(propagation: &PropagationTable, altitude: f64) -> StarlightPropagation {
    towards(&propagation.whole_band(uniform(1.0)), altitude)
}

fn sub_band(
    propagation: &PropagationTable,
    altitude: f64,
    lower: f64,
    upper: f64,
) -> StarlightPropagation {
    let limits = [lower, upper].map(Nanometers::new);
    towards(
        &propagation.sub_band(uniform(1.0), limits).unwrap(),
        altitude,
    )
}

/// The fixture comes from `scripts/generate-starlight-propagation-reference.py`,
/// which shares no code and no quadrature nodes with this module.
fn reference() -> serde_json::Value {
    serde_json::from_str(include_str!(
        "../../../../tests/data/starlight-propagation-reference.json"
    ))
    .unwrap()
}

#[test]
fn factors_match_the_independent_quadrature() {
    let reference = reference();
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
            let error = actual.direct.value() - expected("direct");
            assert!(error.abs() < 1e-6, "{context}");
            let error = actual.scattered.value() / expected("scattered") - 1.0;
            assert!(error.abs() < 1e-3, "{context}");
            for (limits, expected) in reference["sub_bands_nm"]
                .as_array()
                .unwrap()
                .iter()
                .zip(point["sub_bands"].as_array().unwrap())
            {
                let [lower, upper] = [0, 1].map(|i| limits[i].as_f64().unwrap());
                let [direct, scattered] = [0, 1].map(|i| expected[i].as_f64().unwrap());
                let actual = sub_band(&propagation, 90.0 - zenith, lower, upper);
                let context = format!("{context} {limits}: {actual:?} {expected}");
                assert!((actual.direct.value() - direct).abs() < 1e-5, "{context}");
                let error = (actual.scattered.value() - scattered).abs();
                assert!(error < 2e-3 * scattered + 1e-6, "{context}");
            }
        }
    }
}

#[test]
fn sub_bands_of_any_partition_add_up_to_the_band() {
    let propagation = PropagationTable::new(atmosphere(744.0, 0.05)).unwrap();
    let edges = [300.0, 300.001, 317.3, 360.0, 450.25, 451.0, 649.9, 650.0];
    for altitude in [-3.0, 0.0, 2.0, 30.0, 90.0] {
        let numbers = |air: StarlightPropagation| [air.direct.value(), air.scattered.value()];
        let whole = numbers(band(&propagation, altitude));
        let full = numbers(sub_band(&propagation, altitude, 300.0, 650.0));
        let mut sum = [0.0; 2];
        for pair in edges.windows(2) {
            let part = numbers(sub_band(&propagation, altitude, pair[0], pair[1]));
            assert!(part[0] >= 0.0, "{pair:?}");
            assert_eq!(part[1] > 0.0, altitude > 0.0, "{pair:?}");
            sum = [sum[0] + part[0], sum[1] + part[1]];
        }
        for actual in [sum, full] {
            for (actual, expected) in actual.into_iter().zip(whole) {
                // Near the horizon some direct ultraviolet factors are cut at zero.
                let tolerance = if altitude < 10.0 { 1e-6 } else { 1e-13 };
                let error = (actual - expected).abs();
                assert!(error < tolerance, "{altitude}: {actual} {expected}");
            }
        }
    }
}

/// Fine midpoint sum over the tabulated solar spectrum, without Gauss nodes.
#[test]
fn source_fractions_follow_the_solar_photon_spectrum() {
    let sun = bundled_solar_spectrum();
    let photons = |low: f64, high: f64| -> f64 {
        let table = sun.xs_raw().windows(2).zip(sun.ys_raw().windows(2));
        table
            .filter(|(x, _)| x[0] >= low && x[1] <= high)
            .map(|(x, y)| 0.5 * (x[1] - x[0]) * (x[0] * y[0] + x[1] * y[1]))
            .sum()
    };
    for (low, high) in [
        (300.0, 650.0),
        (300.0, 350.0),
        (400.0, 401.0),
        (500.0, 650.0),
    ] {
        let expected = photons(low, high) / photons(300.0, 650.0);
        let actual = source_fraction(Nanometers::new(low), Nanometers::new(high)).unwrap();
        assert!(
            (actual / expected - 1.0).abs() < 1e-5,
            "{low}-{high}: {actual} {expected}"
        );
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
    for altitude in [90.0, 50.0, 10.0] {
        let view = channel.view(HorizontalTarget::new(
            Degrees::new(altitude),
            Degrees::new(0.0),
        ));
        assert_eq!((view.direct, view.scattered(&uniform(1.0))), (1.0, 0.0));
    }
}

#[test]
fn light_is_lost_towards_the_horizon_and_never_created() {
    for (pressure, aerosol) in [(600.0, 0.0), (744.0, 0.05), (1013.25, 0.4)] {
        let propagation = PropagationTable::new(atmosphere(pressure, aerosol)).unwrap();
        let mut previous = 1.0;
        for step in 0..=890 {
            let air = band(&propagation, 90.0 - f64::from(step) / 10.0);
            let (direct, scattered) = (air.direct.value(), air.scattered.value());
            assert!(direct < previous, "{step}: {air:?}");
            assert!(scattered > 0.0, "{step}: {air:?}");
            assert!(direct + scattered < 1.0, "{step}: {air:?}");
            previous = direct;
        }
    }
}

/// A fit that oscillates would leave spurious extrema for the window search.
#[test]
fn fitted_scattering_follows_the_integral_between_nodes() {
    let propagation = PropagationTable::new(atmosphere(744.0, 0.05)).unwrap();
    // Finer than the rules of the table, whose own error counts too.
    let zeniths = gauss_unit_interval(2 * ZENITH_NODES).unwrap();
    let azimuths = gauss_unit_interval(2 * AZIMUTH_NODES).unwrap();
    let lines = &propagation.band.lines;
    for step in 0..=45 {
        let zenith = f64::from(2 * step).min(89.9);
        let direction = HorizontalTarget::new(Degrees::new(90.0 - zenith), Degrees::new(0.0));
        let fitted = propagation.band.view(direction).kernel;
        let exact = scattering_kernel(lines, zenith.to_radians(), airmass_at, &zeniths, &azimuths);
        for (fitted, exact_term) in fitted.into_iter().zip(exact) {
            let error = (fitted - exact_term).abs() / exact[0];
            assert!(error < 3e-4, "{zenith}: {fitted} {exact_term}");
        }
    }
}

#[test]
fn nothing_arrives_from_the_horizon_or_below() {
    let propagation = PropagationTable::new(atmosphere(744.0, 0.05)).unwrap();
    for altitude in [0.0, -1e-9, -30.0] {
        let air = band(&propagation, altitude);
        assert_eq!((air.direct.value(), air.scattered.value()), (0.0, 0.0));
    }
}

#[test]
fn uncertainties_keep_a_valid_triplet_and_absent_values_stay_absent() {
    let propagation = PropagationTable::new(atmosphere(744.0, 0.05)).unwrap();
    let radiance = BandPhotonRadiance::new;
    let output = |numbers: [f64; 3]| {
        StarlightOutputs::new(
            radiance(numbers[0]),
            S10s::new(numbers[1]),
            S10s::new(numbers[2]),
        )
    };
    let direction = HorizontalTarget::new(Degrees::new(50.0), Degrees::new(300.0));
    let paranal = siderust::catalogs::observatories::EL_PARANAL.geodetic();
    let orientation = Orientation::at(paranal, siderust::JulianDate::new(2_461_205.68));
    let tilt = Tilt::new(zenith_from_pole(paranal));
    let horizon = Horizon::new(&tilt, &orientation);
    let ground = |pixel, mean: StarlightOutputs| {
        let parts = mean.linear_parts().map(uniform);
        propagation.apply(pixel, &WholeSky { mean, parts }, &horizon, direction)
    };
    let pixel = output([0.2, 40.0, 60.0]);
    let mean = output([0.1, 20.0, 30.0]);
    let result = ground(
        pixel.with_uncertainties(radiance(0.02), radiance(0.03), radiance(0.04)),
        mean.with_uncertainties(radiance(0.01), radiance(0.02), radiance(0.03)),
    );
    assert!(result.is_finite_non_negative());
    let air = band(&propagation, 50.0);
    let (direct, scattered) = (air.direct.value(), air.scattered.value());
    let statistical = (direct * 0.02).hypot(scattered * 0.01);
    let systematic = direct * 0.03 + scattered * 0.02;
    // The totals exceed what the two parts explain, and the excess is kept.
    let rest = |total: f64, statistical: f64| (total.powi(2) - statistical.powi(2)).sqrt();
    let shared = direct * rest(0.04, 0.02) + scattered * rest(0.03, 0.01);
    for (actual, expected) in [
        (result.statistical_uncertainty, statistical),
        (result.systematic_uncertainty, systematic),
        (result.total_uncertainty, statistical.hypot(shared)),
    ] {
        let actual = actual.unwrap().value();
        assert!((actual - expected).abs() < 1e-15, "{actual} {expected}");
    }
    // Redder light crosses the air more easily.
    assert!(result.v_flux_s10 / pixel.v_flux_s10 > result.b_flux_s10 / pixel.b_flux_s10);

    let only_statistical = |mut output: StarlightOutputs| {
        output.statistical_uncertainty = Some(radiance(0.01));
        output
    };
    let result = ground(only_statistical(pixel), only_statistical(mean));
    let expected = (direct * 0.01).hypot(scattered * 0.01);
    let actual = result.statistical_uncertainty.unwrap().value();
    assert!((actual - expected).abs() < 1e-15, "{actual} {expected}");
    assert_eq!(result.systematic_uncertainty, None);
    assert_eq!(result.total_uncertainty, None);
    assert_eq!(ground(pixel, mean).statistical_uncertainty, None);
}

/// The reference adds up every pixel of the map, with its own rotations.
#[test]
fn light_of_the_real_sky_matches_the_sum_over_every_pixel() {
    let Ok(model) = Starlight::bundled_production_model() else {
        return;
    };
    let reference = reference();
    let case = &reference["cases"][0];
    let number = |value: &serde_json::Value| value.as_f64().unwrap();
    let air = atmosphere(
        number(&case["pressure_hpa"]),
        number(&case["aerosol_tau_550"]),
    );
    let mut squares = Vec::new();
    for sky in reference["real_sky"].as_array().unwrap() {
        let observer = crate::evaluator::Observer::new_raw(
            Degrees::new(number(&sky["longitude_deg"])),
            Degrees::new(number(&sky["latitude_deg"])),
            siderust::qtty::Meters::new(2200.0),
        );
        let time = tempoch::Time::<tempoch::UTC>::from_chrono(
            sky["utc"].as_str().unwrap().parse().unwrap(),
        );
        let orientation = Orientation::at(observer, time.to::<TT>().to::<JD>());
        let place = StarlightPlace::new(observer, air).unwrap();
        let starlight = model.propagation(&place, &orientation);
        for view in sky["views"].as_array().unwrap() {
            let [altitude, azimuth, expected] = [0, 1, 2].map(|i| number(&view[i]));
            let direction = HorizontalTarget::new(Degrees::new(altitude), Degrees::new(azimuth));
            let actual = starlight.towards(direction).unwrap().scattered.value();
            let error = actual / expected - 1.0;
            squares.push(error * error);
        }
    }
    let rms = (squares.iter().sum::<f64>() / squares.len() as f64).sqrt();
    let largest = squares.iter().copied().fold(0.0, f64::max).sqrt();
    assert!(
        squares.len() == 102 && rms < 0.003 && largest < 0.01,
        "{rms} {largest}"
    );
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

    struct Sky(Harmonics);
    impl IncidentSky for Sky {
        fn coverage(&self) -> SkyCoverage {
            SkyCoverage {
                identity: "sum of harmonics".into(),
                wavelengths: [360.0, 570.0].map(Nanometers::new),
                full_hemisphere: true,
                origin: RadianceOrigin::TopOfAtmosphere,
            }
        }
        fn radiance(&self, _: Nanometers, from: Horizontal) -> Result<Spectral> {
            let [altitude, azimuth] = [from.alt(), from.az()].map(|a| a.value().to_radians());
            let (z, radius) = altitude.sin_cos();
            let (sine, cosine) = (PI - azimuth).sin_cos();
            Ok(Spectral::new(value(
                &self.0,
                [radius * cosine, radius * sine, z],
            )))
        }
    }

    let phase =
        AerosolPhase::HenyeyGreenstein(HenyeyGreensteinPhaseFunction::try_new(0.0).unwrap());
    let planar = |zenith: f64| zenith.cos().recip();
    // Every harmonic, over enough even light to have no negative radiance.
    let mut uneven = uniform(1.0);
    for (sum, extra) in uneven.0.iter_mut().zip(varied().0) {
        *sum = [sum[0] + 0.02 * extra[0], sum[1] + 0.02 * extra[1]];
    }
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
            let azimuth = 200.0_f64;
            let view = View {
                direct: 0.0,
                kernel: scattering_kernel(
                    &[line],
                    zenith.to_radians(),
                    planar,
                    &zeniths,
                    &azimuths,
                ),
                turns: turns(PI - azimuth.to_radians()),
            };
            for sky in [uniform(1.0), uneven.clone()].map(Sky) {
                let solved = single_scattering(
                    &layer,
                    &phase,
                    &sky,
                    line.wavelength,
                    Horizontal::new(Degrees::new(90.0 - zenith), Degrees::new(azimuth)),
                    SolverSettings::default(),
                )
                .unwrap()
                .single
                .value();
                let ours = view.scattered(&sky.0);
                assert!(
                    (ours / solved - 1.0).abs() < 3e-4,
                    "{wavelength} nm, z={zenith}: {ours} {solved}"
                );
            }
        }
    }
}
