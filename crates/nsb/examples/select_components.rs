// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Which sources of light are added up.
//!
//! The default adds every source of a night sky. Twilight is opt-in, for observations with
//! the Sun less than 18° below the horizon. Leaving a source out gives a partial sum on
//! purpose: NSB never leaves one out by itself, it returns an error.

use chrono::{DateTime, Utc};
use nsb::{ComponentMask, NsbEvaluator, PointQuery, Target, DEG};
use siderust::catalogs::observatories;
use tempoch::{Time, UTC};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let time: DateTime<Utc> = "2026-12-24T04:00:00Z".parse()?;
    let query = PointQuery::new(
        observatories::EL_PARANAL.geodetic(),
        Time::<UTC>::from_chrono(time),
        Target::new(83.6331 * DEG, 22.0145 * DEG),
    );
    let evaluator = NsbEvaluator::new()?;

    for (name, components) in [
        ("Everything", ComponentMask::DEFAULT),
        (
            "Without the Moon",
            ComponentMask::DEFAULT - ComponentMask::MOON,
        ),
        (
            "Zodiacal light and stars",
            ComponentMask::ZODIACAL | ComponentMask::STARLIGHT,
        ),
    ] {
        let result = evaluator.evaluate(&query.clone().with_components(components))?;
        let total = result.integrated.value();
        println!("{name}: {total:.4} ph/(cm² ns sr)");
        for component in &result.components {
            // The maturity tells how far each number can be trusted.
            println!(
                "  {:<10} {:5.1} %  {}",
                component.name,
                100.0 * component.integrated.value() / total,
                component.metadata.status.as_str()
            );
        }
    }
    Ok(())
}
