// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
use super::*;

fn layout() -> Layout {
    let start: DateTime<Utc> = "2026-12-23T23:00:00Z".parse().unwrap();
    Layout::new(
        Rect::from_min_size(pos2(10.0, 20.0), vec2(900.0, 300.0)),
        Span {
            start,
            end: start + Duration::hours(11),
        },
        0.8,
    )
}

#[test]
fn positions_map_back_to_times_and_radiances() {
    let layout = layout();
    let time: DateTime<Utc> = "2026-12-24T04:37:00Z".parse().unwrap();
    assert_eq!(layout.time(layout.x(time)), time);
    assert!((layout.radiance_at(layout.y(0.25)) - 0.25).abs() < 1e-6);
    // Outside the plot, the nearest edge.
    assert_eq!(layout.time(-1000.0), layout.span.start);
    assert_eq!(layout.radiance_at(9999.0), 0.0);
}

#[test]
fn the_axis_includes_a_nearby_threshold_but_not_a_distant_one() {
    assert!(chart_maximum(Some(0.4), 0.8) > 0.8);
    assert!(chart_maximum(Some(0.4), 5.0) < 0.5);
    assert!(chart_maximum(None, 0.25) > 0.25);
    assert!(chart_maximum(Some(0.0), 0.0) > 0.0);
}

#[test]
fn ticks_are_round_and_few() {
    for maximum in [0.003, 0.07, 0.42, 1.0, 9.9, 340.0] {
        let step = tick_step(maximum);
        let count = maximum / step;
        assert!((2.0..=5.0).contains(&count), "{maximum}: {count}");
    }
}

#[test]
fn a_star_crossing_does_not_stretch_the_axis() {
    let mut totals = vec![0.3; 40];
    totals[20] = 9.0;
    totals[21] = 3.0;
    assert_eq!(running_median_peak(&totals), Some(0.3));
    // A slow rise, such as moonlight, still counts in full.
    let rising: Vec<f64> = (0..40).map(f64::from).collect();
    assert_eq!(running_median_peak(&rising), Some(37.0));
    assert_eq!(running_median_peak(&[]), None);
    assert_eq!(running_median_peak(&[0.5, 0.7]), Some(0.7));
}
