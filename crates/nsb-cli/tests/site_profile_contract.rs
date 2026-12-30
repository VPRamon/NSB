// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! An observatory is two files: where it is, and what its atmosphere is like.

use assert_cmd::Command;
use chrono::{DateTime, Utc};
use nsb::site::AtmosphericConditions;
use nsb::{
    ComponentMask, HorizontalTarget, NsbEvaluator, NsbModelConfig, PointQuery, SiteProfile,
    SiteProfileTag, DEG,
};
use predicates::str::contains;
use serde_json::Value;
use siderust::coordinates::{centers::Geodetic, frames::ECEF};
use siderust::qtty::{Degrees, Hectopascals, Kilometers, Meters, Nanometers, OpticalDepths};
use std::fs;
use std::path::Path;
use tempoch::{Time, UTC};

struct Typed;

impl SiteProfileTag for Typed {
    const NAME: &'static str = "typed";
}

/// Midnight of the mean Sun at a longitude, two days after a full Moon.
fn midnight(longitude: f64) -> DateTime<Utc> {
    let greenwich: DateTime<Utc> = "2025-03-16T00:00:00Z".parse().unwrap();
    greenwich - chrono::Duration::minutes((4.0 * longitude) as i64)
}

fn point(longitude: f64, arguments: &[&str]) -> Command {
    let mut command = Command::cargo_bin("nsb-cli").unwrap();
    command
        .args(["--format", "json", "point", "--time"])
        .arg(midnight(longitude).to_rfc3339())
        .args(["--alt", "50", "--az", "200", "--components", "airglow,moon"])
        .args(arguments);
    command
}

fn radiances(longitude: f64, arguments: &[&str]) -> (Value, Vec<f64>) {
    let output = point(longitude, arguments).assert().success();
    let output = output.get_output();
    let document: Value = serde_json::from_slice(&output.stdout).unwrap();
    let values = document["components"].as_array().unwrap().iter();
    let values = values.map(|it| it["integrated_ph_cm2_ns_sr"].as_f64().unwrap());
    (document["model"]["preset"].clone(), values.collect())
}

#[test]
fn six_observatories_need_only_their_files() {
    let directory = tempfile::tempdir().unwrap();
    let file = |name: &str| directory.path().join(name).to_str().unwrap().to_owned();
    // Longitude, latitude, height, pressure, and optical depth at 550 nm and exponent of the
    // aerosol. The values are of the right size for each place, not measurements.
    let sites = [
        ("paranal", -70.4045, -24.6272, 2635.0, 744.0, 0.05, 1.38),
        ("la-palma", -17.8850, 28.7606, 2396.0, 770.0, 0.02, 1.0),
        ("mauna-kea", -155.4681, 19.8207, 4205.0, 615.0, 0.02, 1.38),
        ("gamsberg", 16.5, -23.2717, 1800.0, 815.0, 0.1, 1.5),
        ("arizona", -110.9522, 31.6751, 1268.0, 870.0, 0.15, 0.4),
        ("coast", 2.1, 41.3, 15.0, 1012.0, 0.25, -0.2),
    ];
    let catalog = sites.map(|(name, longitude, latitude, height, pressure, ..)| {
        format!(
            "[[observatory]]\nname = {name:?}\nlongitude_deg = {longitude:?}\n\
             latitude_deg = {latitude:?}\nheight_m = {height:?}\n\
             reference_pressure_hpa = {pressure:?}\n"
        )
    });
    fs::write(file("sites.toml"), catalog.concat()).unwrap();
    for (name, longitude, latitude, height, pressure, depth, exponent) in sites {
        let profile = file(&format!("{name}.toml"));
        let text = format!(
            "schema_version = 1\nname = \"{name}-clear\"\nprovenance = \"Test values.\"\n\
             surface_pressure_hpa = {pressure:?}\n[aerosol]\noptical_depth = {depth:?}\n\
             wavelength_nm = 550.0\nangstrom_exponent = {exponent:?}\n"
        );
        fs::write(&profile, text).unwrap();
        let (used, actual) = radiances(
            longitude,
            &[
                "--observatory-catalog",
                &file("sites.toml"),
                "--site",
                name,
                "--site-profile",
                &profile,
            ],
        );
        assert_eq!(used, format!("{name}-clear"));
        assert!(actual.iter().all(|radiance| *radiance > 0.0), "{actual:?}");

        let mut atmosphere =
            AtmosphericConditions::clear_sky_with_pressure(Hectopascals::new(pressure)).unwrap();
        atmosphere.mie_params.tau0 = OpticalDepths::new(depth);
        atmosphere.mie_params.alpha = -exponent;
        atmosphere.mie_params.lambda_ref = Nanometers::new(550.0);
        let typed = SiteProfile::<Typed>::planning(Kilometers::new(0.0), atmosphere, "Test.");
        let evaluator = NsbEvaluator::with_config(
            NsbModelConfig::generic_clear_sky().with_site_profile(typed.unwrap()),
        )
        .unwrap();
        let place = Geodetic::<ECEF>::new_raw(
            Degrees::new(longitude),
            Degrees::new(latitude),
            Meters::new(height),
        );
        let time = Time::<UTC>::from_chrono(midnight(longitude));
        let query = PointQuery::new(place, time, HorizontalTarget::new(50.0 * DEG, 200.0 * DEG))
            .with_components(ComponentMask::AIRGLOW | ComponentMask::MOON);
        let expected = evaluator.evaluate(&query).unwrap().components;
        assert_eq!(actual.len(), expected.len());
        for (actual, expected) in actual.iter().zip(&expected) {
            // Reading a JSON number back can change its last digit.
            let error = actual / expected.integrated.value() - 1.0;
            assert!(error.abs() < 1.0e-14, "{name}, {}: {error}", expected.name);
        }
    }
}

#[test]
fn a_built_in_profile_is_the_same_as_its_file() {
    let files = Path::new(env!("CARGO_MANIFEST_DIR")).join("../nsb/site-profiles");
    for (name, file) in [
        ("cta-north", "ctao-north-planning.toml"),
        ("cta-south", "ctao-south-planning.toml"),
    ] {
        let file = files.join(file);
        let sky = |profile| radiances(-70.4, &["--site", "PARANAL", "--site-profile", profile]);
        let built_in = sky(name);
        assert_eq!(built_in, sky(file.to_str().unwrap()));
        assert_ne!(built_in.1, sky("generic-clear-sky").1);
    }
}

#[test]
fn a_profile_that_cannot_be_read_says_why() {
    let directory = tempfile::tempdir().unwrap();
    let wrong = directory.path().join("wrong.toml");
    fs::write(&wrong, "schema_version = 1\nname = \"wrong\"\n").unwrap();
    let missing = directory.path().join("missing.toml");
    for (profile, reasons) in [
        (
            "cta-west",
            ["generic-clear-sky, cta-north, cta-south", ".toml"],
        ),
        (
            missing.to_str().unwrap(),
            ["read site profile", "missing.toml"],
        ),
        (wrong.to_str().unwrap(), ["wrong.toml", "provenance"]),
    ] {
        let mut failure = point(-70.4, &["--site", "PARANAL", "--site-profile", profile])
            .assert()
            .failure();
        for reason in reasons {
            failure = failure.stderr(contains(reason));
        }
    }
}
