// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Project the same pixel outlines for the preview, signal and sky footprint.

use crate::theme::{palette, stroke};
use eframe::egui::{vec2, Color32, Pos2, Rect, Sense, Shape, Ui};
use nsb_instrument::Camera;
use std::collections::BTreeMap;

pub type Edge = [[f64; 2]; 2];

pub struct Geometry {
    cells: Vec<Vec<[f64; 2]>>,
    extent: f64,
    pub span_deg: f64,
}

impl Geometry {
    pub fn new(camera: &Camera) -> Self {
        let cells: Vec<_> = camera.pixels().iter().map(|p| camera.outline(p)).collect();
        let extent = cells
            .iter()
            .flatten()
            .flatten()
            .map(|x| x.abs())
            .fold(0., f64::max);
        // Both layouts are centrally symmetric, so the two farthest opposite
        // corners give the full angular diameter, independent of rotation.
        let tangent = cells
            .iter()
            .flatten()
            .map(|[x, y]| x.hypot(*y))
            .fold(0., f64::max);
        Self {
            cells,
            extent,
            span_deg: 2. * tangent.atan().to_degrees(),
        }
    }

    /// Cancel shared sides. Snap only the keys, never the positions used for drawing.
    pub fn boundary(&self) -> Vec<Edge> {
        let mut edges = BTreeMap::new();
        for cell in &self.cells {
            for (&a, &b) in cell.iter().zip(cell.iter().cycle().skip(1)) {
                let key = [a, b].map(|p| p.map(|x| (x / self.extent * 1e9).round() as i64));
                if edges.remove(&[key[1], key[0]]).is_none() {
                    edges.insert(key, [a, b]);
                }
            }
        }
        edges.into_values().collect()
    }

    pub fn len(&self) -> usize {
        self.cells.len()
    }

    pub fn paint(
        &self,
        ui: &mut Ui,
        rect: Rect,
        color: impl Fn(usize) -> Color32,
    ) -> Option<usize> {
        let painter = ui.painter_at(rect);
        let cursor = ui
            .interact(rect, ui.scope_id().with("camera-map"), Sense::hover())
            .hover_pos();
        let radius = (rect.width().min(rect.height()) / 2. - 2.).max(1.);
        let project = |&[x, y]: &[f64; 2]| {
            rect.center() + radius * vec2((x / self.extent) as f32, -(y / self.extent) as f32)
        };
        let mut hover = None;
        let line = stroke(0.55, palette(ui).surface);
        for (index, cell) in self.cells.iter().enumerate() {
            let points: Vec<_> = cell.iter().map(project).collect();
            if cursor.is_some_and(|p| contains(&points, p)) {
                hover = Some((index, points.clone()));
            }
            painter.add(Shape::convex_polygon(points, color(index), line));
        }
        hover.map(|(index, points)| {
            for (width, color) in [(3., Color32::BLACK), (1.5, Color32::WHITE)] {
                painter.add(Shape::closed_line(points.clone(), stroke(width, color)));
            }
            index
        })
    }
}

// Camera::outline runs anticlockwise in the tangent plane, clockwise on screen.
fn contains(cell: &[Pos2], point: Pos2) -> bool {
    cell.iter()
        .zip(cell.iter().cycle().skip(1))
        .all(|(&a, &b)| {
            let d = b - a;
            let q = point - a;
            d.x * q.y <= d.y * q.x
        })
}

#[cfg(test)]
mod tests;
