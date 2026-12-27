// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! World map for choosing the site.

use super::top_bar::SiteEntry;
use crate::model::Site;
use crate::theme::{palette, stroke};
use crate::widgets::plate_beside;
use eframe::egui::{vec2, CursorIcon, Id, Painter, Pos2, Rect, Sense, Shape, Ui, Vec2};
use std::sync::OnceLock;

/// Coastlines of Natural Earth, in the public domain; see `coastlines.py`.
const COASTLINES: &str = include_str!("../../assets/coastlines.txt");
/// About 2 km per pixel, enough to tell neighbouring observatories apart.
const MAX_ZOOM: f32 = 32.0;
/// Farthest click that still picks an observatory, in pixels.
const REACH: f32 = 8.0;

/// Id of the area that reacts to the pointer.
pub fn map_id() -> Id {
    Id::unique("site-map")
}

/// The part of the world on screen, on an equirectangular map.
#[derive(Debug, Clone, Copy, PartialEq)]
struct View {
    /// Longitude and latitude, degrees.
    center: Vec2,
    /// 1 shows the whole world.
    zoom: f32,
}

impl View {
    const WORLD: Self = Self {
        center: Vec2::ZERO,
        zoom: 1.0,
    };

    /// The same view without anything beyond the edges of the world.
    fn inside(self) -> Self {
        let zoom = self.zoom.clamp(1.0, MAX_ZOOM);
        let room = vec2(180.0, 90.0) * (1.0 - 1.0 / zoom);
        Self {
            center: self.center.clamp(-room, room),
            zoom,
        }
    }
}

/// A [`View`] drawn in an area twice as wide as high.
#[derive(Debug, Clone, Copy)]
struct Projection {
    area: Rect,
    view: View,
}

impl Projection {
    fn pixels_per_degree(&self) -> f32 {
        self.area.width() / 360.0 * self.view.zoom
    }

    fn project(&self, longitude: f64, latitude: f64) -> Pos2 {
        let offset = vec2(longitude as f32, latitude as f32) - self.view.center;
        self.area.center() + vec2(offset.x, -offset.y) * self.pixels_per_degree()
    }

    /// Longitude and latitude under a point.
    fn unproject(&self, at: Pos2) -> Vec2 {
        let offset = (at - self.area.center()) / self.pixels_per_degree();
        self.view.center + vec2(offset.x, -offset.y)
    }

    fn dragged(self, by: Vec2) -> Self {
        let by = by / self.pixels_per_degree();
        let center = self.view.center - vec2(by.x, -by.y);
        self.with_view(View {
            center,
            ..self.view
        })
    }

    /// Magnify around `fixed`, which stays where it is.
    fn zoomed(self, factor: f32, fixed: Pos2) -> Self {
        let zoom = (self.view.zoom * factor).clamp(1.0, MAX_ZOOM);
        let place = self.unproject(fixed);
        let center = place + (self.view.center - place) * (self.view.zoom / zoom);
        self.with_view(View { center, zoom })
    }

    fn with_view(self, view: View) -> Self {
        Self {
            view: view.inside(),
            ..self
        }
    }
}

/// Draw the map; returns the place that was clicked.
pub fn show(ui: &mut Ui, current: &Site, sites: &[SiteEntry]) -> Option<Site> {
    let width = ui.available_width();
    let (area, _) = ui.allocate_exact_size(vec2(width, width / 2.0), Sense::hover());
    let response = ui
        .interact(area, map_id(), Sense::click_and_drag())
        .on_hover_cursor(CursorIcon::Crosshair);
    let view = ui.data(|data| data.get_temp(map_id()));
    let mut map = Projection {
        area,
        view: view.unwrap_or(View::WORLD),
    }
    .dragged(response.drag_delta());
    if let Some(pointer) = response.hover_pos() {
        let factor =
            ui.input(|input| input.zoom_delta() * (input.smooth_scroll_delta.y / 200.0).exp());
        map = map.zoomed(factor, pointer);
    }
    ui.data_mut(|data| data.insert_temp(map_id(), map.view));

    let painter = ui.painter_at(area);
    paint_world(ui, &painter, &map);
    let colors = palette(ui);
    let position = |site: &Site| map.project(site.longitude, site.latitude);
    for entry in sites {
        painter.circle_filled(position(&entry.site), 2.5, colors.ink);
    }
    painter.circle_stroke(position(current), 6.0, stroke(2.0, colors.ink));

    let Some(pointer) = response.hover_pos() else {
        plate_beside(ui, &painter, position(current), 10.0, &current.name);
        return None;
    };
    let observatory = sites
        .iter()
        .map(|entry| (position(&entry.site).distance(pointer), &entry.site))
        .filter(|(distance, _)| *distance <= REACH)
        .min_by(|(a, _), (b, _)| a.total_cmp(b))
        .map(|(_, site)| site);
    let (site, text) = match observatory {
        Some(site) => (site.clone(), site.name.clone()),
        None => {
            let site = custom_site(map.unproject(pointer));
            let text = format_place(site.longitude, site.latitude);
            (site, text)
        }
    };
    plate_beside(ui, &painter, pointer, 14.0, &text);
    response.clicked().then_some(site)
}

/// A place without a known height, to a hundredth of a degree.
fn custom_site(place: Vec2) -> Site {
    let hundredths = |degrees: f32| (f64::from(degrees) * 100.0).round() / 100.0;
    Site {
        name: "Custom site".into(),
        longitude: hundredths(place.x),
        latitude: hundredths(place.y),
        height_m: 0.0,
    }
}

/// `28.76° N, 17.89° W`.
fn format_place(longitude: f64, latitude: f64) -> String {
    let north = if latitude < 0.0 { 'S' } else { 'N' };
    let east = if longitude < 0.0 { 'W' } else { 'E' };
    format!(
        "{:.2}° {north}, {:.2}° {east}",
        latitude.abs(),
        longitude.abs()
    )
}

fn paint_world(ui: &Ui, painter: &Painter, map: &Projection) {
    let colors = palette(ui);
    painter.rect_filled(map.area, 4.0, colors.shade);
    let grid = stroke(1.0, colors.hairline);
    for degrees in (-150..180).step_by(30).map(f64::from) {
        painter.vline(map.project(degrees, 0.0).x, map.area.y_range(), grid);
        painter.hline(map.area.x_range(), map.project(0.0, degrees).y, grid);
    }
    let coast = stroke(1.0, colors.ink_secondary);
    for line in coastlines() {
        let points: Vec<_> = line.iter().map(|&(x, y)| map.project(x, y)).collect();
        if Rect::from_points(&points).intersects(map.area) {
            painter.add(Shape::line(points, coast));
        }
    }
}

/// Longitudes and latitudes along every coast, degrees.
fn coastlines() -> &'static [Vec<(f64, f64)>] {
    static LINES: OnceLock<Vec<Vec<(f64, f64)>>> = OnceLock::new();
    LINES.get_or_init(|| {
        let tenths = |text: &str| text.parse::<f64>().ok().map(|value| value / 10.0);
        let point = |text: &str| {
            let (longitude, latitude) = text.split_once(',')?;
            Some((tenths(longitude)?, tenths(latitude)?))
        };
        COASTLINES
            .lines()
            .filter(|line| !line.starts_with('#'))
            .map(|line| line.split(' ').map(point).collect())
            .collect::<Option<_>>()
            .expect("the bundled coastlines are checked by a test")
    })
}

#[cfg(test)]
mod tests;
