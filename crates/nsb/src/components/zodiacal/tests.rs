// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Tests for the zodiacal-light module.

use super::extinction::ZodiacalExtinction;
use super::geometry::ZodiacalGeometry;
use super::leinert::{distance_factor, test_support::reference_lookup_s10, Leinert1998Grid};
use super::model::ZodiacalLight;
use super::output::ZodiacalOutputs;
use super::spectrum::{compute_band, compute_outputs};
use crate::components::sun::SunPosition;
use crate::error::{NsbError, Result};
use crate::evaluator::{Observer, Orientation, Sight, Target};
use crate::site::AtmosphericConditions;
use crate::units::angular::{Degrees, Radians};
use crate::units::radiometry::{S10s, S10s as S10};
use siderust::catalogs::observatories;
use siderust::qtty::{AstronomicalUnits, Nanometers, DEG};
use tempoch::{Time, JD, TT, UTC};

fn leinert1998() -> ZodiacalLight {
    ZodiacalLight::leinert1998().expect("model")
}

/// Zodiacal light toward a star, through the air of a site without its own profile.
fn toward(
    model: &ZodiacalLight,
    time: Time<UTC>,
    observer: Observer,
    target: Target,
) -> Result<ZodiacalOutputs> {
    let air = AtmosphericConditions::generic_clear_sky(observer);
    model.compute(sight(time, observer, target), sun_at(time), air)
}

fn sight(time: Time<UTC>, observer: Observer, target: Target) -> Sight {
    Orientation::at(observer, time.to::<TT>().to::<JD>()).sight(target.into())
}

#[derive(Debug, Clone)]
struct ZodiacalBrightnessGrid {
    beta_axis: Vec<Degrees>,
    delta_lambda_axis: Vec<Degrees>,
    s10_values: Vec<Vec<S10>>,
}

impl ZodiacalBrightnessGrid {
    fn new(
        beta_axis: Vec<Degrees>,
        delta_lambda_axis: Vec<Degrees>,
        s10_values: Vec<Vec<S10>>,
    ) -> Result<Self> {
        if beta_axis.len() < 2 || delta_lambda_axis.len() < 2 {
            return Err(NsbError::OutOfRange(
                "custom ZodiacalBrightnessGrid axes must have at least 2 points each".to_string(),
            ));
        }
        if !is_strictly_increasing(&beta_axis) {
            return Err(NsbError::OutOfRange(
                "beta_axis must be strictly increasing".to_string(),
            ));
        }
        if !is_strictly_increasing(&delta_lambda_axis) {
            return Err(NsbError::OutOfRange(
                "delta_lambda_axis must be strictly increasing".to_string(),
            ));
        }
        if *beta_axis.first().unwrap() < Degrees::new(0.0)
            || *beta_axis.last().unwrap() > Degrees::new(90.0)
        {
            return Err(NsbError::OutOfRange(
                "beta_axis values must be in [0, 90] degrees".to_string(),
            ));
        }
        if *delta_lambda_axis.first().unwrap() < Degrees::new(0.0)
            || *delta_lambda_axis.last().unwrap() > Degrees::new(180.0)
        {
            return Err(NsbError::OutOfRange(
                "delta_lambda_axis values must be in [0, 180] degrees".to_string(),
            ));
        }
        if s10_values.len() != beta_axis.len() {
            return Err(NsbError::OutOfRange(format!(
                "s10_values row count {} != beta_axis length {}",
                s10_values.len(),
                beta_axis.len()
            )));
        }
        for (i, row) in s10_values.iter().enumerate() {
            if row.len() != delta_lambda_axis.len() {
                return Err(NsbError::OutOfRange(format!(
                    "s10_values row {} has length {} != delta_lambda_axis length {}",
                    i,
                    row.len(),
                    delta_lambda_axis.len()
                )));
            }
            for &value in row {
                if !value.is_finite() || value < S10::new(0.0) {
                    return Err(NsbError::OutOfRange(format!(
                        "s10_values[{i}] contains non-finite or negative value: {}",
                        value.value()
                    )));
                }
            }
        }
        Ok(Self {
            beta_axis,
            delta_lambda_axis,
            s10_values,
        })
    }

