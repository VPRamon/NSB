// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
use super::*;

fn scenario() -> Scenario {
    Scenario::new(
        Site {
            name: "CTAO South".into(),
            longitude: -70.316_344,
            latitude: -24.683_428,
            height_m: 2184.6,
        },
        "2026-12-24T04:00:00Z".parse().unwrap(),
    )
}

#[test]
fn time_and_night_stay_consistent() {
    let mut scenario = scenario();
    assert_eq!(scenario.date().to_string(), "2026-12-23");
    scenario.step_night(1);
    assert_eq!(scenario.time().to_rfc3339(), "2026-12-25T04:00:00+00:00");
    scenario.set_time("2026-06-02T03:00:00Z".parse().unwrap());
    assert_eq!(scenario.date().to_string(), "2026-06-01");
    assert_eq!(
        scenario.site.night_containing(scenario.time()),
        scenario.date()
    );
}

#[test]
fn the_time_zone_changes_what_is_read_and_not_the_instant() {
    let mut scenario = scenario();
    let before = scenario.clone();
    assert_eq!(scenario.clock(), "04:00 UTC");
    scenario.zone = Zone::Offset(chrono::FixedOffset::west_opt(3 * 3600).unwrap());
    assert_eq!(scenario.clock(), "01:00 UTC-03:00");
    assert_eq!(scenario.sky_request(), before.sky_request());
    assert_eq!(scenario.series_key(), before.series_key());
    assert_eq!(scenario.windows_key(), before.windows_key());
}

#[test]
fn moving_the_site_keeps_the_night_and_the_local_hour() {
    let mut scenario = scenario();
    scenario.set_site(Site {
        name: "CTAO North".into(),
        longitude: -17.892,
        latitude: 28.762,
        height_m: 2147.0,
    });
    assert_eq!(scenario.date().to_string(), "2026-12-23");
    assert_eq!(
        scenario.site.night_containing(scenario.time()),
        scenario.date()
    );
}

#[test]
fn leaving_solo_restores_the_previous_selection() {
    let mut scenario = scenario();
    scenario.toggle(Component::Moonlight);
    let before = scenario.shown();
    scenario.toggle_solo(Component::Airglow);
    assert_eq!(scenario.shown(), ComponentSet::only(Component::Airglow));
    scenario.toggle(Component::Zodiacal);
    assert_eq!(scenario.shown(), before);
    scenario.toggle_solo(Component::Airglow);
    scenario.toggle_solo(Component::Airglow);
    assert_eq!(scenario.shown(), before);
}

#[test]
fn hiding_a_component_never_asks_for_new_model_values() {
    let mut scenario = scenario();
    let (sky, series) = (scenario.sky_request(), scenario.series_key());
    scenario.toggle(Component::Moonlight);
    scenario.toggle_solo(Component::Airglow);
    assert_eq!(scenario.sky_request(), sky);
    assert_eq!(scenario.series_key(), series);
    assert_ne!(
        scenario.windows_key().enabled,
        ComponentSet::all_available()
    );
}

#[test]
fn tonight_is_the_coming_night_once_the_sun_is_up() {
    let mut scenario = scenario();
    // 14:00 UTC is mid-morning in Chile: the night of the 22nd is over.
    scenario.go_to_tonight("2026-12-23T14:00:00Z".parse().unwrap());
    assert_eq!(scenario.date().to_string(), "2026-12-23");
    // 05:00 UTC is still dark, so the night in progress and that very moment.
    scenario.go_to_tonight("2026-12-23T05:00:00Z".parse().unwrap());
    assert_eq!(scenario.date().to_string(), "2026-12-22");
    assert_eq!(scenario.time().to_rfc3339(), "2026-12-23T05:00:00+00:00");
}

#[test]
fn the_night_stays_where_the_sky_can_be_computed() {
    let nights = supported_nights();
    let (first, last) = (*nights.start(), *nights.end());
    let mut scenario = scenario();
    scenario.set_date(last);
    scenario.step_night(1);
    assert_eq!(scenario.date(), last);
    scenario.set_time("2099-06-01T04:00:00Z".parse().unwrap());
    assert_eq!(scenario.date(), last);
    assert_eq!(scenario.site.night_containing(scenario.time()), last);
    scenario.set_date(NaiveDate::from_ymd_opt(1950, 1, 1).unwrap());
    assert_eq!(scenario.date(), first);
    // A computer whose clock is wrong must still open the application.
    scenario.go_to_tonight("2099-06-01T04:00:00Z".parse().unwrap());
    assert_eq!(scenario.date(), last);
}

#[test]
fn the_first_and_last_nights_can_be_computed_everywhere() {
    let nights = supported_nights();
    let evaluator = nsb::NsbEvaluator::new().unwrap();
    for (night, longitude) in [(nights.start(), 180.0), (nights.end(), -180.0)] {
        let site = Site {
            name: "Date line".into(),
            longitude,
            latitude: 0.0,
            height_m: 0.0,
        };
        for hours in [0, 12, 24] {
            let time = site.noon_before_night(*night) + Duration::hours(hours);
            let zenith = nsb::HorizontalTarget::new(90.0 * nsb::DEG, 0.0 * nsb::DEG);
            let query =
                nsb::PointQuery::new(site.observer(), crate::model::library_time(time), zenith);
            evaluator.evaluate(&query).unwrap();
        }
    }
}
