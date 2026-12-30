// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Instants that NSB cannot place on the sky give an error, never a panic.

use chrono::{DateTime, Datelike, Duration, TimeZone, Utc};
use nsb::components::starlight::StarlightMap;
use nsb::solar_activity::{resolve_f107, SolarActivitySource};
use nsb::units::length::Nanometers;
use nsb::units::radiometry::PhotonsPerSquareCentimeterNanosecondSteradian as BandRadiance;
use nsb::{
    ComponentMask, HorizontalTarget, NsbError, NsbEvaluator, NsbModelConfig, Observer, PointQuery,
    StarlightProduct, TargetDirection, ThresholdQuery, DEG,
};
use siderust::catalogs::observatories::{EL_PARANAL, ROQUE_DE_LOS_MUCHACHOS};
use siderust::qtty::{Meters, Seconds};
use tempoch::{Period, Time, TimeContext, DELTA_T_PREDICTION_HORIZON_MJD, UTC};

mod common;

const COMPONENTS: [ComponentMask; 4] = [
    ComponentMask::ZODIACAL,
    ComponentMask::STARLIGHT,
    ComponentMask::AIRGLOW,
    ComponentMask::MOON,
];

fn instant(civil: DateTime<Utc>) -> Time<UTC> {
    // Allow dates before 1961, so that NSB is the one that has to refuse them.
    let context = TimeContext::new().allow_pre_definition_utc();
    Time::<UTC>::try_from_chrono_with(civil, &context).unwrap()
}

fn civil(year: i32, month: u32, day: u32, hour: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(year, month, day, hour, 0, 0).unwrap()
}

/// Midnight UTC at the end of the built-in UT1 predictions.
fn end_of_predictions() -> DateTime<Utc> {
    civil(1858, 11, 17, 0) + Duration::days(DELTA_T_PREDICTION_HORIZON_MJD.value() as i64)
}

fn evaluator() -> NsbEvaluator {
    let map = StarlightMap::from_csv_str(
        include_str!("data/starlight_fixture_map.csv"),
        common::starlight_test_provenance(),
    )
    .unwrap();
    NsbEvaluator::with_config(
        NsbModelConfig::generic_clear_sky()
            .with_starlight_product(StarlightProduct::with_experimental_map(map)),
    )
    .unwrap()
}

fn near_zenith() -> HorizontalTarget {
    HorizontalTarget::new(80.0 * DEG, 10.0 * DEG)
}

fn is_out_of_range<T: std::fmt::Debug>(result: nsb::Result<T>) -> bool {
    matches!(result, Err(NsbError::OutOfRange(_)))
}

#[test]
fn queries_beyond_the_ut1_predictions_are_refused() {
    let evaluator = evaluator();
    let band = [Nanometers::new(400.0), Nanometers::new(500.0)];
    for days in [-1, 1, 4000] {
        let time = instant(end_of_predictions() + Duration::days(days));
        for components in COMPONENTS {
            let query = PointQuery::new(EL_PARANAL.geodetic(), time, near_zenith())
                .with_components(components);
            let case = format!("{days} days after the end, {components:?}");
            assert!(is_out_of_range(evaluator.evaluate(&query)), "{case}");
            let in_band = evaluator.integrate_band(&query, band[0], band[1]);
            assert!(is_out_of_range(in_band), "{case}, band");
        }
        let direction = TargetDirection::from(near_zenith());
        let resolved = direction.resolve(EL_PARANAL.geodetic(), time);
        assert!(is_out_of_range(resolved), "{days} days after the end");
    }
}

#[test]
fn searches_beyond_the_ut1_predictions_are_refused() {
    let query = nights(end_of_predictions() - Duration::days(8), 9);
    assert!(is_out_of_range(evaluator().periods_below_threshold(&query)));
}

#[test]
fn airglow_refuses_instants_without_a_utc_calendar_date() {
    let evaluator = evaluator();
    for civil in [civil(1955, 6, 1, 4), civil(1960, 12, 31, 23)] {
        let time = instant(civil);
        let query = PointQuery::new(EL_PARANAL.geodetic(), time, near_zenith())
            .with_components(ComponentMask::AIRGLOW);
        assert!(is_out_of_range(evaluator.evaluate(&query)), "{civil}");
        let solar_activity = resolve_f107(time, &SolarActivitySource::Automatic);
        assert!(is_out_of_range(solar_activity), "{civil}, F10.7");
    }
}

#[test]
fn both_ends_of_the_supported_range_can_be_evaluated() {
    let evaluator = evaluator();
    let last_night = end_of_predictions() - Duration::hours(3 * 24 + 20);
    // The night of the South Pole lasts more than two months. One instant of the
    // last June must not need its end.
    let south_pole = Observer::new(0.0 * DEG, -90.0 * DEG, Meters::new(2835.0));
    let june = civil((last_night - Duration::days(171)).year(), 6, 21, 4);
    for (observer, civil) in [
        (EL_PARANAL.geodetic(), civil(1961, 1, 1, 4)),
        (EL_PARANAL.geodetic(), last_night),
        (south_pole, june),
    ] {
        for components in COMPONENTS {
            let query = PointQuery::new(observer, instant(civil), near_zenith())
                .with_components(components);
            let radiance = evaluator.evaluate(&query).unwrap().integrated.value();
            let is_lit = radiance > 0.0 || components == ComponentMask::MOON;
            assert!(radiance.is_finite() && is_lit, "{civil} {components:?}");
        }
    }
    let noon = last_night + Duration::hours(12);
    let query = nights(noon - Duration::days(7), 7);
    let found = evaluator.periods_below_threshold(&query).unwrap().periods;
    assert_eq!(found.len(), 7, "one dark period per night");
}

/// Until 1972 UTC took steps at some midnights. No instant inside one has a calendar date.
#[test]
fn a_night_with_a_step_of_early_utc_can_be_evaluated() {
    let evaluator = evaluator();
    let site = ROQUE_DE_LOS_MUCHACHOS.geodetic();
    for midnight in [civil(1965, 3, 1, 0), civil(1972, 1, 1, 0)] {
        let inside = instant(midnight) - Seconds::new(0.05);
        let query = PointQuery::new(site, inside, near_zenith());
        assert!(evaluator.evaluate(&query).is_ok(), "{midnight}");
        let mut night = nights(midnight - Duration::hours(12), 1);
        night.observer = site;
        let found = evaluator.periods_below_threshold(&night).unwrap();
        assert!(!found.periods.is_empty(), "{midnight}");
    }
}

fn nights(start: DateTime<Utc>, days: i64) -> ThresholdQuery {
    ThresholdQuery::new(
        EL_PARANAL.geodetic(),
        near_zenith(),
        Period::new(instant(start), instant(start + Duration::days(days))),
        BandRadiance::new(10.0),
    )
}
