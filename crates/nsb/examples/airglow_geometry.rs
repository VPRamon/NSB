// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Advanced: the height of the layer that emits the airglow.
//!
//! The height sets how much brighter the airglow gets towards the horizon. Changing it
//! changes an assumption; it does not calibrate the model for a site.

use chrono::{DateTime, Utc};
use nsb::components::airglow::{
    AirglowGeometryModel, AirglowWavelengthApplicability, ValidatedZenithDomain, VanRhijnConfig,
    VerticalEmissionProfile, VerticalEmissionProfileDefinition, VerticalEmissionProfileError,
};
use nsb::{
    AirglowModel, ComponentMask, HorizontalTarget, NsbEvaluator, NsbModelConfig, PointQuery, DEG,
};
use siderust::catalogs::observatories;
use siderust::qtty::{Degrees, Kilometers, Nanometers};
use tempoch::{Time, UTC};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let time: DateTime<Utc> = "2026-06-19T03:00:00Z".parse()?;
    let radiance = |evaluator: &NsbEvaluator, altitude: f64| -> nsb::Result<f64> {
        let query = PointQuery::new(
            observatories::EL_PARANAL.geodetic(),
            Time::<UTC>::from_chrono(time),
            HorizontalTarget::new(altitude * DEG, 0.0 * DEG),
        )
        .with_components(ComponentMask::AIRGLOW);
        Ok(evaluator.evaluate(&query)?.integrated.value())
    };

    println!("Airglow, relative to the zenith");
    println!("{:<24} {:>7} {:>7} {:>7}", "altitude", "60°", "30°", "10°");
    for (name, geometry) in [
        (
            "thin layer at 88 km",
            AirglowGeometryModel::VanRhijn(VanRhijnConfig::default()),
        ),
        (
            "thin layer at 250 km",
            AirglowGeometryModel::VanRhijn(VanRhijnConfig::new(Kilometers::new(250.0))?),
        ),
        (
            "layer from 70 to 115 km",
            AirglowGeometryModel::VerticalProfile(invented_profile()?),
        ),
    ] {
        // The default model includes oxygen lines with a fixed geometry of their own, so
        // another geometry needs the model of the continuum.
        let evaluator = NsbEvaluator::with_config(
            NsbModelConfig::generic_clear_sky()
                .with_airglow_model(AirglowModel::ParanalPalaceV1)
                .with_airglow_geometry(geometry),
        )?;
        let zenith = radiance(&evaluator, 90.0)?;
        print!("{name:<24}");
        for altitude in [60.0, 30.0, 10.0] {
            print!(" {:7.3}", radiance(&evaluator, altitude)? / zenith);
        }
        println!();
    }
    Ok(())
}

/// A layer with a thickness. Use measured emission rates, with their source, in real work.
fn invented_profile() -> Result<VerticalEmissionProfile, VerticalEmissionProfileError> {
    VerticalEmissionProfile::new(
        VerticalEmissionProfileDefinition::new(
            "invented-broad-layer",
            [70.0, 78.0, 86.0, 94.0, 103.0, 115.0]
                .map(Kilometers::new)
                .to_vec(),
            vec![0.0, 0.25, 0.8, 1.0, 0.4, 0.0],
            AirglowWavelengthApplicability::new(
                Nanometers::new(300.0),
                Nanometers::new(650.0),
                "300-650-nm",
            ),
            ValidatedZenithDomain::new(Degrees::new(0.0), Degrees::new(90.0)),
        )
        .with_assumptions("invented shape, not data")
        .with_provenance("NSB example")
        .with_license("AGPL-3.0-only"),
    )
}