    fn lookup_s10(&self, beta: Degrees, delta_lambda: Degrees) -> Result<S10> {
        let beta = beta.abs().min(Degrees::new(90.0));
        let delta_lambda = delta_lambda.abs().min(Degrees::new(180.0));
        let (ib0, ib1, tb) = bracket(&self.beta_axis, beta);
        let (il0, il1, tl) = bracket(&self.delta_lambda_axis, delta_lambda);
        Ok(bilinear(
            self.s10_values[ib0][il0],
            self.s10_values[ib0][il1],
            self.s10_values[ib1][il0],
            self.s10_values[ib1][il1],
            tb,
            tl,
        ))
    }
}

fn is_strictly_increasing(values: &[Degrees]) -> bool {
    values.windows(2).all(|window| window[1] > window[0])
}

fn bracket(axis: &[Degrees], value: Degrees) -> (usize, usize, f64) {
    let pos = axis.partition_point(|&x| x <= value);
    let i1 = pos.min(axis.len() - 1);
    let i0 = if i1 == 0 { 0 } else { i1 - 1 };
    let t = if axis[i1] > axis[i0] {
        (value - axis[i0]).value() / (axis[i1] - axis[i0]).value()
    } else {
        0.0
    };
    (i0, i1, t.clamp(0.0, 1.0))
}

fn bilinear(v00: S10, v01: S10, v10: S10, v11: S10, tx: f64, ty: f64) -> S10 {
    let r0 = v00 + (v10 - v00) * tx;
    let r1 = v01 + (v11 - v01) * tx;
    r0 + (r1 - r0) * ty
}

#[test]
fn leinert_grid2d_matches_plain_arithmetic() {
    for longitude in [0.5_f64, 1.0, 5.0, 10.0, 27.3, 90.0, 124.5, 175.0, 180.0] {
        for latitude in [0.0_f64, 0.5, 5.0, 10.0, 27.3, 45.0, 60.0, 89.5, 90.0] {
            let [beta, offset] = [latitude, longitude].map(f64::to_radians);
            let reference = reference_lookup_s10(beta, offset);
            let got =
                Leinert1998Grid::lookup_s10(Radians::new(beta), Radians::new(offset)).unwrap();
            let error = got.value() / reference - 1.0;
            assert!(error.abs() < 1.0e-12, "{latitude}, {longitude}: {error:e}");
        }
    }
}

#[test]
fn leinert_lookup_beta_at_90_degrees_succeeds() {
    let s10 = Leinert1998Grid::lookup_s10(
        Radians::new(90_f64.to_radians()),
        Radians::new(90_f64.to_radians()),
    )
    .expect("beta=90° should succeed");
    assert!(s10.value() > 0.0);
}

#[test]
fn leinert_lookup_rejects_non_finite_inputs() {
    assert!(Leinert1998Grid::lookup_s10(Radians::new(f64::NAN), Radians::new(1.0)).is_err());
    assert!(Leinert1998Grid::lookup_s10(Radians::new(0.5), Radians::new(f64::INFINITY)).is_err());
    assert!(
        Leinert1998Grid::lookup_s10(Radians::new(91_f64.to_radians()), Radians::new(1.0)).is_err()
    );
}

/// Noll 2012 Eqs. 1, 4 and 18–20 at the zenith, for a source of `i0` at 500 nm in units
/// of 1e-8 W m^-2 sr^-1 um^-1.
///
/// The molecular depth comes from the Bodhaine rational law, rather than from the
/// production atmospheric helper.
fn published_noll_transmission(i0: f64, wavelength: f64) -> f64 {
    let dex = i0.log10();
    let fr = if dex <= 2.244 {
        1.407 * dex - 2.692
    } else {
        0.527 * dex - 0.715
    };
    let fm = if dex <= 2.255 {
        1.309 * dex - 2.598
    } else {
        0.468 * dex - 0.702
    };
    let lam = wavelength / 1000.0;
    let l2 = lam * lam;
    let tr = 744.0 / 1013.25 * 0.0021520 * (1.0455996 - 341.29061 / l2 - 0.90230850 * l2)
        / (1.0 + 0.0027059889 / l2 - 85.968563 * l2);
    let k = if wavelength < 400.0 {
        0.05
    } else {
        0.013 * lam.powf(-1.38)
    };
    let tm = (10_f64.powf(0.4 * k)).ln();
    let x0 = (1.002432 + 0.148386 + 0.0096467) / (1.0 + 0.149864 + 0.0102963 + 0.000303978);
    (-(fr * tr + fm * tm) * x0).exp()
}

