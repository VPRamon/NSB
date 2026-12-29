// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
use assert_cmd::Command;
use predicates::prelude::*;

#[test]
fn default_point_json_reports_schema_versions_and_components() {
    // Near-zenith direction at this instant: valid with Automatic Oxygen (ZD <= 60).
    let mut cmd = Command::cargo_bin("nsb").unwrap();
    let output = cmd
        .args([
            "--format",
            "json",
            "point",
            "--time",
            "2026-06-18T23:00:00Z",
            "--site",
            "PARANAL",
            "--site-profile",
            "cta-south",
            "--ra",
            "181.8",
            "--dec",
            "-24.6275",
        ])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let value: serde_json::Value = serde_json::from_slice(&output).unwrap();
    assert_eq!(value["schema_version"], "nsb-cli-point-json-v1");
    assert_eq!(value["target"]["frame"], "icrs");
    assert!((value["target"]["ra_deg"].as_f64().unwrap() - 181.8).abs() < 1e-10);
    assert!((value["target"]["dec_deg"].as_f64().unwrap() + 24.6275).abs() < 1e-10);
    assert_eq!(value["version"]["model_version"], "nsb-model-v2");
    assert_eq!(value["version"]["siderust_version"], "0.15.1");
    assert_eq!(
        value["version"]["siderust_source"],
        "registry:crates.io/siderust@0.15.1"
    );
    assert_eq!(value["model"]["preset"], "ctao-south-planning");
    assert_eq!(value["model"]["moonlight_model"], "jones-2013-spectral");
    assert_eq!(value["model"]["airglow_selection"]["kind"], "automatic");
    assert_eq!(
        value["model"]["airglow_selection"]["resolved_model"],
        "paranal-palace-oxygen-v1"
    );
    assert_eq!(value["model"]["airglow_selection"]["used_fallback"], true);
    assert_eq!(
        value["model"]["airglow_selection"]["fallback_reason"],
        "global-planning-model-unavailable"
    );
    let outcome = value["model"]["airglow_selection"]["physical_outcome"]
        .as_str()
        .expect("point evaluation exposes physical outcome");
    assert!(
        outcome == "evaluated" || outcome == "physical-zero",
        "unexpected physical outcome: {outcome}"
    );
    assert_eq!(value["model"]["airglow_geometry"], "van_rhijn");
    assert_eq!(value["model"]["zodiacal_model"], "leinert-1998");
    assert_eq!(
        value["model"]["zodiacal_extinction"],
        "noll-2012-approximation"
    );
    assert_eq!(
        value["model"]["starlight_extinction"],
        "solar-shape-first-order"
    );
    assert!(value["version"]["data_assets"].as_array().unwrap().len() >= 4);
    let components = value["components"].as_array().unwrap();
    assert!(components
        .iter()
        .any(|component| component["name"] == "zodiacal"));
    assert!(components
        .iter()
        .any(|component| component["name"] == "airglow"));
    assert!(components
        .iter()
        .any(|component| component["name"] == "moon"));
    assert_eq!(
        components
            .iter()
            .any(|component| component["name"] == "starlight"),
        nsb::StarlightProduct::bundled_production_available()
    );
    let airglow = components
        .iter()
        .find(|component| component["name"] == "airglow")
        .unwrap();
    assert_eq!(
        airglow["metadata"]["airglow_selection"]["kind"],
        "automatic"
    );
    assert_eq!(
        airglow["metadata"]["airglow_selection"]["resolved_model"],
        "paranal-palace-oxygen-v1"
    );
    assert_eq!(
        airglow["metadata"]["airglow_selection"]["used_fallback"],
        true
    );
    let component_outcome = airglow["metadata"]["airglow_selection"]["physical_outcome"]
        .as_str()
        .expect("evaluated airglow metadata exposes physical outcome");
    assert!(
        component_outcome == "evaluated" || component_outcome == "physical-zero",
        "unexpected component physical outcome: {component_outcome}"
    );
    assert_eq!(
        airglow["metadata"]["airglow_geometry"]["model"],
        "van_rhijn"
    );
    assert_eq!(
        airglow["metadata"]["airglow_geometry"]["emission_height_km"],
        88.0
    );
}

