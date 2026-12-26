// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! The brightness of the sky in one direction at one time.
//!
//! The README quotes this program.

use chrono::{DateTime, Utc};
use nsb::{NsbEvaluator, PointQuery, Target, DEG};
use siderust::coordinates::{centers::Geodetic, frames::ECEF};
use siderust::qtty::{Degrees, Meters};
use tempoch::{Time, UTC};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let time: DateTime<Utc> = "2026-06-19T03:00:00Z".parse()?;
    let observer = Geodetic::<ECEF>::new_raw(
        Degrees::new(-70.31634),
        Degrees::new(-24.683427),
        Meters::new(2184.6),
    );
    let target = Target::new(266.41683 * DEG, -29.00781 * DEG);

    let query = PointQuery::new(observer, Time::<UTC>::from_chrono(time), target);
    let result = NsbEvaluator::new()?.evaluate(&query)?;
    println!("NSB: {:.3e} ph/(cm² ns sr)", result.integrated.value());
    Ok(())
}
