// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
use super::*;
use crate::instrument::{Instrument, Layout};
use eframe::egui::pos2;

#[test]
fn rotated_footprint_removes_internal_edges_and_preserves_pixel_order() {
    let mut item = Instrument::synthetic();
    item.rotation_deg = 33.;
    let map = Geometry::new(&item.camera().unwrap());
    assert_eq!(map.boundary().len(), 6 * (2 * 24 + 1));
    let centre: Vec<_> = map.cells[0]
        .iter()
        .map(|&[x, y]| pos2(x as f32, -y as f32))
        .collect();
    assert!(contains(&centre, Pos2::ZERO));
    assert!(!contains(&centre, pos2(0., 0.02)));
    item.layout = Layout::Square { side: 5 };
    let map = Geometry::new(&item.camera().unwrap());
    assert_eq!(map.boundary().len(), 20);
}

#[test]
fn sky_projection_follows_azimuth_and_elevation() {
    use nsb::{HorizontalTarget, DEG};
    let axis = HorizontalTarget::new(0. * DEG, 350. * DEG);
    let east = nsb_instrument::sky_direction(axis, [1., 0.]);
    let up = nsb_instrument::sky_direction(axis, [0., 1.]);
    assert!((east.az().value() - 35.).abs() < 1e-10);
    assert!((up.alt().value() - 45.).abs() < 1e-10);
}
