// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
use super::{
    bounds::BoundOutcome,
    discovery::{self, Limits},
    filters, intervals as scan, prepare, threshold,
};
use crate::units::radiometry::PhotonsPerSquareCentimeterNanosecondSteradian as Radiance;
use crate::{ComponentMask, MoonlightModel, NsbEvaluator, Target, ThresholdQuery, DEG};
use siderust::qtty::{Days, Seconds};
use siderust::time::{Interval, ModifiedJulianDate as Mjd};
use tempoch::{Period, Time, UTC};

fn extent() -> Interval<Mjd> {
    Interval::new(Mjd::new(60_000.0), Mjd::new(60_000.0 + 600.0 / 86400.0))
}
fn seconds(t: Mjd) -> f64 {
    (t.raw().value() - 60_000.0) * 86400.0
}

#[test]
fn adaptive_resolves_close_pair_that_600_second_scan_misses() {
    let w = extent();
    let f = |t| Ok(Radiance::new(1.0 - (seconds(t) - 271.25).powi(2) / 4.0));
    let old = super::reference_scan::above_threshold_periods(
        w,
        Days::new(600.0 / 86400.0),
        &f,
        Radiance::new(0.5),
    )
    .unwrap();
    assert!(old.is_empty());
    let (out, cost) = discovery::search(
        w,
        Radiance::new(0.5),
        f,
        BoundOutcome::Unsupported,
        Limits::default(),
    )
    .unwrap();
    assert_eq!(out.len(), 2);
    let width = 2.0_f64.sqrt();
    assert!((seconds(out[0].end) - (271.25 - width)).abs() <= 0.1);
    assert!((seconds(out[1].start) - (271.25 + width)).abs() <= 0.1);
    assert!(seconds(out[0].end) <= 271.25 - width);
    assert!(seconds(out[1].start) >= 271.25 + width);
    assert!(cost.refinements >= 2 && cost.extrema >= 1);
}

#[test]
fn adaptive_subdivision_finds_narrow_grazing_excursion_of_smooth_peak() {
    let f = |t| {
        Ok(Radiance::new(
            (-(seconds(t) - 271.25).powi(2) / 10_000.0).exp(),
        ))
    };
    let threshold = Radiance::new(0.9999);
    assert!(super::reference_scan::above_threshold_periods(
        extent(),
        Days::new(600.0 / 86400.0),
        &f,
        threshold
    )
    .unwrap()
    .is_empty());
    let (out, cost) = discovery::search(
        extent(),
        threshold,
        f,
        BoundOutcome::Unsupported,
        Limits::default(),
    )
    .unwrap();
    assert_eq!(out.len(), 2);
    let half = (-10_000.0 * 0.9999_f64.ln()).sqrt();
    assert!((seconds(out[0].end) - (271.25 - half)).abs() <= 0.1);
    assert!((seconds(out[1].start) - (271.25 + half)).abs() <= 0.1);
    assert!(cost.subdivisions > 0);
}

/// The probes that mark the cuts can miss a short visit to a cell of a map.
#[test]
fn adaptive_locates_jumps_that_no_cut_marks() {
    // The radiance is 0.4 and has another value from 195 to 290 seconds.
    let search = |inside: f64, limit: f64| {
        let radiance = |t| {
            let inside = (195.0..290.0).contains(&seconds(t)).then_some(inside);
            Ok(Radiance::new(
                inside.unwrap_or(0.4) + 1e-6 * seconds(t).sin(),
            ))
        };
        let (limit, limits) = (Radiance::new(limit), Limits::default());
        let (periods, _) =
            discovery::search(extent(), limit, radiance, BoundOutcome::Unsupported, limits)
                .unwrap();
        periods
            .into_iter()
            .map(|p| [p.start, p.end].map(seconds))
            .collect::<Vec<_>>()
    };
    let [[start, set], [rise, end]] = search(0.6, 0.5)[..] else {
        panic!("the brighter visit must split the window")
    };
    assert!(start == 0.0 && (194.9..195.0).contains(&set));
    assert!((290.0..=290.1).contains(&rise) && end == seconds(extent().end));

    let [[start, end]] = search(0.3, 0.35)[..] else {
        panic!("only the darker visit is accepted")
    };
    assert!((195.0..=195.1).contains(&start) && (289.9..290.0).contains(&end));

    assert_eq!(search(0.45, 0.5).len(), 1, "both values are accepted");
    assert!(search(0.45, 0.35).is_empty(), "both values are rejected");
}

#[test]
fn adaptive_extrema_flat_equality_and_multiple_events() {
    let w = extent();
    for (peak, expected) in [(0.50000001, 2), (0.49999999, 1)] {
        let f = |t| Ok(Radiance::new(peak - (seconds(t) - 271.25).powi(2) * 1e-5));
        let (out, _) = discovery::search(
            w,
            Radiance::new(0.5),
            f,
            BoundOutcome::Unsupported,
            Limits::default(),
        )
        .unwrap();
        assert_eq!(out.len(), expected, "peak {peak}");
    }
    let tangent = |t| Ok(Radiance::new(0.5 - (seconds(t) - 271.25).powi(2) * 1e-5));
    let error = discovery::search(
        w,
        Radiance::new(0.5),
        tangent,
        BoundOutcome::Unsupported,
        Limits::default(),
    )
    .unwrap_err();
    assert!(error.to_string().contains("extremum indistinguishable"));
    let (flat, _) = discovery::search(
        w,
        Radiance::new(0.5),
        |_| Ok(Radiance::new(0.5)),
        BoundOutcome::Unsupported,
        Limits::default(),
    )
    .unwrap();
    assert_eq!(flat, vec![w]);
    let f = |t| {
        let x = seconds(t) / 600.0;
        Ok(Radiance::new(
            (x - 0.13) * (x - 0.17) * (x - 0.63) * (x - 0.67),
        ))
    };
    let (out, _) = discovery::search(
        w,
        Radiance::new(0.0),
        f,
        BoundOutcome::Unsupported,
        Limits::default(),
    )
    .unwrap();
    assert_eq!(out.len(), 2);
    for (p, (a, b)) in out.iter().zip([(78.0, 102.0), (378.0, 402.0)]) {
        assert!((seconds(p.start) - a).abs() <= 0.1);
        assert!((seconds(p.end) - b).abs() <= 0.1);
    }
}

#[test]
fn adaptive_errors_and_budget_exhaustion_return_no_partial_schedule() {
    // Relative time coordinates resolve adjacent absolute-MJD floats. Only
    // genuinely collapsed local nodes must fail, rather than imposing the
    // former absolute-MJD resolution on the higher-precision upstream type.
    let origin = Mjd::new(0.0);
    let adjacent = Interval::new(origin, origin + Days::new(f64::from_bits(1)));
    assert!(discovery::search(
        adjacent,
        Radiance::new(0.5),
        |_| Ok(Radiance::new(0.0)),
        BoundOutcome::Unsupported,
        Limits::default()
    )
    .unwrap_err()
    .to_string()
    .contains("fitting nodes collapse"));
    for limits in [
        Limits {
            exact: 0,
            ..Limits::default()
        },
        Limits {
            fits: 0,
            ..Limits::default()
        },
        Limits {
            depth: 0,
            ..Limits::default()
        },
    ] {
        let w = if limits.depth == 0 {
            Interval::new(Mjd::new(60000.0), Mjd::new(60001.0))
        } else {
            extent()
        };
        assert!(discovery::search(
            w,
            Radiance::new(0.5),
            |_| Ok(Radiance::new(0.0)),
            BoundOutcome::Unsupported,
            limits
        )
        .is_err());
    }
    assert!(discovery::search(
        extent(),
        Radiance::new(0.5),
        |_| Ok(Radiance::new(f64::NAN)),
        BoundOutcome::Unsupported,
        Limits::default()
    )
    .is_err());
    let failure = discovery::search(
        extent(),
        Radiance::new(0.5),
        |_| Err(crate::NsbError::OutOfRange("physical failure".into())),
        BoundOutcome::Unsupported,
        Limits::default(),
    )
    .unwrap_err();
    assert!(failure.to_string().contains("physical failure"));
}

