// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
use super::*;

fn site() -> Site {
    Site {
        name: "CTAO South".into(),
        longitude: -70.316_344,
        latitude: -24.683_428,
        height_m: 2184.6,
    }
}

fn night() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 12, 23).unwrap()
}

fn time(text: &str) -> Result<String, String> {
    parse_time(text, &site(), night()).map(|t| t.format("%Y-%m-%dT%H:%M:%S").to_string())
}

fn equatorial(text: &str) -> Result<(f64, f64), String> {
    match parse_pointing(text, Frame::Equatorial)? {
        Pointing::Equatorial { ra, dec } => Ok((ra, dec)),
        Pointing::Horizontal { .. } => unreachable!("the frame is an input"),
    }
}

#[test]
fn clock_times_fall_inside_the_selected_night() {
    assert_eq!(time("23:30").unwrap(), "2026-12-23T23:30:00");
    assert_eq!(time("02:40").unwrap(), "2026-12-24T02:40:00");
    assert_eq!(time(" 02:40:15 UTC ").unwrap(), "2026-12-24T02:40:15");
}

#[test]
fn iso_times_are_utc_unless_they_carry_an_offset() {
    for text in [
        "2026-10-07 18:00",
        "2026-10-07T18:00:00Z",
        "2026-10-07T18:00Z",
        "2026-10-07T20:00:00+02:00",
        "2026-10-07 20:00:00+02:00",
    ] {
        assert_eq!(time(text).unwrap(), "2026-10-07T18:00:00", "{text}");
    }
    assert_eq!(
        time("2026-01-01T00:30:00+02:00").unwrap(),
        "2025-12-31T22:30:00"
    );
}

#[test]
fn julian_dates_agree_in_every_notation() {
    let expected = parse_time("JD 2461321.25", &site(), night()).unwrap();
    for text in ["2461321.25", "MJD 61320.75", "mjd61320.75", "61320.75"] {
        let other = parse_time(text, &site(), night()).unwrap();
        assert!((other - expected).num_milliseconds().abs() <= 1, "{text}");
    }
    // 18:00 TT is 69.184 s earlier in UTC.
    assert_eq!(time("61320.75").unwrap(), "2026-10-07T17:58:50");
}

#[test]
fn times_that_cannot_be_computed_name_the_nights_that_can() {
    for text in ["2099-06-01 04:00", "1950-06-01 04:00", "MJD 70000"] {
        let message = time(text).unwrap_err();
        assert!(message.contains("1961-01-02"), "{text}: {message}");
    }
}

#[test]
fn unreadable_times_are_rejected() {
    for text in [
        "",
        "25:00",
        "12",
        "yesterday",
        "2026-13-01 10:00",
        "JD x",
        "NaN",
    ] {
        assert!(time(text).is_err(), "accepted {text:?}");
    }
}

#[test]
fn equatorial_notations_agree() {
    let (ra, dec) = equatorial("17 45 40.04 -29 00 28.1").unwrap();
    assert!((ra - 266.416_833_333).abs() < 1e-8);
    assert!((dec + 29.007_805_556).abs() < 1e-8);
    for text in [
        "17:45:40.04 -29:00:28.1",
        "17h45m40.04s −29°00′28.1″",
        "17H 45M 40.04S -29d 00m 28.1s",
        "266.416833333 -29.007805556",
        "266.416833333, -29.007805556",
        "17:45:40.04, -29.007805556",
    ] {
        let (other_ra, other_dec) = equatorial(text).unwrap();
        assert!((other_ra - ra).abs() < 1e-8, "{text}: {other_ra}");
        assert!((other_dec - dec).abs() < 1e-8, "{text}: {other_dec}");
    }
}

#[test]
fn the_sign_survives_a_zero_degree_field() {
    assert_eq!(equatorial("5 30 0 -0 30 0").unwrap().1, -0.5);
}

#[test]
fn directions_outside_their_domain_are_rejected() {
    for text in [
        "12 60 00 +10 00 00",
        "24 00 00 +10 00 00",
        "360 10",
        "-10 20",
        "10 91",
        "10 90 00 01",
        "1 2 3 -91 0 0",
        "12 -30 0 10 0 0",
        "10",
        "10 20 30",
        "",
        "a b",
        "inf 10",
    ] {
        assert!(equatorial(text).is_err(), "accepted {text:?}");
    }
    assert!(parse_pointing("-5 120", Frame::Horizontal).is_err());
    assert_eq!(
        parse_pointing("45.5 360", Frame::Horizontal),
        Ok(Pointing::Horizontal { alt: 45.5, az: 0.0 })
    );
}

#[test]
fn displayed_directions_can_be_typed_back() {
    for (ra, dec) in [(83.633, 22.0145), (0.0, -0.25), (359.99999, 89.999_99)] {
        let text = format_pointing(Pointing::Equatorial { ra, dec });
        let (ra_back, dec_back) = equatorial(&text).unwrap();
        let ra_error = (ra_back - ra + 180.0).rem_euclid(360.0) - 180.0;
        assert!(ra_error.abs() < 1e-3, "{text}");
        assert!((dec_back - dec).abs() < 1e-3, "{text}");
    }
    let text = format_pointing(Pointing::Horizontal {
        alt: 45.2,
        az: 180.5,
    });
    assert_eq!(
        parse_pointing(&text, Frame::Horizontal),
        Ok(Pointing::Horizontal {
            alt: 45.2,
            az: 180.5
        })
    );
}

#[test]
fn numbers_keep_a_readable_precision() {
    assert_eq!(format_radiance(0.231_42), "0.2314");
    assert_eq!(format_radiance(0.002_314_2), "0.002314");
    assert_eq!(format_radiance(12.345), "12.35");
    assert_eq!(format_radiance(0.0), "0");
}

#[test]
fn labels_read_naturally() {
    assert_eq!(format_night(night()), "23 – 24 Dec 2026");
    let month = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();
    assert_eq!(format_night(month), "30 Nov – 1 Dec 2026");
    let year = NaiveDate::from_ymd_opt(2026, 12, 31).unwrap();
    assert_eq!(format_night(year), "31 Dec 2026 – 1 Jan 2027");
    assert_eq!(format_duration(Duration::seconds(12_345)), "3 h 25 min");
    assert_eq!(format_duration(Duration::seconds(90)), "1 min");
    assert_eq!(format_duration(Duration::seconds(42)), "42 s");
}

#[test]
fn numeric_fields_accept_a_typographic_minus_and_check_limits() {
    assert_eq!(parse_number("−24.5", "Latitude", -90.0, 90.0), Ok(-24.5));
    assert!(parse_number("91", "Latitude", -90.0, 90.0).is_err());
    assert!(parse_number("NaN", "Latitude", -90.0, 90.0).is_err());
}
