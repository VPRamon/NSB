// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Public contract of the twilight component: opt-in, additive, and never silent.

use chrono::{DateTime, Duration, Utc};
use nsb::units::length::Nanometers;
use nsb::{
    ComponentCalibrationStatus, ComponentMask, HorizontalTarget, NsbError, NsbEvaluator,
    NsbModelConfig, PointQuery, SiteProfile, DEG,
};
use siderust::bodies::Sun;
use siderust::catalogs::observatories::EL_PARANAL;
use siderust::event::altitude::AltitudeProvider;
use siderust::qtty::Degree;
use tempoch::{Time, MJD, TT, UTC};

const SKY: ComponentMask = ComponentMask::ALL.union(ComponentMask::TWILIGHT);

/// Paranal in the evening of 14 April 2026, without the Moon: minutes after 23:00 UTC.
fn evening(minutes: i64, components: ComponentMask) -> PointQuery {
    let start: DateTime<Utc> = "2026-04-14T23:00:00Z".parse().unwrap();
    PointQuery::new(
        EL_PARANAL.geodetic(),
        Time::<UTC>::from_chrono(start + Duration::minutes(minutes)),
        HorizontalTarget::new(70.0 * DEG, 200.0 * DEG),
    )
    .with_components(components)
}

/// Altitude of the Sun in degrees.
fn sun(query: &PointQuery) -> f64 {
    let instant = query.time.to::<TT>().to::<MJD>();
    let altitude = Sun.altitude_at(&query.observer, instant);
    altitude.to::<Degree>().value()
}

#[test]
fn defaults_leave_twilight_out() {
    assert!(!ComponentMask::ALL.contains(ComponentMask::TWILIGHT));
    // By day the default sky keeps its value, which is not that of the real sky.
    let evaluator = NsbEvaluator::new().unwrap();
    let day = evaluator.evaluate(&evening(-240, ComponentMask::DEFAULT));
    assert!(day.unwrap().integrated.value() < 0.5);
}

#[test]
fn twilight_is_one_more_component() {
    let evaluator = NsbEvaluator::new().unwrap();
    let query = evening(15, SKY);
    assert!((-14.0..-11.0).contains(&sun(&query)), "{}", sun(&query));
    let sky = evaluator.evaluate(&query).unwrap();
    let rest = evaluator.evaluate(&evening(15, ComponentMask::ALL));
    let twilight = sky.components.last().unwrap();
    assert_eq!(twilight.name, "twilight");
    let sum = rest.unwrap().integrated + twilight.integrated;
    assert!((sum.value() / sky.integrated.value() - 1.0).abs() < 1.0e-12);
    assert!(twilight.integrated.value() > 0.3 && twilight.b_flux_s10 > twilight.v_flux_s10);
    assert_eq!(twilight.relative_uncertainty, Some(0.3));

    let metadata = &twilight.metadata;
    assert_eq!(metadata.status, ComponentCalibrationStatus::Experimental);
    assert!(metadata.provenance.contains("patat-2006-yoachim-2016"));
    assert!(metadata.provenance.contains("here 740 hPa"));
    let described = evaluator.describe_components(query.observer, SKY).unwrap();
    let described = described.last().unwrap();
    assert_eq!(
        (described.name, &described.metadata),
        ("twilight", metadata)
    );

    let query = evening(15, ComponentMask::TWILIGHT);
    let edges = [300.0, 400.0, 500.0, 650.0].map(Nanometers::new);
    let bands = edges.windows(2).map(|edge| {
        let band = evaluator.integrate_band(&query, edge[0], edge[1]);
        band.unwrap().value()
    });
    assert!((bands.sum::<f64>() / twilight.integrated.value() - 1.0).abs() < 1.0e-12);
}

#[test]
fn night_comes_without_a_step() {
    let evaluator = NsbEvaluator::new().unwrap();
    // Without the stars, which move behind a fixed direction.
    let smooth = SKY - ComponentMask::STARLIGHT;
    let mut before = f64::INFINITY;
    let mut seen = (0.0_f64, f64::NEG_INFINITY);
    for minutes in 14..62 {
        let query = evening(minutes, smooth);
        let sky = evaluator.evaluate(&query).unwrap().integrated.value();
        let ratio = before / sky;
        // The twilight fades by a fifth in a minute. At −18° only 3 % of the sky is left.
        assert!(
            ratio.is_infinite() || (0.99..1.25).contains(&ratio),
            "{ratio}"
        );
        before = sky;
        seen = (seen.0.min(sun(&query)), seen.1.max(sun(&query)));
    }
    assert!(seen.0 < -21.0 && seen.1 > -12.0, "{seen:?}");
}

#[test]
fn a_brighter_sky_than_the_model_is_an_error() {
    let evaluator = NsbEvaluator::new().unwrap();
    let blue = [400.0, 500.0].map(Nanometers::new);
    let mut low = evening(20, ComponentMask::TWILIGHT);
    low.target = HorizontalTarget::new(20.0 * DEG, 200.0 * DEG).into();
    for query in [
        evening(0, ComponentMask::TWILIGHT),
        evening(-300, ComponentMask::TWILIGHT),
        low,
    ] {
        let point = evaluator.evaluate(&query);
        assert!(matches!(point, Err(NsbError::OutOfRange(_))));
        let band = evaluator.integrate_band(&query, blue[0], blue[1]);
        assert!(matches!(band, Err(NsbError::OutOfRange(_))));
    }
}

#[test]
fn the_site_changes_the_twilight_through_its_pressure() {
    let profile = |hpa: f64| {
        let text = format!(
            "schema_version = 1\nname = \"test\"\nprovenance = \"Test values.\"\n\
             surface_pressure_hpa = {hpa:.1}\n[aerosol]\noptical_depth = 0.1\n\
             wavelength_nm = 500.0\nangstrom_exponent = 1.0\n"
        );
        let site = SiteProfile::from_toml(&text).unwrap();
        let config = NsbModelConfig::generic_clear_sky().with_site_profile(site);
        let evaluator = NsbEvaluator::with_config(config).unwrap();
        let query = evening(20, ComponentMask::TWILIGHT);
        evaluator.evaluate(&query).unwrap().integrated.value()
    };
    assert!((profile(900.0) / profile(600.0) - 1.5).abs() < 1.0e-9);
}