fn query(bits: u8) -> ThresholdQuery {
    let start = Time::<UTC>::from_chrono(
        "2026-01-03T00:00:00Z"
            .parse::<chrono::DateTime<chrono::Utc>>()
            .unwrap(),
    );
    ThresholdQuery::new(
        siderust::catalogs::observatories::EL_PARANAL.geodetic(),
        Target::new(83.6331 * DEG, 22.0145 * DEG),
        Period::new(start, start + Seconds::new(86400.0)),
        Radiance::new(0.25),
    )
    .with_components(ComponentMask::from_bits(bits).unwrap())
    .with_target_altitude_floor(Some(crate::units::angular::Degrees::new(20.0)))
}

pub(super) fn reference(
    evaluator: &NsbEvaluator,
    prepared: &super::types::PreparedThresholdQuery,
    query: &ThresholdQuery,
    step: f64,
) -> Vec<Interval<Mjd>> {
    let mut out = Vec::new();
    for w in super::filters::threshold_windows(prepared).unwrap() {
        let above = super::reference_scan::above_threshold_periods_precise(
            w,
            Days::new(step / 86400.0),
            &|t| threshold::evaluate_integrated(evaluator, prepared, t),
            query.threshold,
        )
        .unwrap();
        out.extend(super::reference_scan::complement_periods(w, &above));
    }
    Interval::normalize(&out)
}

pub(super) fn assert_matches(actual: &[Interval<Mjd>], reference: &[Interval<Mjd>], label: &str) {
    if actual.len() != reference.len() && actual.len() < 10 && reference.len() < 10 {
        eprintln!(
            "{label}: adaptive {:?}; reference {:?}",
            actual
                .iter()
                .map(|w| (w.start.raw().value(), w.end.raw().value()))
                .collect::<Vec<_>>(),
            reference
                .iter()
                .map(|w| (w.start.raw().value(), w.end.raw().value()))
                .collect::<Vec<_>>()
        );
    }
    assert_eq!(actual.len(), reference.len(), "period count {label}");
    for (a, b) in actual.iter().zip(reference) {
        // Legacy/fine scanner uses 0.864 s midpoint roots; adaptive uses an
        // accepted-side 0.1 s bracket. Their combined maximum discrepancy is
        // 0.432+0.1 s. Never relax this to hide discovery differences.
        for (x, y) in [(a.start, b.start), (a.end, b.end)] {
            assert!(
                (x.raw().value() - y.raw().value()).abs() * 86400.0 <= 0.533,
                "boundary {label}: {x:?} vs {y:?}"
            );
        }
    }
}

#[test]
fn real_adaptive_all_masks_both_moon_models_match_fine_reference() {
    for moon in [
        MoonlightModel::KrisciunasSchaefer1991,
        MoonlightModel::Jones2013Spectral,
    ] {
        let evaluator = super::test_fixtures::evaluator_with_moon(false, true, moon);
        for bits in 0..=15 {
            let q = query(bits);
            let context = evaluator.prepare_site_window_context(&q).unwrap();
            let prepared = prepare::prepare_target_threshold(&evaluator, &context, &q).unwrap();
            let fine = reference(&evaluator, &prepared, &q, 30.0);
            let coarse = reference(&evaluator, &prepared, &q, 600.0);
            let result = evaluator
                .periods_below_threshold_adaptive_with_context(&context, &q)
                .unwrap_or_else(|e| panic!("mask {bits}, model {moon:?}: {e}"));
            let actual: Vec<_> = result
                .periods
                .iter()
                .copied()
                .map(scan::utc_period_to_tt_mjd)
                .collect();
            assert_matches(
                &actual,
                &fine,
                &format!("mask {bits}, model {moon:?}, fine"),
            );
            assert_matches(
                &actual,
                &coarse,
                &format!("mask {bits}, model {moon:?}, coarse"),
            );
            if bits == ComponentMask::ALL.bits() {
                assert!(!prepared.candidate_windows.is_empty());
            }
        }
    }
}

#[test]
fn adaptive_context_and_parallel_determinism() {
    let evaluator = super::test_fixtures::continuum_default_evaluator();
    let q = query(ComponentMask::ALL.bits());
    let context = evaluator.prepare_site_window_context(&q).unwrap();
    let direct = evaluator.periods_below_threshold_adaptive(&q).unwrap();
    for threads in [1, 2, 4] {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        let actual = pool
            .install(|| evaluator.periods_below_threshold_adaptive_with_context(&context, &q))
            .unwrap();
        assert_eq!(direct.periods, actual.periods);
        assert_eq!(
            evaluator.periods_below_threshold(&q).unwrap().periods,
            direct.periods
        );
        assert_eq!(
            evaluator
                .periods_below_threshold_with_context(&context, &q)
                .unwrap()
                .periods,
            direct.periods
        );
    }
    let other = super::test_fixtures::continuum_default_evaluator();
    assert!(other
        .periods_below_threshold_adaptive_with_context(&context, &q)
        .is_err());
    let empty = query(0);
    assert!(evaluator.periods_below_threshold_certified(&empty).is_ok());
}

#[test]
fn adaptive_f107_issuance_and_local_month_regimes_are_partitioned() {
    use crate::solar_activity::{resolve_f107, F107Store};
    let store=F107Store::from_json_str(r#"{
      "schema_version":1,"dataset_id":"adaptive-test","snapshot_id":"test","convention":"test","climatology_sfu":129.20671119074768,
      "retrieved_at_utc":"2026-08-27T02:30:00Z",
      "records":[{"date":"2026-08-01","value_sfu":220.0,"kind":"forecast","provider":"noaa-swpc","product":"predicted-solar-cycle","retrieved_at_utc":"2026-08-27T02:30:00Z","valid_from":"2026-08-01","valid_through":"2026-08-31","cadence":"monthly"}]
    }"#).unwrap();
    let config = crate::NsbModelConfig::generic_clear_sky()
        .with_airglow_model(crate::AirglowModel::ParanalPalaceV1)
        .with_f107_store(std::sync::Arc::new(store));
    let evaluator = NsbEvaluator::with_config(config.clone()).unwrap();
    let instant =
        |s: &str| Time::<UTC>::from_chrono(s.parse::<chrono::DateTime<chrono::Utc>>().unwrap());
    let transition = instant("2026-08-27T02:30:00Z");
    assert_ne!(
        resolve_f107(transition - Seconds::new(1.0), config.solar_activity())
            .unwrap()
            .value,
        resolve_f107(transition + Seconds::new(1.0), config.solar_activity())
            .unwrap()
            .value
    );
    let mut q = query(ComponentMask::AIRGLOW.bits());
    q.target = Target::new(266.41683 * DEG, -29.00781 * DEG).into();
    q.window = Period::new(
        instant("2026-08-27T01:00:00Z"),
        instant("2026-08-27T06:00:00Z"),
    );
    let context = evaluator.prepare_site_window_context(&q).unwrap();
    let p = prepare::prepare_target_threshold(&evaluator, &context, &q).unwrap();
    let cuts = filters::adaptive_threshold_windows(&evaluator, &p).unwrap();
    let t = scan::utc_time_to_tt_mjd(transition);
    assert!(cuts.iter().any(|w| w.start == t));
    q.threshold = Radiance::new(
        (threshold::evaluate_integrated(
            &evaluator,
            &p,
            scan::utc_time_to_tt_mjd(transition - Seconds::new(1.0)),
        )
        .unwrap()
        .value()
            + threshold::evaluate_integrated(
                &evaluator,
                &p,
                scan::utc_time_to_tt_mjd(transition + Seconds::new(1.0)),
            )
            .unwrap()
            .value())
            * 0.5,
    );
    let actual: Vec<_> = evaluator
        .periods_below_threshold_adaptive_with_context(&context, &q)
        .unwrap()
        .periods
        .into_iter()
        .map(scan::utc_period_to_tt_mjd)
        .collect();
    assert_matches(
        &actual,
        &reference(&evaluator, &p, &q, 5.0),
        "F10.7 retrieval jump",
    );
    q.window = Period::new(
        instant("2026-01-31T20:00:00Z"),
        instant("2026-02-02T12:00:00Z"),
    );
    q.sun_altitude_ceiling = None;
    q.target_altitude_floor = None;
    let context = evaluator.prepare_site_window_context(&q).unwrap();
    let p = prepare::prepare_target_threshold(&evaluator, &context, &q).unwrap();
    let cuts = filters::adaptive_threshold_windows(&evaluator, &p).unwrap();
    let midnight = scan::utc_time_to_tt_mjd(instant("2026-02-01T00:00:00Z"));
    assert!(cuts.iter().any(|w| w.start == midnight));
    let local = crate::components::airglow::temporal::palace_climatology_boundaries_for_window(
        p.tt_window,
        p.observer,
    )
    .unwrap();
    let nights = p.night_periods.as_ref().unwrap();
    for boundary in local
        .into_iter()
        .filter(|b| nights.iter().any(|n| n.start < *b && *b < n.end))
    {
        assert!(
            cuts.iter().any(|w| w.start == boundary),
            "PALACE local hour/month boundary missing"
        );
    }
}