#[test]
fn noll2012_extinction_matches_published_equations() {
    // Reference intensity is always at 500 nm.
    for i0 in [100.0, 10_f64.powf(2.25), 10_f64.powf(2.5), 60.0] {
        for wave in [350.0, 500.0, 650.0] {
            let expected = published_noll_transmission(i0, wave);
            let input =
                crate::units::Quantity::<crate::units::WattPerSquareMeterSteradianMicrometer>::new(
                    i0 * 1e-8,
                )
                .to::<crate::units::unit::WattPerSquareMeterSteradianNanometer>();
            let transmission = |extinction: ZodiacalExtinction, zenith| {
                extinction
                    .transmission(
                        input,
                        Nanometers::new(wave),
                        Degrees::new(zenith),
                        AtmosphericConditions::paranal_average(),
                    )
                    .unwrap()
                    .value()
            };
            let actual = transmission(ZodiacalExtinction::Noll2012Approx, 0.0);
            assert!(
                (actual - expected).abs() < 1e-13,
                "I0={i0}, wavelength={wave}"
            );
            if i0 == 60.0 {
                assert!(actual > 1.0, "faint-field in-scattering");
            }
            if i0 == 100.0 {
                assert!(actual < 1.0, "positive extinction");
            }
            let inclined = transmission(ZodiacalExtinction::Noll2012Approx, 50.0);
            // Airmass must amplify either extinction or net in-scattering.
            assert!((inclined - 1.0).abs() > (actual - 1.0).abs());
            assert_eq!(transmission(ZodiacalExtinction::None, 50.0), 1.0);
        }
    }
}

/// Zodiacal light at the zenith, as seen from a distance to the Sun.
fn at_the_zenith(beta: f64, delta_lambda: f64, sun_distance: f64) -> ZodiacalGeometry {
    ZodiacalGeometry {
        beta: Radians::new(beta.to_radians()),
        delta_lambda: Radians::new(delta_lambda.to_radians()),
        sun_distance: AstronomicalUnits::new(sun_distance),
        zenith: Some(Degrees::new(0.0)),
    }
}

/// Integrated radiance, B and V diagnostics, and radiance from 400 to 500 nm.
fn outputs(geometry: &ZodiacalGeometry, extinction: ZodiacalExtinction) -> [f64; 4] {
    let solar = crate::spectra::solar::load().unwrap();
    let atmosphere = AtmosphericConditions::paranal_average();
    let out = compute_outputs(geometry, &solar, extinction, atmosphere).unwrap();
    let [lower, upper] = [400.0, 500.0].map(Nanometers::new);
    let band = compute_band(geometry, &solar, extinction, atmosphere, lower, upper).unwrap();
    [
        out.integrated.value(),
        out.b_flux_s10.value(),
        out.v_flux_s10.value(),
        band.value(),
    ]
}

#[test]
fn brightness_follows_the_distance_to_the_sun() {
    assert_eq!(distance_factor(AstronomicalUnits::new(1.0)), 1.0);
    // Perihelion and aphelion of the Earth.
    let near = distance_factor(AstronomicalUnits::new(0.983_29));
    let far = distance_factor(AstronomicalUnits::new(1.016_71));
    assert!((near - 1.0395).abs() < 1.0e-4, "{near}");
    assert!((far - 0.9626).abs() < 1.0e-4, "{far}");
    // Leinert et al. (1998), Sect. 8.7: about 8 % from July to January.
    assert!((near / far - 1.08).abs() < 0.001);
}