#[test]
fn point_csv_v3_header_is_stable() {
    let mut cmd = Command::cargo_bin("nsb").unwrap();
    cmd.args([
        "--format",
        "csv",
        "point",
        "--time",
        "2023-09-04T01:48:00Z",
        "--site",
        "PARANAL",
        "--site-profile",
        "cta-south",
        "--ra",
        "266.41683",
        "--dec",
        "-29.00781",
    ])
    .assert()
    .success()
    .stdout(predicate::str::starts_with(
        "schema_version,record_type,component,integrated_ph_cm2_ns_sr,b_s10_diagnostic,v_s10_diagnostic,b_mag_arcsec2_diagnostic,v_mag_arcsec2_diagnostic,relative_uncertainty,calibration_status,provenance,validated_domain,band_convention,nsb_version,model_version,siderust_source,model_preset,asset_checksums,airglow_geometry_model,airglow_geometry_version,airglow_geometry_emission_height_km,airglow_profile_id,airglow_profile_schema_version,airglow_profile_checksum_sha256",
    ));
}

#[test]
fn point_ks1991_moonlight_model_is_labelled_in_json() {
    let output = Command::cargo_bin("nsb")
        .unwrap()
        .args([
            "--format",
            "json",
            "point",
            "--time",
            "2023-09-04T01:48:00Z",
            "--site",
            "PARANAL",
            "--site-profile",
            "cta-north",
            "--ra",
            "266.41683",
            "--dec",
            "-29.00781",
            "--components",
            "moon",
            "--moonlight-model",
            "ks1991",
        ])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let value: serde_json::Value = serde_json::from_slice(&output).unwrap();
    assert_eq!(value["model"]["preset"], "ctao-north-planning");
    assert_eq!(
        value["model"]["moonlight_model"],
        "krisciunas-schaefer-1991"
    );
    let moon = value["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|component| component["name"] == "moon")
        .expect("moon component");
    assert!(moon["metadata"]["provenance"]
        .as_str()
        .unwrap()
        .contains("Krisciunas & Schaefer 1991"));
}

#[test]
fn point_explicit_solar_radio_flux_is_accepted_and_labelled() {
    let output = Command::cargo_bin("nsb")
        .unwrap()
        .args([
            "--format",
            "json",
            "point",
            "--time",
            "2023-09-04T01:48:00Z",
            "--site",
            "PARANAL",
            "--ra",
            "266.41683",
            "--dec",
            "-29.00781",
            "--components",
            "airglow",
            "--solar-radio-flux-sfu",
            "250",
        ])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let value: serde_json::Value = serde_json::from_slice(&output).unwrap();
    assert_eq!(value["model"]["solar_radio_flux_sfu"], 250.0);
    let airglow = value["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|component| component["name"] == "airglow")
        .expect("airglow component");
    assert_eq!(
        airglow["metadata"]["solar_activity"]["resolution_step"],
        "explicit-override"
    );
    let domain = &airglow["metadata"]["oxygen_f107_domain"];
    assert_eq!(domain["applied_sfu"], 250.0);
    assert_eq!(domain["training_range_low_sfu"], 67.0);
    assert_eq!(domain["training_range_high_sfu"], 166.0);
    assert_eq!(domain["numerical_range"], "above-training-interval");
    assert!(domain["limitation"]
        .as_str()
        .unwrap()
        .contains("do not establish actual centred-27-day"));
    assert_eq!(domain.as_object().unwrap().len(), 5);
}

#[test]
fn point_rejects_non_positive_solar_radio_flux() {
    Command::cargo_bin("nsb")
        .unwrap()
        .args([
            "point",
            "--time",
            "2023-09-04T01:48:00Z",
            "--site",
            "PARANAL",
            "--ra",
            "266.41683",
            "--dec",
            "-29.00781",
            "--components",
            "airglow",
            "--solar-radio-flux-sfu",
            "0",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "--solar-radio-flux-sfu must be finite and positive",
        ));
}

#[test]
fn point_json_reports_none_zodiacal_extinction_without_noll_provenance() {
    let output = Command::cargo_bin("nsb")
        .unwrap()
        .args([
            "--format",
            "json",
            "point",
            "--time",
            "2023-09-04T01:48:00Z",
            "--site",
            "PARANAL",
            "--ra",
            "266.41683",
            "--dec",
            "-29.00781",
            "--components",
            "zodiacal",
            "--zodiacal-extinction",
            "none",
        ])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();

    let value: serde_json::Value = serde_json::from_slice(&output).unwrap();
    assert_eq!(value["model"]["zodiacal_model"], "leinert-1998");
    assert_eq!(value["model"]["zodiacal_extinction"], "none");

    let zodiacal = value["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|component| component["name"] == "zodiacal")
        .expect("zodiacal component");
    let provenance = zodiacal["metadata"]["provenance"].as_str().unwrap();
    assert!(provenance.contains("scientific model leinert-1998"));
    assert!(provenance.contains("atmospheric propagation none"));
    assert!(!provenance.contains("Noll+2012"));
}

#[test]
fn point_json_names_the_site_atmosphere_of_the_direct_zodiacal_extinction() {
    let output = Command::cargo_bin("nsb")
        .unwrap()
        .args([
            "--format",
            "json",
            "point",
            "--time",
            "2023-09-04T01:48:00Z",
            "--site",
            "PARANAL",
            "--site-profile",
            "cta-south",
            "--ra",
            "266.41683",
            "--dec",
            "-29.00781",
            "--components",
            "zodiacal",
            "--zodiacal-extinction",
            "direct-rayleigh-mie",
        ])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();

    let value: serde_json::Value = serde_json::from_slice(&output).unwrap();
    assert_eq!(value["model"]["zodiacal_extinction"], "direct-rayleigh-mie");
    let provenance = value["components"][0]["metadata"]["provenance"]
        .as_str()
        .unwrap();
    assert!(provenance.contains("atmospheric propagation direct-rayleigh-mie"));
    assert!(provenance.contains("site profile ctao-south-planning"));
    assert!(!provenance.contains("Noll+2012"));
}

#[test]
fn horizontal_point_json_preserves_frame_identity() {
    let mut cmd = Command::cargo_bin("nsb").unwrap();
    let output = cmd
        .args([
            "--format",
            "json",
            "point",
            "--time",
            "2024-06-18T23:00:00Z",
            "--lon",
            "-17.8925",
            "--lat",
            "28.7543",
            "--height",
            "2396",
            "--alt",
            "60",
            "--az",
            "130",
            "--components",
            "zodiacal,moon",
        ])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let value: serde_json::Value = serde_json::from_slice(&output).unwrap();
    assert_eq!(value["target"]["frame"], "horizontal");
    assert!((value["target"]["alt_deg"].as_f64().unwrap() - 60.0).abs() < 1e-12);
    assert!((value["target"]["az_deg"].as_f64().unwrap() - 130.0).abs() < 1e-12);
    assert!(value["target"]["ra_deg"].is_null());
    assert!(value["target"]["dec_deg"].is_null());
}

#[test]
fn horizontal_point_table_preserves_frame_identity() {
    let stdout = String::from_utf8(
        Command::cargo_bin("nsb")
            .unwrap()
            .args([
                "--format",
                "table",
                "point",
                "--time",
                "2024-06-18T23:00:00Z",
                "--site",
                "ORM",
                "--alt",
                "60",
                "--az",
                "130",
                "--components",
                "zodiacal",
            ])
            .assert()
            .success()
            .get_output()
            .stdout
            .clone(),
    )
    .unwrap();
    assert!(stdout.contains("frame=horizontal"));
    assert!(stdout.contains("alt="));
    assert!(stdout.contains("az="));
    assert!(stdout.contains("N-CW geometric"));
}

#[test]
fn mixed_ra_and_alt_flags_are_rejected() {
    Command::cargo_bin("nsb")
        .unwrap()
        .args([
            "point",
            "--time",
            "2024-06-18T23:00:00Z",
            "--site",
            "PARANAL",
            "--ra",
            "83.633",
            "--dec",
            "22.014",
            "--alt",
            "60",
            "--az",
            "130",
        ])
        .assert()
        .failure();
}