/// The radiance `offset` after the extremum inside `w`: the maximum, or the minimum if
/// `sign` is -1.
fn radiance_near_extremum(
    evaluator: &NsbEvaluator,
    p: &super::types::PreparedThresholdQuery,
    w: Interval<Mjd>,
    sign: f64,
    offset: Seconds,
) -> Radiance {
    let value = |t: Mjd| threshold::evaluate_integrated(evaluator, p, t).unwrap();
    let (mut a, mut b) = (w.start, w.end);
    while b - a > Days::new(0.001 / 86400.0) {
        let third = (b - a) / 3.0;
        if sign * value(a + third).value() < sign * value(b - third).value() {
            a += third;
        } else {
            b -= third;
        }
    }
    value(a + offset)
}

#[test]
fn adaptive_zodiacal_corner_cells_and_reddening_boundaries_match_fine_scan() {
    use siderust::coordinates::{
        frames::EclipticMeanJ2000, spherical::Direction, transform::TransformFrame,
    };
    let evaluator = super::test_fixtures::continuum_default_evaluator();
    let start = Time::<UTC>::from_chrono(
        "2026-05-04T00:00:00Z"
            .parse::<chrono::DateTime<chrono::Utc>>()
            .unwrap(),
    );
    let mid = start + Seconds::new(1.5 * 86400.0);
    let sun = siderust::bodies::Sun::ecliptic_longitude_geocentric(
        mid.to::<tempoch::TT>().to::<tempoch::JD>(),
    )
    .value()
    .to_degrees();
    // Frozen thresholds, or the median. The beta=24 case has a sub-second excursion
    // near a maximum; a finer scan below must witness it and both boundaries.
    for (beta, delta, frozen_threshold, short_excursions) in [
        (5.0, 20.0, None, 0),
        (17.0, 25.0, None, 0),
        (24.0, 20.0, None, 1),
        (30.0, 30.0, None, 0),
        (0.0, 90.0, Some(0.07658000509545837), 0),
        (89.0, 180.0, None, 0),
    ] {
        let mut q = query(ComponentMask::ZODIACAL.bits());
        q.window = Period::new(start, start + Seconds::new(3.0 * 86400.0));
        q.sun_altitude_ceiling = None;
        let equatorial: Target =
            Direction::<EclipticMeanJ2000>::new((sun + delta) * DEG, beta * DEG).to_frame();
        q.target = equatorial.into();
        let context = evaluator.prepare_site_window_context(&q).unwrap();
        let p = prepare::prepare_target_threshold(&evaluator, &context, &q).unwrap();
        let windows = filters::adaptive_threshold_windows(&evaluator, &p).unwrap();
        let mut values = Vec::new();
        for w in &windows {
            values.push(
                threshold::evaluate_integrated(
                    &evaluator,
                    &p,
                    Mjd::new(w.start.raw().value() + w.length().value() * 0.5),
                )
                .unwrap()
                .value(),
            );
        }
        if values.is_empty() {
            continue;
        }
        values.sort_by(f64::total_cmp);
        q.threshold = if short_excursions > 0 {
            // The maximum of the second pass.
            radiance_near_extremum(&evaluator, &p, windows[1], 1.0, Seconds::new(0.4))
        } else {
            Radiance::new(frozen_threshold.unwrap_or(values[values.len() / 2]))
        };
        let initial = evaluator.periods_below_threshold_adaptive_with_context(&context, &q);
        let ambiguous = initial.is_err();
        if let Err(error) = initial {
            // This median sample coincides with the maximum to floating-point
            // radiance precision. A scan's no-crossing result cannot settle it.
            assert!(error.to_string().contains("extremum indistinguishable"));
        }
        for offset in if ambiguous {
            vec![-1e-6, 1e-6]
        } else {
            vec![0.0]
        } {
            let mut q = q.clone();
            q.threshold += Radiance::new(offset);
            let actual: Vec<_> = evaluator
                .periods_below_threshold_adaptive_with_context(&context, &q)
                .unwrap_or_else(|e| panic!("beta {beta}, delta {delta}, offset {offset}: {e}"))
                .periods
                .into_iter()
                .map(scan::utc_period_to_tt_mjd)
                .collect();
            let mut fine = reference(&evaluator, &p, &q, 10.0);
            if short_excursions > 0 && offset == 0.0 {
                let mut confirmed = 0;
                for pair in actual.windows(2) {
                    let a = pair[0].end.raw().value();
                    let b = pair[1].start.raw().value();
                    if (b - a) * 86400.0 < 2.0 {
                        // The 10 s reference misses a real sub-second excursion.
                        // Resolve it independently on a local grid. Near a maximum
                        // the rounding of the time moves a crossing by about 10 ms,
                        // and the margin of the edges by half a second.
                        let level = q.threshold * (1.0 - discovery::MARGIN);
                        let local =
                            Interval::new(Mjd::new(a - 1.0 / 86400.0), Mjd::new(b + 1.0 / 86400.0));
                        let above = super::reference_scan::above_threshold_periods(
                            local,
                            Days::new(0.05 / 86400.0),
                            &|t| threshold::evaluate_integrated(&evaluator, &p, t),
                            level,
                        )
                        .unwrap();
                        assert_eq!(
                            above.len(),
                            1,
                            "beta {beta}, delta {delta}, threshold {}, intervals {:?}",
                            q.threshold.value(),
                            above
                                .iter()
                                .map(|w| (
                                    w.start.raw().value(),
                                    w.end.raw().value(),
                                    (w.end - w.start).value() * 86400.0
                                ))
                                .collect::<Vec<_>>()
                        );
                        assert!((above[0].start.raw().value() - a).abs() * 86400.0 <= 0.1);
                        assert!((above[0].end.raw().value() - b).abs() * 86400.0 <= 0.1);
                        assert!(
                            threshold::evaluate_integrated(
                                &evaluator,
                                &p,
                                Mjd::new(a + (b - a) * 0.5)
                            )
                            .unwrap()
                                > q.threshold
                        );
                        fine = fine
                            .into_iter()
                            .flat_map(|w| super::reference_scan::complement_periods(w, &above))
                            .collect();
                        confirmed += 1;
                    }
                }
                assert_eq!(confirmed, short_excursions);
            }
            assert_matches(
                &actual,
                &fine,
                &format!("Zodiacal beta {beta}, delta {delta}, offset {offset}"),
            );
        }
    }
}

/// Noll extinction jumps by up to 0.5 % where the zodiacal light of a fixed
/// target crosses two brightness limits. Seasons that contain an uncut jump
/// used to fail as a whole.
/// Direct transmission has no jumps.
#[test]
fn adaptive_fixed_targets_cross_the_noll_extinction_jumps() {
    use crate::ZodiacalExtinction::{DirectRayleighMie, Noll2012Approx};
    let config =
        super::test_fixtures::evaluator_with_moon(false, false, MoonlightModel::Jones2013Spectral)
            .config()
            .clone();
    let evaluator = |extinction| {
        NsbEvaluator::with_config(config.clone().with_zodiacal_extinction(extinction)).unwrap()
    };
    for (ra, dec, start, evaluator) in [
        (
            326.187_448,
            -25.0,
            "2026-05-25T00:00:00Z",
            evaluator(Noll2012Approx),
        ),
        (
            241.202_976,
            -15.0,
            "2026-03-10T00:00:00Z",
            evaluator(Noll2012Approx),
        ),
        (
            326.187_448,
            -25.0,
            "2026-05-25T00:00:00Z",
            evaluator(DirectRayleighMie),
        ),
    ] {
        let mut q = query(ComponentMask::ZODIACAL.bits());
        q.target = Target::new(ra * DEG, dec * DEG).into();
        q.window.start =
            Time::<UTC>::from_chrono(start.parse::<chrono::DateTime<chrono::Utc>>().unwrap());
        q.window.end = q.window.start + Seconds::new(30.0 * 86400.0);
        let context = evaluator.prepare_site_window_context(&q).unwrap();
        let p = prepare::prepare_target_threshold(&evaluator, &context, &q).unwrap();
        let middle = p.candidate_windows[p.candidate_windows.len() / 2];
        q.threshold =
            threshold::evaluate_integrated(&evaluator, &p, middle.start + middle.length() * 0.5)
                .unwrap();
        let actual: Vec<_> = evaluator
            .periods_below_threshold_with_context(&context, &q)
            .unwrap_or_else(|error| panic!("RA {ra}, dec {dec}: {error}"))
            .periods
            .into_iter()
            .map(scan::utc_period_to_tt_mjd)
            .collect();
        let p = prepare::prepare_target_threshold(&evaluator, &context, &q).unwrap();
        let fine = reference(&evaluator, &p, &q, 60.0);
        assert!(!fine.is_empty());
        assert_matches(&actual, &fine, "Noll jump");
    }
}

