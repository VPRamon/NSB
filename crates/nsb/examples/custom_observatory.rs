// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! An observatory of your own: where it is and what its atmosphere is like.
//!
//! These are separate choices. Coordinates never select an atmosphere, and neither of them
//! calibrates the airglow. That takes measurements at the site: see `airglow_calibration`.

use chrono::{DateTime, Utc};
use nsb::{NsbEvaluator, NsbModelConfig, PointQuery, SiteProfile, Target, DEG};
use siderust::coordinates::{centers::Geodetic, frames::ECEF};
use siderust::qtty::{Degrees, Meters};
use tempoch::{Time, UTC};

/// Your own values, with a note about where they come from. The command line and Python
/// read the same text from a file.
const MY_OBSERVATORY: &str = r#"
schema_version = 1
name = "my-observatory"
provenance = "Typical pressure and aerosol of an invented site."
surface_pressure_hpa = 920.0

[aerosol]
optical_depth = 0.12
wavelength_nm = 550.0
angstrom_exponent = 1.3
"#;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let time: DateTime<Utc> = "2026-01-19T23:00:00Z".parse()?;
    let query = PointQuery::new(
        Geodetic::<ECEF>::new_raw(Degrees::new(12.5), Degrees::new(41.9), Meters::new(800.0)),
        Time::<UTC>::from_chrono(time),
        Target::new(83.6331 * DEG, 22.0145 * DEG),
    );

    // By default the pressure follows from the height and the aerosol is that of Paranal.
    let generic = NsbModelConfig::generic_clear_sky();
    let own = NsbModelConfig::generic_clear_sky()
        .with_site_profile(SiteProfile::from_toml(MY_OBSERVATORY)?);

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
