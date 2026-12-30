// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Ground radiance of every component in parts of the 300–650 nm band.

mod common;

use chrono::{DateTime, Utc};
use common::starlight_test_provenance;
use nsb::components::starlight::StarlightMap;
use nsb::units::length::Nanometers;
use nsb::{
    ComponentMask, HorizontalTarget, NsbError, NsbEvaluator, NsbModelConfig, PointQuery,
    StarlightExtinction, StarlightProduct, StarlightSpectrum, DEG,
};
use siderust::catalogs::observatories::EL_PARANAL;

fn config() -> NsbModelConfig {
    let map = StarlightMap::from_csv_str(
        include_str!("data/starlight_fixture_map.csv"),
        starlight_test_provenance(),
    )
    .unwrap();
    NsbModelConfig::generic_clear_sky()
        .with_starlight_product(StarlightProduct::with_experimental_map(map))
}

fn assumed(extinction: StarlightExtinction) -> NsbEvaluator {
    let config = config()
        .with_starlight_extinction(extinction)
        .with_starlight_spectrum(StarlightSpectrum::SolarShape);
    NsbEvaluator::with_config(config).unwrap()
}

/// The full Moon is above the horizon of Paranal.
fn moonlit_query(alt: f64) -> PointQuery {
    let time = "2023-09-29T03:00:00Z".parse::<DateTime<Utc>>().unwrap();
    let time = tempoch::Time::<tempoch::UTC>::from_chrono(time);
    let target = HorizontalTarget::new(alt * DEG, 200.0 * DEG);
    PointQuery::new(EL_PARANAL.geodetic(), time, target)
}

const BOTH: [StarlightExtinction; 2] = [
    StarlightExtinction::None,
    StarlightExtinction::SolarShapeFirstOrder,
];

#[test]
fn sub_bands_of_all_components_add_up_to_the_evaluation() {
    let all = ComponentMask::ZODIACAL
        | ComponentMask::STARLIGHT
        | ComponentMask::AIRGLOW
        | ComponentMask::MOON;
    let query = moonlit_query(55.0).with_components(all);
    let edges = [300.0, 311.7, 360.0, 420.0, 450.25, 570.0, 650.0].map(Nanometers::new);
    for evaluator in BOTH.map(assumed) {
        let band = |lower, upper| {
            evaluator
                .integrate_band_components(&query, lower, upper)
                .unwrap()
        };
        let whole = evaluator.evaluate(&query).unwrap();
        let full = band(edges[0], edges[6]);
        let parts: Vec<_> = edges.windows(2).map(|e| band(e[0], e[1])).collect();
        assert_eq!(whole.components.len(), 4);
        for (i, expected) in whole.components.iter().enumerate() {
            assert_eq!(full.components[i].name, expected.name);
            assert!(expected.integrated.value() > 0.0, "{}", expected.name);
            let sum: f64 = parts
                .iter()
                .map(|part| part.components[i].integrated.value())
                .sum();
            for actual in [sum, full.components[i].integrated.value()] {
                let error = actual / expected.integrated.value() - 1.0;
                assert!(error.abs() < 1e-12, "{} {error}", expected.name);
            }
        }
        let error = full.integrated / whole.integrated - 1.0;
        assert!(error.abs() < 1e-12, "{error}");
    }
}

#[test]
fn starlight_sub_bands_need_an_accepted_spectrum_and_name_it() {
    let query = moonlit_query(55.0).with_components(ComponentMask::STARLIGHT);
    let (lower, upper) = (Nanometers::new(400.0), Nanometers::new(500.0));
    let site = query.observer;
    assert_eq!(config().starlight_spectrum(), StarlightSpectrum::Unknown);
    let strict = NsbEvaluator::with_config(config()).unwrap();
    let factors = |evaluator: &NsbEvaluator, lower, upper| {
        evaluator.starlight_band_propagation(site, query.time, lower, upper)
    };
    for result in [
        strict.integrate_band(&query, lower, upper).map(|_| ()),
        factors(&strict, lower, upper).map(|_| ()),
    ] {
        assert!(matches!(result, Err(NsbError::Unsupported(m)) if m.contains("spectrum")));
    }
    let open = assumed(StarlightExtinction::SolarShapeFirstOrder);
    // The assumption is about sub-bands and must not move the total.
    assert_eq!(
        open.evaluate(&query).unwrap().integrated,
        strict.evaluate(&query).unwrap().integrated
    );
    let result = open
        .integrate_band_components(&query, lower, upper)
        .unwrap();
    let provenance = &result.components[0].metadata.provenance;
    assert!(provenance.contains("assumed sub-band spectrum solar-shape"));
    assert!(factors(&open, upper, lower).is_err());
}

#[test]
fn band_factors_reproduce_the_starlight_of_a_sub_band() {
    let query = moonlit_query(40.0).with_components(ComponentMask::STARLIGHT);
    let (lower, upper) = (Nanometers::new(330.0), Nanometers::new(410.0));
    let above = assumed(StarlightExtinction::None).evaluate(&query).unwrap();
    for evaluator in BOTH.map(assumed) {
        let air = evaluator
            .starlight_band_propagation(query.observer, query.time, lower, upper)
            .unwrap();
        let air = air
            .towards(HorizontalTarget::new(40.0 * DEG, 200.0 * DEG))
            .unwrap();
        let expected = above.integrated * air.direct.value() + air.scattered;
        let actual = evaluator.integrate_band(&query, lower, upper).unwrap();
        // Aberration moves the evaluated altitude by up to 20 arcseconds.
        assert!((actual / expected - 1.0).abs() < 1e-3);
    }
}