#[test]
fn adaptive_moon_horizons_near_and_far_targets_without_visibility_filters() {
    use siderust::{
        coordinates::{
            cartesian, centers::Geocentric, frames::EquatorialMeanJ2000, transform::TransformFrame,
        },
        ephemeris::{Ephemeris, Vsop87Ephemeris},
    };
    for north in [false, true] {
        for moon in [
            MoonlightModel::KrisciunasSchaefer1991,
            MoonlightModel::Jones2013Spectral,
        ] {
            let evaluator = super::test_fixtures::evaluator_with_moon(north, false, moon);
            let mut q = query(ComponentMask::ALL.bits());
            if north {
                q.observer = siderust::coordinates::centers::Geodetic::new_raw(
                    crate::units::angular::Degrees::new(-17.892),
                    crate::units::angular::Degrees::new(28.762),
                    siderust::qtty::Meters::new(2200.0),
                );
            }
            q.sun_altitude_ceiling = None;
            q.target_altitude_floor = None;
            let mid = q.window.start + Seconds::new(3.0 * 3600.0);
            let position: cartesian::Position<
                Geocentric,
                EquatorialMeanJ2000,
                siderust::qtty::Kilometer,
            > = Vsop87Ephemeris::moon_geocentric(mid.to::<tempoch::TT>().to::<tempoch::JD>())
                .to_frame();
            let close = position.to_spherical().direction();
            for target in [close, Target::new(266.41683 * DEG, -29.00781 * DEG)] {
                q.target = target.into();
                let context = evaluator.prepare_site_window_context(&q).unwrap();
                let p = prepare::prepare_target_threshold(&evaluator, &context, &q).unwrap();
                let result = evaluator
                    .periods_below_threshold_adaptive_with_context(&context, &q)
                    .unwrap_or_else(|e| {
                        panic!("north {north}, model {moon:?}, target {target:?}: {e}")
                    });
                let actual: Vec<_> = result
                    .periods
                    .into_iter()
                    .map(scan::utc_period_to_tt_mjd)
                    .collect();
                super::discovery_bench::compare(
                    &evaluator,
                    &context,
                    &q,
                    &actual,
                    &reference(&evaluator, &p, &q, 30.0),
                    "unfiltered Moon/horizon",
                    false,
                );
            }
        }
    }
}

#[test]
fn adaptive_airglow_configured_profile_and_outside_night_validation() {
    use crate::components::airglow::{
        AirglowGeometryModel, AirglowWavelengthApplicability, ValidatedZenithDomain,
        VerticalEmissionProfile, VerticalEmissionProfileDefinition, VerticalProfileNormalization,
        VERTICAL_EMISSION_PROFILE_SCHEMA_VERSION,
    };
    use siderust::qtty::{Degrees, Kilometers, Nanometers};
    let geometry = |max| {
        AirglowGeometryModel::VerticalProfile(
            VerticalEmissionProfile::new(VerticalEmissionProfileDefinition {
                schema_version: VERTICAL_EMISSION_PROFILE_SCHEMA_VERSION,
                profile_id: "adaptive-test".into(),
                altitude_km: vec![
                    Kilometers::new(75.0),
                    Kilometers::new(90.0),
                    Kilometers::new(110.0),
                ],
                relative_emissivity: vec![0.0, 1.0, 0.0],
                normalization: VerticalProfileNormalization::UnitVerticalIntegral,
                wavelength: AirglowWavelengthApplicability {
                    min: Nanometers::new(300.0),
                    max: Nanometers::new(650.0),
                    band: "test".into(),
                },
                assumptions: "synthetic profile".into(),
                provenance: "test".into(),
                license: "test".into(),
                validated_zenith: ValidatedZenithDomain {
                    min: Degrees::new(0.0),
                    max: Degrees::new(max),
                },
            })
            .unwrap(),
        )
    };
    let evaluator = NsbEvaluator::with_config(
        crate::NsbModelConfig::generic_clear_sky()
            .with_airglow_model(crate::AirglowModel::ParanalPalaceV1)
            .with_airglow_geometry(geometry(90.0)),
    )
    .unwrap();
    let mut q = query(ComponentMask::AIRGLOW.bits());
    q.window.start = Time::<UTC>::from_chrono(
        "2026-09-04T01:00:00Z"
            .parse::<chrono::DateTime<chrono::Utc>>()
            .unwrap(),
    );
    q.window.end = q.window.start + Seconds::new(3.0 * 3600.0);
    q.target = Target::new(266.41683 * DEG, -29.00781 * DEG).into();
    let context = evaluator.prepare_site_window_context(&q).unwrap();
    let p = prepare::prepare_target_threshold(&evaluator, &context, &q).unwrap();
    let actual: Vec<_> = evaluator
        .periods_below_threshold_adaptive_with_context(&context, &q)
        .unwrap()
        .periods
        .into_iter()
        .map(scan::utc_period_to_tt_mjd)
        .collect();
    assert_matches(
        &actual,
        &reference(&evaluator, &p, &q, 30.0),
        "configured vertical Airglow profile",
    );
    let restricted = NsbEvaluator::with_config(
        crate::NsbModelConfig::generic_clear_sky()
            .with_airglow_model(crate::AirglowModel::ParanalPalaceV1)
            .with_airglow_geometry(geometry(80.0)),
    )
    .unwrap();
    q.window.start = Time::<UTC>::from_chrono(
        "2026-01-03T01:00:00Z"
            .parse::<chrono::DateTime<chrono::Utc>>()
            .unwrap(),
    );
    q.window.end = q.window.start + Seconds::new(3600.0);
    q.sun_altitude_ceiling = None;
    q.target_altitude_floor = None;
    q.threshold = Radiance::new(1e6);
    q.target = Target::new(266.41683 * DEG, -29.00781 * DEG).into();
    let restricted_context = restricted.prepare_site_window_context(&q).unwrap();
    let restricted_prepared =
        prepare::prepare_target_threshold(&restricted, &restricted_context, &q).unwrap();
    let physical_error = threshold::evaluate_integrated(
        &restricted,
        &restricted_prepared,
        scan::utc_time_to_tt_mjd(q.window.start + Seconds::new(1800.0)),
    )
    .unwrap_err();
    let error = restricted.periods_below_threshold_adaptive(&q).unwrap_err();
    assert_eq!(error.to_string(), physical_error.to_string());
    // Outside-night zero still resolves and validates F10.7; no bound/fit may
    // bypass the existing invalid-source error merely because radiance is zero.
    let invalid = NsbEvaluator::with_config(
        crate::NsbModelConfig::generic_clear_sky()
            .with_airglow_model(crate::AirglowModel::ParanalPalaceV1)
            .with_solar_radio_flux(crate::units::SolarFluxUnits::new(-1.0)),
    )
    .unwrap();
    q.window.start = Time::<UTC>::from_chrono(
        "2026-01-03T12:00:00Z"
            .parse::<chrono::DateTime<chrono::Utc>>()
            .unwrap(),
    );
    q.window.end = q.window.start + Seconds::new(3600.0);
    assert!(invalid.periods_below_threshold_adaptive(&q).is_err());
}