#[test]
fn distance_scales_every_output_once_without_atmosphere() {
    let unit = outputs(&at_the_zenith(18.8, 90.0, 1.0), ZodiacalExtinction::None);
    for distance in [0.9833, 1.0167] {
        let scaled = outputs(
            &at_the_zenith(18.8, 90.0, distance),
            ZodiacalExtinction::None,
        );
        for (scaled, unit) in scaled.into_iter().zip(unit) {
            let error = scaled / (unit * distance.powf(-2.3)) - 1.0;
            assert!(error.abs() < 1.0e-12, "{distance} au: {error}");
        }
    }
}

#[test]
fn noll_extinction_uses_the_brightness_at_the_distance_of_the_earth() {
    // 135 S10 at 1 au. The brightness of January is on the other branch of the Rayleigh fit.
    let (beta, delta_lambda) = (18.8_f64, 90.0_f64);
    let table = reference_lookup_s10(beta.to_radians(), delta_lambda.to_radians());
    let noll = |distance| {
        let geometry = at_the_zenith(beta, delta_lambda, distance);
        outputs(&geometry, ZodiacalExtinction::Noll2012Approx)
    };
    let source = |distance: f64| table * 1.28 * distance.powf(-2.3);
    assert!(source(1.0).log10() < 2.244 && source(0.9833).log10() > 2.244);
    let unit = noll(1.0);
    for distance in [0.9833, 1.0167] {
        let scaled = noll(distance);
        for (output, wavelength) in [(1, 445.0), (2, 551.0)] {
            let transmission = published_noll_transmission(source(distance), wavelength)
                / published_noll_transmission(source(1.0), wavelength);
            let ratio = scaled[output] / unit[output];
            let error = ratio / (distance.powf(-2.3) * transmission) - 1.0;
            assert!(
                error.abs() < 1.0e-9,
                "{distance} au, {wavelength} nm: {error}"
            );
            // Scaling the result at the ground would leave this factor out.
            assert!((transmission - 1.0).abs() > 1.0e-3);
        }
    }
}

#[test]
fn the_same_direction_from_the_sun_is_brighter_in_january_than_in_july() {
    let observer = observatories::EL_PARANAL.geodetic();
    let model = leinert1998().with_extinction(ZodiacalExtinction::None);
    // 120° ahead of the Sun and 40° south of the ecliptic, near local midnight.
    let radiance = |time: &str, sun_longitude: f64| {
        let time = parse_utc(time);
        let (l, b) = ((sun_longitude + 120.0).to_radians(), -40.0_f64.to_radians());
        let (sin, cos) = 23.439_291_1_f64.to_radians().sin_cos();
        let [x, y, z] = [b.cos() * l.cos(), b.cos() * l.sin(), b.sin()];
        let (y, z) = (y * cos - z * sin, y * sin + z * cos);
        let target = Target::new(
            y.atan2(x).to_degrees().rem_euclid(360.0) * DEG,
            z.asin().to_degrees() * DEG,
        );
        let all = toward(&model, time, observer, target).unwrap();
        let air = AtmosphericConditions::generic_clear_sky(observer);
        let whole = [300.0, 650.0].map(Nanometers::new);
        let band = model
            .compute_band(sight(time, observer, target), sun_at(time), air, whole)
            .unwrap();
        assert_eq!(all.integrated, band);
        all.integrated.value()
    };
    // Almanac longitudes, equinox of J2000.0, and distances: 0.98330 and 1.01664 au.
    let january = radiance("2026-01-03T04:00:00Z", 282.55);
    let july = radiance("2026-07-06T04:00:00Z", 103.79);
    let expected = (0.983_30_f64 / 1.016_64).powf(-2.3);
    assert!(
        (january / july / expected - 1.0).abs() < 2.0e-3,
        "{}",
        january / july
    );
}

#[test]
fn geometry_folds_delta_lambda_to_0_pi() {
    use super::geometry::test_support::compute_exoatmospheric;
    let time = parse_utc("2023-09-04T01:48:00Z");
    let target = sgr_a_star();

    let geom = compute_exoatmospheric(time, target).expect("geometry");
    assert!(geom.delta_lambda.value() >= 0.0);
    assert!(geom.delta_lambda.value() <= std::f64::consts::PI);
}

