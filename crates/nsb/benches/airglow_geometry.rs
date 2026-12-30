// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Criterion benchmarks for end-to-end Airglow evaluation.

use chrono::{DateTime, Utc};
use criterion::{criterion_group, criterion_main, Criterion, Throughput};
use nsb::components::airglow::{
    AirglowGeometryModel, AirglowWavelengthApplicability, ValidatedZenithDomain,
    VerticalEmissionProfile, VerticalEmissionProfileDefinition,
};
use nsb::{
    AirglowModel, ComponentMask, HorizontalTarget, NsbEvaluator, NsbModelConfig, PointQuery,
    Target, DEG,
};
use siderust::catalogs::observatories;
use siderust::coordinates::centers::Geodetic;
use siderust::coordinates::frames::ECEF;
use siderust::qtty::{Degrees, Kilometers, Nanometers};
use tempoch::{Time, UTC};

fn profile() -> VerticalEmissionProfile {
    VerticalEmissionProfile::new(
        VerticalEmissionProfileDefinition::new(
            "benchmark-synthetic-broad",
            [70.0, 78.0, 86.0, 94.0, 103.0, 115.0]
                .into_iter()
                .map(Kilometers::new)
                .collect(),
            vec![0.0, 0.25, 0.8, 1.0, 0.4, 0.0],
            AirglowWavelengthApplicability::new(
                Nanometers::new(300.0),
                Nanometers::new(650.0),
                "synthetic-300-650-nm",
            ),
            ValidatedZenithDomain::new(Degrees::new(0.0), Degrees::new(90.0)),
        )
        .with_assumptions("synthetic benchmark shape; not observational data")
        .with_provenance("NSB Airglow geometry benchmark")
        .with_license("CC0-1.0 synthetic fixture"),
    )
    .expect("static benchmark profile")
}

fn time() -> Time<UTC> {
    Time::<UTC>::from_chrono(
        DateTime::parse_from_rfc3339("2023-09-04T01:48:00Z")
            .unwrap()
            .with_timezone(&Utc),
    )
}

/// The Galactic centre, 61° above the horizon at that time.
fn target() -> Target {
    Target::new(266.41683 * DEG, -29.00781 * DEG)
}

fn bench_airglow_evaluation(c: &mut Criterion) {
    let observer: Geodetic<ECEF> = observatories::EL_PARANAL.geodetic();
    // Compare geometry at fixed continuum physics; Oxygen requires standard geometry.
    let continuum =
        NsbModelConfig::generic_clear_sky().with_airglow_model(AirglowModel::ParanalPalaceV1);
    let van = NsbEvaluator::with_config(continuum.clone()).unwrap();
    let vertical = NsbEvaluator::with_config(
        continuum.with_airglow_geometry(AirglowGeometryModel::VerticalProfile(profile())),
    )
    .unwrap();
    let query =
        || PointQuery::new(observer, time(), target()).with_components(ComponentMask::AIRGLOW);

    let mut group = c.benchmark_group("airglow_evaluation");
    group.bench_function("default_van_rhijn", |b| {
        b.iter(|| van.evaluate(&query()).unwrap())
    });
    group.bench_function("vertical_profile", |b| {
        b.iter(|| vertical.evaluate(&query()).unwrap())
    });
    group.finish();
}

/// Compare a single sub-band across many directions at one site and instant.
fn bench_airglow_sub_band(c: &mut Criterion) {
    let observer = observatories::EL_PARANAL.geodetic();
    let time = time();
    let components = ComponentMask::AIRGLOW;
    let evaluator = NsbEvaluator::with_config(
        NsbModelConfig::generic_clear_sky().with_airglow_model(AirglowModel::ParanalPalaceV1),
    )
    .unwrap();
    let sky = evaluator.sky(observer, time, components).unwrap();
    let [lower, upper] = [400.0, 450.0].map(Nanometers::new);
    let directions: Vec<_> = (0..100)
        .map(f64::from)
        .map(|i| HorizontalTarget::new((31.0 + 0.58 * i) * DEG, 137.5 * i * DEG))
        .collect();
    let queries: Vec<_> = directions
        .iter()
        .map(|&direction| PointQuery::new(observer, time, direction).with_components(components))
        .collect();

    let mut group = c.benchmark_group("airglow_sub_band");
    group.throughput(Throughput::Elements(directions.len() as u64));
    group.bench_function("point_queries", |b| {
        b.iter(|| {
            for query in &queries {
                std::hint::black_box(evaluator.integrate_band(query, lower, upper).unwrap());
            }
        })
    });
    group.bench_function("prepared_sky", |b| {
        b.iter(|| {
            for &direction in &directions {
                std::hint::black_box(sky.integrate_band(direction, lower, upper).unwrap());
            }
        })
    });
    group.finish();
}

criterion_group!(benches, bench_airglow_evaluation, bench_airglow_sub_band);
criterion_main!(benches);
