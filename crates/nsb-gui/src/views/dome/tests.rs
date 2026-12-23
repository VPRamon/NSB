// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
use super::*;

fn projection() -> Projection {
    Projection {
        center: pos2(200.0, 150.0),
        radius: 100.0,
    }
}

#[test]
fn north_is_up_and_east_is_left() {
    let projection = projection();
    let near = |a: Pos2, b: Pos2| (a - b).length() < 1e-3;
    assert!(near(projection.project(90.0, 123.0), pos2(200.0, 150.0)));
    assert!(near(projection.project(0.0, 0.0), pos2(200.0, 50.0)));
    assert!(near(projection.project(0.0, 90.0), pos2(100.0, 150.0)));
    assert!(near(projection.project(0.0, 270.0), pos2(300.0, 150.0)));
}

#[test]
fn a_clicked_point_gives_back_its_direction() {
    let projection = projection();
    for (alt, az) in [(10.0, 5.0), (45.0, 200.0), (80.0, 359.0), (30.0, 90.0)] {
        let (alt_back, az_back) = projection.unproject(projection.project(alt, az)).unwrap();
        assert!((alt - alt_back).abs() < 1e-3, "{alt} {alt_back}");
        assert!((az - az_back).abs() < 1e-2, "{az} {az_back}");
    }
    assert_eq!(projection.unproject(pos2(200.0, 49.0)), None);
}

#[test]
fn the_scale_covers_the_data_and_holds_when_locked() {
    let mut scale = SkyScale::default();
    scale.follow(&[0.2314, 1.0, 3.71]);
    assert!(scale.low <= 0.2314 && scale.high >= 3.71);
    assert_eq!(scale.position(scale.low), 0.0);
    assert!((scale.position(scale.value(0.5)) - 0.5).abs() < 1e-6);
    let before = scale;
    scale.locked = true;
    scale.follow(&[1.0, 100.0]);
    assert_eq!((scale.low, scale.high), (before.low, before.high));
}

#[test]
fn a_component_that_is_zero_everywhere_does_not_break_the_scale() {
    let mut scale = SkyScale::default();
    scale.follow(&[]);
    scale.follow(&[0.0, 0.0]);
    assert_eq!(scale, SkyScale::default());
    assert_eq!(scale.position(0.0), 0.0);
    scale.follow(&[0.3, 0.3]);
    assert!(scale.low < scale.high && scale.position(0.3).is_finite());
}

#[test]
fn one_bright_star_does_not_set_the_scale() {
    let mut totals = vec![0.3; 999];
    totals.push(50.0);
    let mut scale = SkyScale::default();
    scale.follow(&totals);
    assert!(scale.high < 1.0);
    assert_eq!(scale.position(50.0), 1.0);
}
