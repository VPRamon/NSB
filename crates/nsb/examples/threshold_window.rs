// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! When the sky towards a target is dark enough during one week.

use chrono::{DateTime, Utc};
use nsb::units::radiometry::PhotonsPerSquareCentimeterNanosecondSteradian as Radiance;
use nsb::{NsbEvaluator, Target, ThresholdQuery, DEG};
use siderust::catalogs::observatories;
use siderust::qtty::Degrees;
use tempoch::{Period, Time, UTC};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let start: DateTime<Utc> = "2026-06-15T12:00:00Z".parse()?;
    let end: DateTime<Utc> = "2026-06-22T12:00:00Z".parse()?;

    let query = ThresholdQuery::new(
        observatories::EL_PARANAL.geodetic(),
        Target::new(266.41683 * DEG, -29.00781 * DEG),
        Period::new(
            Time::<UTC>::from_chrono(start),
            Time::<UTC>::from_chrono(end),
        ),
        Radiance::new(0.4),
    )
    // Astronomical night, which is also the default.
    .with_sun_altitude_ceiling(Some(Degrees::new(-18.0)))
    // Below 30° of altitude airglow is an extrapolation without validation.
    .with_target_altitude_floor(Some(Degrees::new(30.0)));

    // An empty list means that no time qualifies. A search that cannot decide is an error.
    let result = NsbEvaluator::new()?.periods_below_threshold(&query)?;
    let mut hours = 0.0;
    for period in &result.periods {
        let (Some(start), Some(end)) = (period.start.to_chrono(), period.end.to_chrono()) else {
            continue;
        };
        println!("{} to {}", start.format("%F %T"), end.format("%F %T"));
        hours += (end - start).as_seconds_f64() / 3600.0;
    }
    println!("{} periods, {hours:.1} hours", result.periods.len());
    Ok(())
}
