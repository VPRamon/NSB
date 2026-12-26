// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! What is behind a result: models, data, uncertainty and calibration.
//!
//! Keep these fields with every number that you store or publish.

use chrono::{DateTime, Utc};
use nsb::{NsbEvaluator, PointQuery, Target, DEG, MODEL_VERSION, NSB_VERSION, SIDERUST_SOURCE};
use siderust::catalogs::observatories;
use tempoch::{Time, UTC};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let time: DateTime<Utc> = "2026-06-19T03:00:00Z".parse()?;
    let query = PointQuery::new(
        observatories::EL_PARANAL.geodetic(),
        Time::<UTC>::from_chrono(time),
        Target::new(266.41683 * DEG, -29.00781 * DEG),
    );
    let evaluator = NsbEvaluator::new()?;
    let result = evaluator.evaluate(&query)?;

    println!("nsb {NSB_VERSION}, {MODEL_VERSION}, {SIDERUST_SOURCE}");
    println!(
        "site profile {}, airglow calibrated at the site: {}",
        evaluator.config().site_profile_name(),
        evaluator.config().is_airglow_site_calibrated()
    );
    for component in &result.components {
        let metadata = &component.metadata;
        println!("\n{} ({})", component.name, metadata.status.as_str());
        print!("  radiance: {:.4}", component.integrated.value());
        match component.total_uncertainty {
            Some(uncertainty) => println!(" ± {:.4}", uncertainty.value()),
            None => println!(", uncertainty not known"),
        }
        // Both texts are long. Here is how they start; store them whole.
        println!("  valid for: {:.90}…", metadata.validated_domain);
        println!("  source: {:.90}…", metadata.provenance);
        if let Some(selection) = &metadata.airglow_selection {
            let model = selection.resolved_model.map(|model| model.as_str());
            println!("  model: {}", model.unwrap_or("none"));
            if let Some(reason) = selection.fallback_reason {
                println!("  chosen because: {}", reason.as_str());
            }
        }
        if let Some(solar) = &metadata.solar_activity {
            println!(
                "  solar flux: {} sfu, {} of {}",
                solar.value.value(),
                solar.record.product,
                solar.record.provider
            );
        }
    }
    Ok(())
}
