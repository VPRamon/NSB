// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! The whole sky background in the pixels of a made-up telescope.
//!
//! The numbers are round values for a large Cherenkov telescope. They do not
//! describe a real instrument.
//!
//! ```text
//! cargo run --release -p nsb-instrument --example synthetic_telescope
//! ```

use nsb::units::{area::SquareMeters, length::Meters, length::Nanometers};
use nsb::{
    ComponentMask, HorizontalTarget, NsbEvaluator, NsbModelConfig, PointQuery, StarlightSpectrum,
    DEG,
};
use nsb_instrument::{Bandpass, Camera, IdealOptics, InstrumentEvaluator};
use std::time::Instant;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let camera = Camera::hexagonal(Meters::new(28.0), 24, Meters::new(0.05))?;
    let optics = IdealOptics::new(SquareMeters::new(370.0))?;
    let efficiency = [
        (280.0, 0.02),
        (320.0, 0.15),
        (380.0, 0.30),
        (450.0, 0.28),
        (550.0, 0.12),
        (700.0, 0.01),
    ];
    let bandpass = Bandpass::new(efficiency.map(|(w, e)| (Nanometers::new(w), e)))?;
    let cut = bandpass.clipped_to_model()?;
    // The star map has no colour: accept the colour of the Sun for every star.
    let config =
        NsbModelConfig::generic_clear_sky().with_starlight_spectrum(StarlightSpectrum::SolarShape);
    let sky = NsbEvaluator::with_config(config)?;
    let instrument = InstrumentEvaluator::new(sky, camera, optics, cut.bandpass)?;

    let time = tempoch::Time::<tempoch::UTC>::from_chrono("2023-09-22T03:00:00Z".parse()?);
    let site = siderust::catalogs::observatories::EL_PARANAL.geodetic();
    let pointing = HorizontalTarget::new(70.0 * DEG, 180.0 * DEG);
    let query = PointQuery::new(site, time, pointing).with_components(ComponentMask::DEFAULT);
    let started = Instant::now();
    let signal = instrument.evaluate(&query)?;
    let elapsed = started.elapsed();

    let mut rates: Vec<f64> = signal
        .pixels
        .iter()
        .map(|p| p.detected.value() / 1e6)
        .collect();
    let centre = &signal.pixels[0];
    println!("{} pixels in {elapsed:.0?}", signal.pixels.len());
    println!(
        "bandpass cut to 300-650 nm: {:.1} % of its area lost",
        100.0 * cut.lost_fraction
    );
    println!("central pixel, MHz:      incident  detected");
    for component in &centre.components {
        let [incident, detected] =
            [component.incident, component.detected].map(|r| r.value() / 1e6);
        println!("  {:<20} {incident:>10.2} {detected:>9.2}", component.name);
    }
    rates.sort_by(f64::total_cmp);
    println!(
        "detected over the camera, MHz: lowest {:.2}, highest {:.2}",
        rates[0],
        rates[rates.len() - 1]
    );
    println!("the colour of the stars is assumed to be that of the Sun");
    Ok(())
}