/// Compact, C-infinity pulse: original degree-four checks all see exact zero.
/// The 600 s scanner witnesses the peak. This is a finite regression corpus,
/// not a completeness theorem for arbitrary compactly supported functions.
#[test]
fn adaptive_retains_scan_witness_hidden_from_original_fit_nodes() {
    let w: Interval<Mjd> = Interval::new(Mjd::new(60_000.0), Mjd::new(60_000.25));
    for center in [7200.0, 14_400.0, 6_667.018_930_457] {
        let f = |t| {
            let x = (seconds(t) - center) / 200.0;
            Ok(Radiance::new(if x.abs() < 1.0 {
                (1.0 - 1.0 / (1.0 - x * x)).exp()
            } else {
                0.0
            }))
        };
        // Reproduce the old node blindness explicitly, independently of search.
        for i in [0, 1, 2, 4, 6, 7, 8] {
            let x = (std::f64::consts::PI * i as f64 / 8.0).cos();
            let t = Mjd::new(w.start.raw().value() + 0.25 * (x + 1.0) * 0.5);
            assert_eq!(f(t).unwrap().value(), 0.0);
        }
        let old = super::reference_scan::above_threshold_periods(
            w,
            Days::new(600.0 / 86400.0),
            &f,
            Radiance::new(0.5),
        )
        .unwrap();
        assert_eq!(old.len(), 1, "legacy witness at {center}");
        let (out, _) = discovery::search(
            w,
            Radiance::new(0.5),
            f,
            BoundOutcome::Unsupported,
            Limits::default(),
        )
        .unwrap();
        assert_eq!(out.len(), 2, "hidden pulse at {center}");
        assert!(seconds(out[0].end) < center && seconds(out[1].start) > center);
    }
}

#[test]
fn adaptive_joint_band_contracts_both_thresholds_inward() {
    for decreasing in [false, true] {
        let f = |t| {
            Ok(Radiance::new(if decreasing {
                600.0 - seconds(t)
            } else {
                seconds(t)
            }))
        };
        for (minimum, maximum) in [(100.123456, 500.654321), (100.0, 100.02), (0.0, 600.0)] {
            let (periods, _) = discovery::search_band(
                extent(),
                Radiance::new(maximum),
                Some(Radiance::new(minimum)),
                f,
                BoundOutcome::Unsupported,
                Limits::default(),
            )
            .unwrap();
            // A band narrower than the crossing uncertainty may be omitted.
            if maximum - minimum > 0.2 {
                assert_eq!(periods.len(), 1);
            }
            for p in periods {
                for t in [
                    p.start,
                    p.end,
                    Mjd::new(p.start.raw().value() + p.length().value() * 0.5),
                ] {
                    let y = f(t).unwrap().value();
                    assert!(
                        y >= minimum && y <= maximum,
                        "band [{minimum}, {maximum}] at {}: {y}",
                        seconds(t)
                    );
                }
                let expected_start = if decreasing { 600.0 - maximum } else { minimum };
                let expected_end = if decreasing { 600.0 - minimum } else { maximum };
                assert!((seconds(p.start) - expected_start).abs() <= 0.1);
                assert!((seconds(p.end) - expected_end).abs() <= 0.1);
            }
        }
    }
    let (empty, _) = discovery::search_band(
        extent(),
        Radiance::new(200.0),
        Some(Radiance::new(200.0)),
        |t| Ok(Radiance::new(seconds(t))),
        BoundOutcome::Unsupported,
        Limits::default(),
    )
    .unwrap();
    assert!(
        empty.is_empty(),
        "isolated equality must not create positive duration"
    );
    let (equal, _) = discovery::search_band(
        extent(),
        Radiance::new(0.5),
        Some(Radiance::new(0.5)),
        |_| Ok(Radiance::new(0.5)),
        BoundOutcome::Unsupported,
        Limits::default(),
    )
    .unwrap();
    assert_eq!(equal, vec![extent()]);
}

#[test]
fn adaptive_joint_band_multiple_crossings_tangencies_and_jumps() {
    let f = |t| {
        Ok(Radiance::new(
            (seconds(t) * std::f64::consts::TAU / 300.0).sin(),
        ))
    };
    let (out, _) = discovery::search_band(
        extent(),
        Radiance::new(0.6),
        Some(Radiance::new(0.2)),
        f,
        BoundOutcome::Unsupported,
        Limits::default(),
    )
    .unwrap();
    assert_eq!(out.len(), 4);
    for p in out {
        for i in 0..=100 {
            let y = f(Mjd::new(
                p.start.raw().value() + p.length().value() * i as f64 / 100.0,
            ))
            .unwrap()
            .value();
            assert!((0.2..=0.6).contains(&y));
        }
    }
    let tangent = |t| Ok(Radiance::new(0.5 + (seconds(t) - 271.25).powi(2) * 1e-5));
    assert!(discovery::search_band(
        extent(),
        Radiance::new(5.0),
        Some(Radiance::new(0.5)),
        tangent,
        BoundOutcome::Unsupported,
        Limits::default()
    )
    .unwrap_err()
    .to_string()
    .contains("extremum indistinguishable"));
    // Physical discontinuities are partitioned first; include both one-sided
    // values at the join and never manufacture duration around a singleton.
    let jump = Mjd::new(60000.0 + 300.0 / 86400.0);
    let windows = [
        Interval::new(extent().start, jump),
        Interval::new(jump, extent().end),
    ];
    let (out, _) = discovery::search_windows(
        &windows,
        Radiance::new(0.75),
        Some(Radiance::new(0.25)),
        |t| Ok(Radiance::new(if t < jump { 0.0 } else { 0.5 })),
        |_| Ok(BoundOutcome::Unsupported),
        false,
    )
    .unwrap();
    assert_eq!(out.len(), 1);
    assert!(out[0].start >= jump);
}

#[test]
fn adaptive_query_budget_is_bounded_and_parallel_deterministic() {
    let windows: Vec<Interval<Mjd>> = (0..3000)
        .map(|i| {
            Interval::new(
                Mjd::new(60000.0 + i as f64 / 24.0),
                Mjd::new(60000.0 + (i + 1) as f64 / 24.0),
            )
        })
        .collect();
    let run = |threads| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap()
            .install(|| {
                discovery::search_windows(
                    &windows,
                    Radiance::new(0.5),
                    None,
                    |_| Ok(Radiance::new(0.25)),
                    |_| Ok(BoundOutcome::Unsupported),
                    false,
                )
                .unwrap()
            })
    };
    let a = run(1);
    let b = run(2);
    assert_eq!(a.0, b.0);
    assert_eq!(a.1.exact, b.1.exact);
    assert_eq!(a.1.fits, b.1.fits);
    assert!(a.1.exact <= 64 * windows.len() + 65536);
    assert!(a.1.peak_samples <= Limits::default().exact);
    let many = vec![extent(); 25_001];
    assert!(discovery::search_windows(
        &many,
        Radiance::new(0.5),
        None,
        |_| unreachable!(),
        |_| unreachable!(),
        false
    )
    .unwrap_err()
    .to_string()
    .contains("initial physical interval budget"));
}

#[test]
fn a_hard_interval_may_use_its_own_limits_in_full() {
    // Hours with thirty crossings need more fits than an equal share of the query would
    // give them. The other hours are dark.
    let search = |hours: usize, hard: usize| {
        let hour = |i: usize| Mjd::new(60_000.0 + i as f64 / 24.0);
        let windows: Vec<_> = (0..hours)
            .map(|i| Interval::new(hour(i), hour(i + 1)))
            .collect();
        discovery::search_windows(
            &windows,
            Radiance::new(0.5),
            None,
            |t| {
                let elapsed = (t.raw().value() - 60_000.0) * 24.0;
                let wave = (30.0 * std::f64::consts::PI * elapsed).sin();
                Ok(Radiance::new(if elapsed < hard as f64 {
                    0.5 + 0.25 * wave
                } else {
                    0.25
                }))
            },
            |_| Ok(BoundOutcome::Unsupported),
            false,
        )
    };
    let (periods, costs) = search(64, 1).unwrap();
    assert_eq!(periods.len(), 15);
    assert!(costs.fits > 64 + (4096 + 8 * 64) / 64, "{}", costs.fits);
    // The limits of the query still hold when every hour is hard.
    assert!(search(256, 256)
        .unwrap_err()
        .to_string()
        .contains("polynomial fit budget"));
}

