// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Typical calls whose instructions `scripts/count-instructions.py` counts.
//!
//! A time changes from one run to the next, and the number of instructions does not, so
//! continuous integration can compare it with a reviewed one. The argument is the name
//! of a call, and only what runs inside [`counted`] counts.

use nsb::units::length::Nanometers;
use nsb::units::radiometry::PhotonsPerSquareCentimeterNanosecondSteradian as Radiance;
use nsb::{
    ComponentMask, HorizontalTarget, NsbEvaluator, NsbModelConfig, PointQuery, StarlightSpectrum,
    Target, ThresholdQuery, DEG,
};
use siderust::catalogs::observatories::EL_PARANAL;
use std::hint::black_box;
use tempoch::{Period, Time, UTC};

const CALLS: [&str; 6] = [
    "load",
    "first-evaluation",
    "evaluation",
    "map",
    "bands",
    "search",
];

#[inline(never)]
fn counted<T>(call: impl FnOnce() -> T) {
    black_box(call());
}

/// Counts a call that finds the tables of a previous one.
fn repeated<T>(call: impl Fn() -> T) {
    black_box(call());
    counted(call);
}

fn utc(text: &str) -> Time<UTC> {
    Time::<UTC>::from_chrono(text.parse().unwrap())
}

/// The sum of the radiance in a thousand directions.
fn directions(radiance: impl Fn(HorizontalTarget) -> nsb::Result<Radiance>) -> f64 {
    (0..1000)
        .map(f64::from)
        .map(|i| HorizontalTarget::new((31.0 + 0.058 * i) * DEG, 137.5 * i * DEG))
        .map(|direction| radiance(direction).unwrap().value())
        .sum()
}

fn run(call: &str) {
    let load = || {
        let config = NsbModelConfig::generic_clear_sky();
        NsbEvaluator::with_config(config.with_starlight_spectrum(StarlightSpectrum::SolarShape))
            .unwrap()
    };
    if call == "load" {
        return counted(load);
    }
    let evaluator = load();
    let site = EL_PARANAL.geodetic();
    let moonlit = utc("2023-09-29T04:00:00Z");
    let direction = HorizontalTarget::new(60.0 * DEG, 130.0 * DEG);
    let evaluate = || {
        evaluator
            .evaluate(&PointQuery::new(site, moonlit, direction))
            .unwrap()
    };
    let sky = || {
        evaluator
            .sky(site, moonlit, ComponentMask::DEFAULT)
            .unwrap()
    };
    match call {
        "first-evaluation" => counted(evaluate),
        "evaluation" => repeated(evaluate),
        "map" => {
            let sky = sky();
            repeated(|| directions(|direction| sky.radiance(direction)));
        }
        "bands" => {
            let sky = sky();
            let [lower, upper] = [400.0, 450.0].map(Nanometers::new);
            repeated(|| directions(|direction| sky.integrate_band(direction, lower, upper)));
        }
        "search" => {
            let month = Period::new(utc("2026-04-01T12:00:00Z"), utc("2026-05-01T12:00:00Z"));
            let target = Target::new(201.365 * DEG, -43.019 * DEG);
            let query = ThresholdQuery::new(site, target, month, Radiance::new(0.3))
                .with_target_altitude_floor(Some(30.0 * DEG));
            repeated(|| evaluator.periods_below_threshold(&query).unwrap());
        }
        _ => panic!("the calls are {CALLS:?}"),
    }
}

fn main() {
    // `cargo test` and `cargo bench` start this program without the name of a call.
    let Some(call) = std::env::args().nth(1).filter(|it| !it.starts_with('-')) else {
        return println!("{}", CALLS.join("\n"));
    };
    // With one thread, the pieces of a search stay inside `counted`.
    let one_thread = rayon::ThreadPoolBuilder::new().num_threads(1).build();
    one_thread.unwrap().install(|| run(&call));
}
