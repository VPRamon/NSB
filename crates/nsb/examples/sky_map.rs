// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Which part of the sky is the darkest at one instant.
//!
//! `NsbEvaluator::sky` finds the Sun, the Moon and the state of the air once. Each
//! direction then takes some microseconds, so finer maps than this one are cheap too.

use chrono::{DateTime, Utc};
use nsb::{ComponentMask, HorizontalTarget, NsbEvaluator, DEG};
use siderust::catalogs::observatories;
use tempoch::{Time, UTC};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let time: DateTime<Utc> = "2026-12-24T04:00:00Z".parse()?;
    let evaluator = NsbEvaluator::new()?;
    let sky = evaluator.sky(
        observatories::EL_PARANAL.geodetic(),
        Time::<UTC>::from_chrono(time),
        ComponentMask::DEFAULT,
    )?;

    // Below 30° of altitude airglow is an extrapolation, so the map stops there.
    let azimuths = (0..360).step_by(45);
    let mut darkest = (f64::INFINITY, HorizontalTarget::new(90.0 * DEG, 0.0 * DEG));
    println!("Radiance in ph/(cm² ns sr), by azimuth from the north through the east");
    print!("Altitude");
    azimuths.clone().for_each(|azimuth| print!("{azimuth:>7}°"));
    for altitude in (30..90).step_by(10) {
        print!("\n{altitude:>7}°");
        for azimuth in azimuths.clone() {
            let direction =
                HorizontalTarget::new(f64::from(altitude) * DEG, f64::from(azimuth) * DEG);
            let radiance = sky.radiance(direction)?.value();
            print!("{radiance:>8.3}");
            if radiance < darkest.0 {
                darkest = (radiance, direction);
            }
        }
    }

    let (_, direction) = darkest;
    let [altitude, azimuth] = [direction.alt(), direction.az()].map(|angle| angle.value());
    println!("\n\nDarkest at an altitude of {altitude:.0}° and an azimuth of {azimuth:.0}°:");
    for component in sky.evaluate(direction)?.components {
        let radiance = component.integrated.value();
        println!("  {:<10} {radiance:.3}", component.name);
    }
    Ok(())
}