#[test]
fn real_joint_band_all_masks_both_moon_models_have_no_sampled_false_positives() {
    for north in [false, true] {
        for moon in [
            MoonlightModel::KrisciunasSchaefer1991,
            MoonlightModel::Jones2013Spectral,
        ] {
            let evaluator = super::test_fixtures::evaluator_with_moon(north, true, moon);
            for bits in 0..=15 {
                let mut q = query(bits);
                if north {
                    q.observer = siderust::coordinates::centers::Geodetic::new_raw(
                        crate::units::angular::Degrees::new(-17.892),
                        crate::units::angular::Degrees::new(28.762),
                        siderust::qtty::Meters::new(2200.0),
                    );
                }
                let context = evaluator.prepare_site_window_context(&q).unwrap();
                let p = prepare::prepare_target_threshold(&evaluator, &context, &q).unwrap();
                let windows = filters::adaptive_threshold_windows(&evaluator, &p).unwrap();
                let mut values = Vec::new();
                for w in windows {
                    for u in [0.1, 0.3, 0.5, 0.7, 0.9] {
                        values.push(
                            threshold::evaluate_integrated(
                                &evaluator,
                                &p,
                                Mjd::new(w.start.raw().value() + w.length().value() * u),
                            )
                            .unwrap()
                            .value(),
                        );
                    }
                }
                if values.is_empty() {
                    continue;
                }
                values.sort_by(f64::total_cmp);
                let min = Radiance::new(values[values.len() / 3]);
                q.threshold = Radiance::new(values[values.len() * 2 / 3]);
                let out = evaluator
                    .periods_in_band_adaptive_with_context(&context, &q, min)
                    .unwrap_or_else(|e| panic!("north {north} moon {moon:?} mask {bits}: {e}"));
                for period in out.periods {
                    let tt = scan::utc_period_to_tt_mjd(period);
                    // Includes native UTC boundaries after inward TT projection.
                    for i in 0..=100 {
                        let t = if i == 0 {
                            tt.start
                        } else if i == 100 {
                            tt.end
                        } else {
                            tt.start + tt.length() * (i as f64 / 100.0)
                        };
                        let value = threshold::evaluate_integrated(&evaluator, &p, t).unwrap();
                        assert!(value >= min && value <= q.threshold, "false-positive north {north} moon {moon:?} bits {bits}: {value} outside [{min}, {}]", q.threshold);
                    }
                }
            }
        }
    }
}

#[test]
fn adaptive_split_precision_midnight_does_not_fragment_moon_down_periods() {
    for moon in [
        MoonlightModel::Jones2013Spectral,
        MoonlightModel::KrisciunasSchaefer1991,
    ] {
        let evaluator = super::test_fixtures::evaluator_with_moon(true, false, moon);
        let mut q = query(ComponentMask::MOON.bits());
        q.observer = siderust::coordinates::centers::Geodetic::new_raw(
            crate::units::angular::Degrees::new(-17.892),
            crate::units::angular::Degrees::new(28.762),
            siderust::qtty::Meters::new(2200.0),
        );
        q.window.start = Time::<UTC>::from_chrono(
            "2026-01-01T00:00:00Z"
                .parse::<chrono::DateTime<chrono::Utc>>()
                .unwrap(),
        );
        q.window.end = q.window.start + Seconds::new(30.0 * 86400.0);
        let context = evaluator.prepare_site_window_context(&q).unwrap();
        let p = prepare::prepare_target_threshold(&evaluator, &context, &q).unwrap();
        let actual: Vec<_> = evaluator
            .periods_below_threshold_adaptive_with_context(&context, &q)
            .unwrap()
            .periods
            .into_iter()
            .map(scan::utc_period_to_tt_mjd)
            .collect();
        let fine = reference(&evaluator, &p, &q, 30.0);
        super::discovery_bench::compare(
            &evaluator,
            &context,
            &q,
            &actual,
            &fine,
            "split precision Moon midnight",
            false,
        );
        // This accepted eight-hour period crosses UTC midnight and changes
        // from a fitted active-Moon piece to an exact Moon-down certificate.
        assert_eq!(
            actual
                .iter()
                .filter(|w| w.end.raw().value() > 61060.9 && w.start.raw().value() < 61061.1)
                .count(),
            1
        );
    }
}

#[test]
fn adaptive_adjacent_mjd_native_window_is_resolved_without_endpoint_rounding() {
    let w = Interval::new(Mjd::new(60000.0), Mjd::new(60000.0_f64.next_up()));
    let (periods, _) = discovery::search(
        w,
        Radiance::new(0.5),
        |_| Ok(Radiance::new(0.0)),
        BoundOutcome::Unsupported,
        Limits::default(),
    )
    .unwrap();
    assert_eq!(periods, vec![w]);
}

#[test]
fn adaptive_airglow_moon_resolves_ten_second_accepted_island_missed_by_scan30() {
    let evaluator =
        super::test_fixtures::evaluator_with_moon(true, false, MoonlightModel::Jones2013Spectral);
    let mut q = query(12);
    q.observer = siderust::coordinates::centers::Geodetic::new_raw(
        crate::units::angular::Degrees::new(-17.892),
        crate::units::angular::Degrees::new(28.762),
        siderust::qtty::Meters::new(2200.0),
    );
    q.target = Target::new(110.0 * DEG, -10.0 * DEG).into();
    let context = evaluator.prepare_site_window_context(&q).unwrap();
    let p = prepare::prepare_target_threshold(&evaluator, &context, &q).unwrap();
    // The sky is this dark for 10 s around a minimum, where the radiance changes by 6e-8.
    // The distance that a search keeps from its limit takes 0.04 s from each edge.
    let trough = Interval::new(Mjd::new(61043.065), Mjd::new(61043.066));
    q.threshold = radiance_near_extremum(&evaluator, &p, trough, -1.0, Seconds::new(5.0));
    let actual: Vec<_> = evaluator
        .periods_below_threshold_adaptive_with_context(&context, &q)
        .unwrap()
        .periods
        .into_iter()
        .map(scan::utc_period_to_tt_mjd)
        .collect();
    let fine = reference(&evaluator, &p, &q, 30.0);
    let island = actual
        .iter()
        .find(|w| w.start > trough.start && w.end < trough.end)
        .expect("corrected physical trough must be discovered");
    let (left, right) = (island.start, island.end);
    assert!((9.8..10.0).contains(&((right - left).value() * 86400.0)));
    assert!(fine.iter().all(|w| w.end <= left || w.start >= right));
    let local = Interval::new(left - Seconds::new(1.0), right + Seconds::new(1.0));
    let above = super::reference_scan::above_threshold_periods_precise(
        local,
        Days::new(0.001 / 86400.0),
        &|t| threshold::evaluate_integrated(&evaluator, &p, t),
        q.threshold,
    )
    .unwrap();
    let below = super::reference_scan::complement_periods(local, &above);
    // Rounding can repeat a crossing within milliseconds.
    assert!(below
        .windows(2)
        .all(|pair| (pair[1].start - pair[0].end).value() * 86400.0 <= 0.01));
    let (first, last) = (below.first().unwrap(), below.last().unwrap());
    assert!((first.start - left).value().abs() * 86400.0 <= 0.101);
    assert!((last.end - right).value().abs() * 86400.0 <= 0.101);
    for fraction in [0.0, 0.1, 0.5, 0.9, 1.0] {
        assert!(
            threshold::evaluate_integrated(&evaluator, &p, left + (right - left) * fraction)
                .unwrap()
                <= q.threshold
        );
    }
    let comparison = super::discovery_bench::compare(
        &evaluator,
        &context,
        &q,
        &actual,
        &fine,
        "PALACE/Jones 10 s accepted island",
        false,
    );
    assert_eq!(comparison.fine_missed_accepted_excursions, 1);
}

