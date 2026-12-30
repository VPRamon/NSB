// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! A whole camera, from the models of the sky to the rate of each pixel.

use criterion::{criterion_group, criterion_main, Criterion, Throughput};
use nsb::units::{area::SquareMeters, length::Meters, length::Nanometers};
use nsb::{
    ComponentMask, HorizontalTarget, NsbEvaluator, NsbModelConfig, PointQuery, StarlightSpectrum,
    DEG,
};
use nsb_instrument::{Bandpass, Camera, IdealOptics, InstrumentEvaluator};
use siderust::catalogs::observatories::EL_PARANAL;
use std::hint::black_box;

/// The made-up telescope of the example `synthetic_telescope`, with a camera of 1801 pixels.
fn telescope() -> InstrumentEvaluator<IdealOptics> {
    let config =
        NsbModelConfig::generic_clear_sky().with_starlight_spectrum(StarlightSpectrum::SolarShape);
    let sky = NsbEvaluator::with_config(config).expect("evaluator");
    let camera = Camera::hexagonal(Meters::new(28.0), 24, Meters::new(0.05)).expect("camera");
    let optics = IdealOptics::new(SquareMeters::new(370.0)).expect("optics");
    let efficiency = [
        (300.0, 0.1),
        (380.0, 0.30),
        (450.0, 0.28),
        (550.0, 0.12),
        (650.0, 0.03),
    ];
    let bandpass = Bandpass::new(efficiency.map(|(w, e)| (Nanometers::new(w), e)));
    InstrumentEvaluator::new(sky, camera, optics, bandpass.expect("bandpass")).expect("telescope")
}

fn bench_camera(c: &mut Criterion) {
    let telescope = telescope();
    // The Moon is up.
    let time = tempoch::Time::<tempoch::UTC>::from_chrono(
        "2023-09-29T04:00:00Z".parse().expect("an RFC 3339 instant"),
    );
    let pointing = HorizontalTarget::new(70.0 * DEG, 180.0 * DEG);
    let mut group = c.benchmark_group("camera");
    group.sample_size(20);
    group.throughput(Throughput::Elements(
        telescope.camera().pixels().len() as u64
    ));
    for (name, components) in [
        ("smooth", ComponentMask::ALL - ComponentMask::STARLIGHT),
        ("starlight", ComponentMask::STARLIGHT),
        ("all", ComponentMask::ALL),
    ] {
        let query =
            PointQuery::new(EL_PARANAL.geodetic(), time, pointing).with_components(components);
        group.bench_function(name, |b| {
            b.iter(|| black_box(telescope.evaluate(black_box(&query)).expect("signal")));
        });
    }
    group.finish();
}

criterion_group!(benches, bench_camera);
criterion_main!(benches);
