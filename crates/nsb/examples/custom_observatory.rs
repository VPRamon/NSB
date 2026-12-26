// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! An observatory of your own: where it is and what its atmosphere is like.
//!
//! These are separate choices. Coordinates never select an atmosphere, and neither of them
//! calibrates the airglow. That takes measurements at the site: see `airglow_calibration`.

use chrono::{DateTime, Utc};
use nsb::site::AtmosphericConditions;
use nsb::{NsbEvaluator, NsbModelConfig, PointQuery, SiteProfile, SiteProfileTag, Target, DEG};
use siderust::coordinates::{centers::Geodetic, frames::ECEF};
use siderust::qtty::{Degrees, Hectopascals, Kilometers, Meters, OpticalDepths};
use tempoch::{Time, UTC};

struct MyObservatory;

impl SiteProfileTag for MyObservatory {
    const NAME: &'static str = "my-observatory";
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let time: DateTime<Utc> = "2026-01-19T23:00:00Z".parse()?;
    let query = PointQuery::new(
        Geodetic::<ECEF>::new_raw(Degrees::new(12.5), Degrees::new(41.9), Meters::new(800.0)),
        Time::<UTC>::from_chrono(time),
        Target::new(83.6331 * DEG, 22.0145 * DEG),
    );

    // By default the pressure follows from the height and the aerosol is that of Paranal.
    let generic = NsbModelConfig::generic_clear_sky();

    // Your own values, with a note about where they come from.
    let mut atmosphere = AtmosphericConditions::clear_sky_with_pressure(Hectopascals::new(920.0))?;
    atmosphere.mie_params.tau0 = OpticalDepths::new(0.12);
    let own = NsbModelConfig::generic_clear_sky().with_site_profile(
        SiteProfile::<MyObservatory>::planning(
            Kilometers::new(0.8),
            atmosphere,
            "typical pressure and aerosol of an invented site",
        )?,
    );

    for config in [generic, own] {
        println!(
            "{}: airglow calibrated at the site: {}",
            config.site_profile_name(),
            config.is_airglow_site_calibrated()
        );
        let result = NsbEvaluator::with_config(config)?.evaluate(&query)?;
        for component in &result.components {
            println!(
                "  {:<10} {:.4} ph/(cm² ns sr)",
                component.name,
                component.integrated.value()
            );
        }
    }
    Ok(())
}