/// The value at the end of an hour of PALACE belongs to the next hour. A scan that takes it
/// there can miss that the sky was too bright just before.
#[test]
fn adaptive_rejects_eighty_seven_seconds_that_a_scan_accepts() {
    let evaluator =
        super::test_fixtures::evaluator_with_moon(false, false, MoonlightModel::Jones2013Spectral);
    let mut q =
        query((ComponentMask::ZODIACAL | ComponentMask::AIRGLOW | ComponentMask::MOON).bits());
    q.window.end = q.window.start + Seconds::new(6.0 * 86400.0);
    let context = evaluator.prepare_site_window_context(&q).unwrap();
    let p = prepare::prepare_target_threshold(&evaluator, &context, &q).unwrap();
    let f = |t| threshold::evaluate_integrated(&evaluator, &p, t);
    // The sky brightens until the change of hour, and then it drops.
    let too_bright = Seconds::new(87.6);
    let hour = filters::threshold_windows(&p)
        .unwrap()
        .into_iter()
        .filter(|w| ((w.length().value() * 86_400.0) - 3_600.0).abs() < 0.001)
        .find(|w| {
            let [start, late, next] = [too_bright, Seconds::new(0.01), Seconds::new(0.0)]
                .map(|before| f(w.end - before).unwrap());
            next < start && start < late
        })
        .unwrap();
    let start = hour.end - too_bright;
    q.threshold = f(start).unwrap();
    let actual: Vec<_> = evaluator
        .periods_below_threshold_adaptive_with_context(&context, &q)
        .unwrap()
        .periods
        .into_iter()
        .map(scan::utc_period_to_tt_mjd)
        .collect();
    // The last step of this scan is 90 s long. It keeps the convention of the old search.
    let mut coarse = Vec::new();
    for w in filters::threshold_windows(&p).unwrap() {
        let above = super::reference_scan::above_threshold_periods(
            w,
            Days::new(130.0 / 86400.0),
            &f,
            q.threshold,
        )
        .unwrap();
        coarse.extend(super::reference_scan::complement_periods(w, &above));
    }
    let coarse = Interval::normalize(&coarse);
    assert!(coarse
        .iter()
        .any(|period| period.start < start && hour.end < period.end));
    // The comparison looks at both edges of the rejected time in steps of 10 ms.
    let comparison = super::discovery_bench::compare(
        &evaluator,
        &context,
        &q,
        &actual,
        &coarse,
        "87 s before a change of hour",
        false,
    );
    assert_eq!(comparison.fine_missed_excursions, 1);
}

/// Export observed boundary errors rather than just the acceptance allowance.
/// The full normal tests retain their all-component assertions; this repeatable
/// seven-day export is deliberately separate from timing measurements.
#[test]
#[ignore = "release physical boundary accuracy export"]
fn physical_boundary_accuracy_reference() {
    for north in [false, true] {
        for moon in [
            MoonlightModel::Jones2013Spectral,
            MoonlightModel::KrisciunasSchaefer1991,
        ] {
            let evaluator = super::test_fixtures::evaluator_with_moon(north, true, moon);
            for bits in 0..=15 {
                let mut q = query(bits);
                if north {
                    q.observer = siderust::coordinates::centers::Geodetic::new_raw(
                        crate::units::angular::Degrees::new(-17.892),
                        crate::units::angular::Degrees::new(28.762),
                        siderust::qtty::Meters::new(2200.0),
                    );
                } else {
                    q.observer = siderust::coordinates::centers::Geodetic::new_raw(
                        crate::units::angular::Degrees::new(-70.31634444444444),
                        crate::units::angular::Degrees::new(-24.683427777777776),
                        siderust::qtty::Meters::new(2184.6),
                    );
                }
                q.window.start = Time::<UTC>::from_chrono(
                    "2026-01-03T00:00:00Z"
                        .parse::<chrono::DateTime<chrono::Utc>>()
                        .unwrap(),
                );
                q.window.end = q.window.start + Seconds::new(7.0 * 86400.0);
                let context = evaluator.prepare_site_window_context(&q).unwrap();
                let p = prepare::prepare_target_threshold(&evaluator, &context, &q).unwrap();
                if bits & ComponentMask::STARLIGHT.bits() != 0
                    && bits != ComponentMask::STARLIGHT.bits()
                {
                    q.threshold += match p.starlight {
                        super::types::PreparedStarlight::Constant(v) => v,
                        super::types::PreparedStarlight::Propagated { source, .. } => source,
                        _ => panic!("expected one starlight map value"),
                    };
                }
                let actual: Vec<_> = evaluator
                    .periods_below_threshold_adaptive_with_context(&context, &q)
                    .unwrap()
                    .periods
                    .into_iter()
                    .map(scan::utc_period_to_tt_mjd)
                    .collect();
                for interval in &actual {
                    for time in [interval.start, interval.end] {
                        assert!(
                            threshold::evaluate_integrated(&evaluator, &p, time).unwrap()
                                <= q.threshold
                        );
                    }
                }
                let fine = reference(&evaluator, &p, &q, 30.0);
                let comparison = super::discovery_bench::compare(
                    &evaluator,
                    &context,
                    &q,
                    &actual,
                    &fine,
                    "physical accuracy export",
                    false,
                );
                let mut errors = Vec::new();
                let mut unpaired_reference_boundaries = 0;
                for period in &fine {
                    for (t, start) in [(period.start, true), (period.end, false)] {
                        let nearest = actual
                            .iter()
                            .map(|a| {
                                ((if start { a.start } else { a.end }) - t).value().abs() * 86400.0
                            })
                            .min_by(f64::total_cmp);
                        if let Some(error) = nearest.filter(|e| *e <= 0.533) {
                            errors.push(error);
                        } else {
                            unpaired_reference_boundaries += 1;
                        }
                    }
                }
                println!(
                    "BOUNDARY_ACCURACY {}",
                    serde_json::json!({
                        "site":if north {"CTAO-N"} else {"CTAO-S"},"moonlight_model":moon.as_str(),"components_bits":bits,
                        "start":"2026-01-03T00:00:00Z","days":7,"reference_step_seconds":30,
                        "paired_boundary_errors_seconds":errors,"unpaired_reference_boundaries":unpaired_reference_boundaries,
                        "confirmed_reference_missed_excursions":comparison.fine_missed_excursions,
                        "reference_singleton_jump_artifacts":comparison.singleton_artifacts,
                        "accepted_native_boundary_count":actual.len()*2,"rejected_native_boundary_count":0,
                        "adaptive_periods":actual.len(),"reference_periods":fine.len()
                    })
                );
            }
        }
    }
}

#[test]
fn adaptive_parallel_errors_follow_physical_window_order() {
    let windows = [
        Interval::new(Mjd::new(60000.0), Mjd::new(60000.01)),
        Interval::new(Mjd::new(60001.0), Mjd::new(60001.01)),
    ];
    for threads in [1, 2, 4] {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        let error = pool
            .install(|| {
                discovery::search_windows(
                    &windows,
                    Radiance::new(0.5),
                    None,
                    |time| {
                        let first = time < Mjd::new(60000.5);
                        if first {
                            // The later physical window fails sooner. Error identity
                            // must not depend on which Rayon worker wins a mutex.
                            std::thread::sleep(std::time::Duration::from_millis(20));
                        }
                        Err(crate::NsbError::OutOfRange(
                            if first {
                                "first physical window"
                            } else {
                                "second physical window"
                            }
                            .into(),
                        ))
                    },
                    |_| Ok(BoundOutcome::Unsupported),
                    false,
                )
            })
            .unwrap_err();
        assert!(
            error.to_string().contains("first physical window"),
            "{threads} workers selected {error}"
        );
    }
}