#[test]
fn geometry_known_case_is_stable() {
    use super::geometry::test_support::compute_exoatmospheric;
    let time = parse_utc("2023-09-04T01:48:00Z");
    let target = sgr_a_star();

    let geom = compute_exoatmospheric(time, target).expect("geometry");
    assert!(geom.beta.is_finite());
    assert!(geom.delta_lambda.is_finite());

    let beta_deg = geom.beta.value().to_degrees();
    assert!(beta_deg.abs() < 10.0);
    assert!(geom.delta_lambda.value() > 0.0);
}

#[test]
fn exoatmospheric_does_not_need_location() {
    let model = leinert1998();
    let time = parse_utc("2023-09-04T01:48:00Z");
    let target = sgr_a_star();

    let out = super::model::test_support::compute_exoatmospheric(&model, time, target)
        .expect("exoatmospheric compute");

    assert!(out.integrated.value() > 0.0);
    assert!(out.b_flux_s10.value() >= 0.0);
    assert!(out.v_flux_s10.value() >= 0.0);
}

#[test]
fn observed_extinction_reduces_or_preserves_flux() {
    let time = parse_utc("2023-09-04T01:48:00Z");
    let target = sgr_a_star();
    let observer = observatories::EL_PARANAL.geodetic();

    let [no_ext, with_ext] =
        [ZodiacalExtinction::None, ZodiacalExtinction::Noll2012Approx].map(|extinction| {
            let model = leinert1998().with_extinction(extinction);
            toward(&model, time, observer, target).expect("compute")
        });

    assert!(with_ext.integrated.value() <= no_ext.integrated.value() + 1e-30);
    assert!(with_ext.b_flux_s10.value() <= no_ext.b_flux_s10.value() + 1e-10);
    assert!(with_ext.v_flux_s10.value() <= no_ext.v_flux_s10.value() + 1e-10);
}

#[test]
fn below_horizon_observed_returns_zero() {
    let observer = observatories::EL_PARANAL.geodetic();
    let target = Target::new(0.0 * DEG, 89.0 * DEG);
    let time = parse_utc("2023-09-04T01:48:00Z");

    let out = toward(&leinert1998(), time, observer, target)
        .expect("below-horizon compute should not error");

    assert_eq!(out.integrated.value(), 0.0);
}

#[test]
fn b_and_v_diagnostics_follow_spectrally_resolved_solar_shape() {
    use crate::spectra::solar::SolarSpectrum;
    use siderust::optica::data::Provenance;
    use siderust::optica::grid::OutOfRange;
    use siderust::optica::spectrum::Interpolation;

    // Non-flat spectrum: B (~440 nm) is bright, V (~550 nm) is faint so the
    // band diagnostics cannot collapse to one nearest-sample value.
    let lam: Vec<f64> = (300..=650).map(|i| i as f64).collect();
    let flux: Vec<f64> = lam
        .iter()
        .map(|wavelength| if *wavelength < 500.0 { 2.0 } else { 0.25 })
        .collect();
    let solar = SolarSpectrum::from_raw(
        lam,
        flux,
        Interpolation::Linear,
        OutOfRange::ClampToEndpoints,
        Some(Provenance::computed("test-step")),
    )
    .expect("step spectrum");

    let geom = ZodiacalGeometry {
        beta: Radians::new(0.3),
        delta_lambda: Radians::new(1.5),
        sun_distance: AstronomicalUnits::new(1.0),
        zenith: Some(Degrees::new(30.0)),
    };

    let out = compute_outputs(
        &geom,
        &solar,
        ZodiacalExtinction::Noll2012Approx,
        AtmosphericConditions::paranal_average(),
    )
    .expect("compute outputs");

    assert!(out.b_flux_s10.value() > 0.0);
    assert!(out.v_flux_s10.value() > 0.0);
    assert!(out.b_flux_s10.value().is_finite() && out.v_flux_s10.value().is_finite());
    assert!(
        out.b_flux_s10.value() > 2.0 * out.v_flux_s10.value(),
        "B diagnostic must track the brighter blue continuum relative to V"
    );
}

