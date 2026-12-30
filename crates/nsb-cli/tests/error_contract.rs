// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
use assert_cmd::Command;
use predicates::prelude::*;

#[test]
fn invalid_site_errors() {
    let mut cmd = Command::cargo_bin("nsb-cli").unwrap();
    cmd.args([
        "point",
        "--time",
        "2026-06-18T23:00:00Z",
        "--site",
        "NOPE",
        "--ra",
        "83.0",
        "--dec",
        "22.0",
    ])
    .assert()
    .failure()
    .stderr(predicate::str::contains(
        "unknown observatory name or alias",
    ));
}

#[test]
fn time_beyond_the_earth_rotation_predictions_errors() {
    let mut cmd = Command::cargo_bin("nsb-cli").unwrap();
    cmd.args([
        "point",
        "--time",
        "2099-06-18T04:00:00Z",
        "--site",
        "PARANAL",
        "--alt",
        "80.0",
        "--az",
        "10.0",
    ])
    .assert()
    .failure()
    .stderr(predicate::str::contains("Earth-rotation (UT1) predictions"))
    .stderr(predicate::str::contains("panicked").not());
}

#[test]
fn invalid_nsb_range_errors() {
    let mut cmd = Command::cargo_bin("nsb-cli").unwrap();
    cmd.args([
        "window",
        "--start",
        "2026-06-18T20:00:00Z",
        "--end",
        "2026-06-19T06:00:00Z",
        "--site",
        "PARANAL",
        "--site-profile",
        "cta-south",
        "--ra",
        "83.0",
        "--dec",
        "22.0",
        "--min-nsb",
        "10.0",
        "--max-nsb",
        "1.0",
    ])
    .assert()
    .failure()
    .stderr(predicate::str::contains(
        "--min-nsb must be less than or equal to --max-nsb",
    ));
}

#[test]
fn invalid_min_nsb_non_finite_errors() {
    Command::cargo_bin("nsb-cli")
        .unwrap()
        .args([
            "window",
            "--start",
            "2026-06-18T20:00:00Z",
            "--end",
            "2026-06-19T06:00:00Z",
            "--site",
            "CTAO-S",
            "--ra",
            "83.0",
            "--dec",
            "22.0",
            "--min-nsb",
            "nan",
            "--max-nsb",
            "1.0",
        ])
        .assert()
        .failure();
}