#[test]
fn adaptive_accepted_islands_missed_by_scan120_have_millisecond_references() {
    // These independent radiance/time references were established for the
    // three named components before production Starlight activation. Freeze
    // that physical composition; four-component defaults have separate tests.
    // Each island ends when PALACE changes the hour and starts eight seconds before
    // that, where the radiance falls to the threshold.
    for (north, moon, index, left, right) in [
        (
            false,
            MoonlightModel::KrisciunasSchaefer1991,
            5usize,
            61201.40436555556,
            61201.40445814815,
        ),
        (
            true,
            MoonlightModel::KrisciunasSchaefer1991,
            70,
            61177.13374055555,
            61177.13383314815,
        ),
        (
            true,
            MoonlightModel::Jones2013Spectral,
            20,
            61183.05040722222,
            61183.05049981482,
        ),
    ] {
        let evaluator = super::test_fixtures::evaluator_with_moon(north, false, moon);
        let observer = siderust::coordinates::centers::Geodetic::new_raw(
            siderust::qtty::Degrees::new(if north { -17.892 } else { -70.31634444444444 }),
            siderust::qtty::Degrees::new(if north { 28.762 } else { -24.683427777777776 }),
            siderust::qtty::Meters::new(if north { 2200.0 } else { 2184.6 }),
        );
        let start = Time::<UTC>::from_chrono(
            "2026-01-01T00:00:00Z"
                .parse::<chrono::DateTime<chrono::Utc>>()
                .unwrap(),
        );
        let mut q = ThresholdQuery::new(
            observer,
            Target::new(
                (83.6331 + index as f64 * 137.507764).rem_euclid(360.0) * DEG,
                (-60.0 + (index % 25) as f64 * 5.0) * DEG,
            ),
            Period::new(start, start + Seconds::new(365.0 * 86400.0)),
            Radiance::new(1.0),
        )
        .with_components(ComponentMask::ZODIACAL | ComponentMask::AIRGLOW | ComponentMask::MOON)
        .with_target_altitude_floor(Some(siderust::qtty::Degrees::new(20.0)));
        let context = evaluator.prepare_site_window_context(&q).unwrap();
        let p = prepare::prepare_target_threshold(&evaluator, &context, &q).unwrap();
        let expected = Interval::new(Mjd::new(left), Mjd::new(right));
        q.threshold = threshold::evaluate_integrated(&evaluator, &p, expected.start).unwrap();
        // Keep the original physical partition and grid phase: this reproduces
        // each annual scan120 miss without scanning the rest of the year.
        let legacy: Vec<_> = super::filters::threshold_windows(&p)
            .unwrap()
            .into_iter()
            .filter(|w| w.start < expected.end && w.end > expected.start)
            .collect();
        assert!(!legacy.is_empty());
        let f = |t| threshold::evaluate_integrated(&evaluator, &p, t);
        let mut coarse = Vec::new();
        for w in &legacy {
            let above = super::reference_scan::above_threshold_periods(
                *w,
                Seconds::new(120.0).to::<siderust::qtty::Day>(),
                &f,
                q.threshold,
            )
            .unwrap();
            let below = super::reference_scan::complement_periods(*w, &above);
            assert!(below
                .iter()
                .all(|a| a.end <= expected.start || a.start >= expected.end));
            coarse.extend(below);
        }
        let extent = Interval::new(legacy.first().unwrap().start, legacy.last().unwrap().end);
        let windows: Vec<_> = filters::adaptive_threshold_windows(&evaluator, &p)
            .unwrap()
            .into_iter()
            .filter_map(|w| {
                let intersection = Interval::new(w.start.max(extent.start), w.end.min(extent.end));
                (intersection.start < intersection.end).then_some(intersection)
            })
            .collect();
        let (actual, _) = discovery::search_windows(
            &windows,
            q.threshold,
            None,
            f,
            |w| super::bounds::prepared_bounds(&p, w),
            false,
        )
        .unwrap();
        let coarse = Interval::normalize(&coarse);
        let comparison = super::discovery_bench::compare(
            &evaluator,
            &context,
            &q,
            &actual,
            &coarse,
            "accepted island regression",
            false,
        );
        assert_eq!(comparison.fine_missed_accepted_excursions, 1);
        let island = actual
            .iter()
            .find(|a| {
                (a.start - expected.start).value().abs() * 86400.0 <= 0.1
                    && (a.end - expected.end).value().abs() * 86400.0 <= 0.1
            })
            .expect("adaptive must retain accepted island");
        let local = Interval::new(
            island.start - Seconds::new(1.0).to::<siderust::qtty::Day>(),
            island.end + Seconds::new(1.0).to::<siderust::qtty::Day>(),
        );
        let above = super::reference_scan::above_threshold_periods(
            local,
            Seconds::new(0.001).to::<siderust::qtty::Day>(),
            &f,
            q.threshold,
        )
        .unwrap();
        let dense = super::reference_scan::complement_periods(local, &above);
        assert_eq!(dense.len(), 1);
        assert!((dense[0].start - island.start).value().abs() * 86400.0 <= 0.106);
        assert!((dense[0].end - island.end).value().abs() * 86400.0 <= 0.106);
        for fraction in [0.0, 0.1, 0.5, 0.9, 1.0] {
            assert!(f(island.start + island.length() * fraction).unwrap() <= q.threshold);
        }
    }
}

#[test]
fn searches_have_the_radiance_of_the_exact_positions() {
    for north in [false, true] {
        for moon in [
            MoonlightModel::Jones2013Spectral,
            MoonlightModel::KrisciunasSchaefer1991,
        ] {
            let evaluator = super::test_fixtures::evaluator_with_moon(north, true, moon);
            for bits in 0..16 {
                let mut q = query(bits);
                if north {
                    q.observer = siderust::coordinates::centers::Geodetic::new_raw(
                        siderust::qtty::Degrees::new(-17.892),
                        siderust::qtty::Degrees::new(28.762),
                        siderust::qtty::Meters::new(2200.0),
                    );
                }
                let context = evaluator.prepare_site_window_context(&q).unwrap();
                let p = prepare::prepare_target_threshold(&evaluator, &context, &q).unwrap();
                for u in [0.0, 0.01, 0.2, 0.5, 0.8, 0.99, 1.0] {
                    let t = p.tt_window.start + p.tt_window.length() * u;
                    let expected =
                        super::reference_scan::evaluate_integrated(&evaluator, &p, t).unwrap();
                    let actual = threshold::evaluate_integrated(&evaluator, &p, t).unwrap();
                    let error = (actual - expected).value().abs();
                    assert!(
                        error <= 1.0e-9 * expected.value(),
                        "site north={north}, model {moon:?}, mask {bits}, fraction {u}: {error}"
                    );
                }
            }
        }
    }
}

/// A search takes the Sun and the Moon from polynomials, and a point does not. The edges
/// stay further from the limits than the two can differ.
#[test]
fn a_point_evaluation_accepts_the_edges_of_a_period() {
    let margin = 0.9 * discovery::MARGIN;
    let evaluator = super::test_fixtures::continuum_default_evaluator();
    let mut edges = 0;
    let night = [ComponentMask::ZODIACAL, ComponentMask::ALL].map(|mask| (mask, true));
    // Without a Sun filter, airglow and moonlight jump inside the search.
    let whole_day = [
        ComponentMask::AIRGLOW,
        ComponentMask::MOON,
        ComponentMask::ALL,
    ]
    .map(|mask| (mask, false));
    for (components, only_night) in night.into_iter().chain(whole_day) {
        let mut query = query(components.bits());
        let (first, step) = if only_night {
            (5_400.0, 353.0)
        } else {
            query.sun_altitude_ceiling = None;
            // At the start of the search the radiance would only reach the limit.
            (60.0, 2_100.0)
        };
        let context = evaluator.prepare_site_window_context(&query).unwrap();
        let radiance = |time: Time<UTC>| {
            let point = crate::PointQuery::new(query.observer, time, query.target);
            let point = point.with_components(components);
            evaluator.evaluate(&point).unwrap().integrated
        };
        let bands: Vec<_> = (0..40)
            .map(|i| query.window.start + Seconds::new(first + step * f64::from(i)))
            .map(|time| (radiance(time), radiance(time + Seconds::new(900.0))))
            .map(|(a, b)| (a.min(b), a.max(b)))
            .collect();
        for (minimum, maximum) in bands {
            query.threshold = maximum;
            let found = evaluator
                .periods_in_band_adaptive_with_context(&context, &query, minimum)
                .unwrap();
            for edge in found.periods.iter().flat_map(|p| [p.start, p.end]) {
                let there = radiance(edge);
                assert!(
                    there >= minimum * (1.0 + margin),
                    "{edge}: {there}, {minimum}"
                );
                assert!(
                    there <= maximum * (1.0 - margin),
                    "{edge}: {there}, {maximum}"
                );
                edges += 1;
            }
        }
    }
    assert!(edges > 500, "{edges}");
}

#[test]
fn a_period_keeps_off_the_jump_that_ends_it() {
    let at = |day: f64| Mjd::new(60_000.0 + day);
    let windows = [0.0, 0.1, 0.2].map(|day| Interval::new(at(day), at(day + 0.1)));
    let [start, jump, end] = [windows[0].start, windows[2].start, windows[2].end];
    let millisecond = Days::new(0.001 / 86_400.0);
    // The event search finds the jump some microseconds too early or too late.
    for error in [-2.0e-6, 2.0e-6] {
        let real_jump = jump + Days::new(error / 86_400.0);
        let check = |[before, after]: [f64; 2], start: Mjd, end: Mjd| {
            let radiance = |time| Radiance::new(if time < real_jump { before } else { after });
            let (periods, _) = discovery::search_windows(
                &windows,
                Radiance::new(0.5),
                None,
                |time| Ok(radiance(time)),
                |_| Ok(BoundOutcome::Unsupported),
                false,
            )
            .unwrap();
            assert_eq!(periods.len(), 1);
            for (found, expected) in [(periods[0].start, start), (periods[0].end, end)] {
                assert!((found - expected).abs() < Days::new(1.0e-12), "{found}");
            }
        };
        check([0.0, 1.0], start, jump - millisecond);
        check([1.0, 0.0], jump + millisecond, end);
        check([0.1, 0.2], start, end);
    }
}