#[test]
fn custom_brightness_grid_evaluates_finite_positive_radiance() {
    let grid = ZodiacalBrightnessGrid::new(
        vec![Degrees::new(0.0), Degrees::new(90.0)],
        vec![Degrees::new(0.0), Degrees::new(180.0)],
        vec![
            vec![S10s::new(100.0), S10s::new(50.0)],
            vec![S10s::new(63.0), S10s::new(63.0)],
        ],
    )
    .expect("custom grid");

    let time = parse_utc("2023-09-04T01:48:00Z");
    let observer = observatories::EL_PARANAL.geodetic();
    let target = sgr_a_star();
    let geom = super::geometry::compute_observed(sight(time, observer, target), sun_at(time))
        .expect("geometry");
    let s10_500 = grid
        .lookup_s10(
            geom.beta.abs().to::<crate::units::angular::Degree>(),
            geom.delta_lambda.to::<crate::units::angular::Degree>(),
        )
        .expect("custom brightness");
    let solar = crate::spectra::solar::load().expect("solar spectrum");
    let custom = super::spectrum::compute_outputs_with_s10(
        &geom,
        &solar,
        ZodiacalExtinction::Noll2012Approx,
        AtmosphericConditions::paranal_average(),
        s10_500,
    )
    .expect("custom grid compute");
    let leinert = toward(&leinert1998(), time, observer, target).expect("leinert compute");

    assert!(custom.integrated.value() > 0.0);
    assert!(custom.b_flux_s10.value() > 0.0);
    assert!(custom.v_flux_s10.value() > 0.0);
    assert_ne!(custom.integrated.value(), leinert.integrated.value());
}
#[test]
fn regression_known_case_sgr_a_star_paranal() {
    let model = leinert1998();
    let time = parse_utc("2023-09-04T01:48:00Z");
    let observer = observatories::EL_PARANAL.geodetic();
    let target = sgr_a_star();

    let out = toward(&model, time, observer, target).expect("regression compute");

    // The Earth is 1.0087 au from the Sun, so the source is 2.0 % fainter than at 1 au.
    let integrated = out.integrated.value();
    assert!(
        (integrated - 0.130_567_219_41).abs() <= 1.0e-10,
        "integrated={integrated:.17}"
    );
    assert!(
        (out.b_flux_s10.value() - 133.638_150_97).abs() <= 1.0e-7,
        "b={:.17}",
        out.b_flux_s10.value()
    );
    assert!(
        (out.v_flux_s10.value() - 148.730_767_2).abs() <= 1.0e-7,
        "v={:.17}",
        out.v_flux_s10.value()
    );
}

#[test]
fn zero_custom_zodiacal_source_remains_finite_with_effective_extinction() {
    let geom = ZodiacalGeometry {
        beta: Radians::new(0.3),
        delta_lambda: Radians::new(1.5),
        sun_distance: AstronomicalUnits::new(1.0),
        zenith: Some(Degrees::new(30.0)),
    };
    let solar = crate::spectra::solar::load().unwrap();
    let out = super::spectrum::compute_outputs_with_s10(
        &geom,
        &solar,
        ZodiacalExtinction::Noll2012Approx,
        AtmosphericConditions::paranal_average(),
        crate::units::radiometry::S10s::new(0.0),
    )
    .unwrap();
    assert_eq!(out.integrated.value(), 0.0);
    assert_eq!(out.b_flux_s10.value(), 0.0);
    assert_eq!(out.v_flux_s10.value(), 0.0);
}

fn sgr_a_star() -> Target {
    Target::new(266.41683 * DEG, -29.00781 * DEG)
}

fn sun_at(time: Time<UTC>) -> SunPosition {
    SunPosition::at(time.to::<TT>().to::<JD>())
}

fn parse_utc(s: &str) -> Time<UTC> {
    use chrono::{DateTime, Utc};
    let dt = DateTime::parse_from_rfc3339(s)
        .expect("parse UTC")
        .with_timezone(&Utc);
    Time::<UTC>::from_chrono(dt)
}
