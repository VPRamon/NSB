// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! All-sky map: zenith at the centre, North up, East left.

use super::{active_airglow_limit, no_night_reason, Results};
use crate::engine::{SkyDome, SkyRaster};
use crate::ephemeris;
use crate::model::{Component, ComponentSet, Pointing};
use crate::scenario::Scenario;
use crate::text::{self, format_radiance, RADIANCE_UNIT};
use crate::theme::{self, palette, sky_color, stroke};
use crate::widgets::{fact, hatch, plate_beside};
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, ColorImage, CursorIcon, Id, Mesh, Painter, Pos2, Rect,
    RichText, Sense, Shape, TextureHandle, TextureOptions, Ui, Vec2,
};
use rayon::prelude::*;

const FACTS_WIDTH: f32 = 176.0;
const SCALE_WIDTH: f32 = 96.0;
/// Room for the compass letters around the horizon.
const RIM: f32 = 20.0;

/// Id of the dome's interactive area.
pub fn dome_id() -> Id {
    Id::unique("sky-dome")
}

/// Colour scale limits, optionally held fixed to compare skies.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkyScale {
    low: f64,
    high: f64,
    pub locked: bool,
}

impl Default for SkyScale {
    fn default() -> Self {
        Self {
            low: 0.1,
            high: 1.0,
            locked: false,
        }
    }
}

impl SkyScale {
    /// Fit to the defined values of a picture, leaving out the darkest and the
    /// brightest 1%: a few extreme pixels would flatten the rest of the sky.
    pub(super) fn follow(&mut self, picture: &[f32]) {
        if self.locked {
            return;
        }
        let mut totals: Vec<f32> = picture.iter().copied().filter(|t| t.is_finite()).collect();
        if totals.is_empty() {
            return;
        }
        let count = totals.len();
        let mut rank = |index| f64::from(*totals.select_nth_unstable_by(index, f32::total_cmp).1);
        let (low, high) = (rank(count / 100), rank(count * 99 / 100));
        if high <= 0.0 {
            return;
        }
        // Moonless skies differ by tens of percent while a sky near the full
        // Moon spans decades, so the scale is logarithmic with rounded ends.
        self.high = round_out(high, true);
        self.low = round_out(low.max(high / 1000.0), false).min(self.high * 0.9);
    }

    pub(super) fn position(&self, value: f64) -> f32 {
        if value <= self.low {
            return 0.0;
        }
        ((value / self.low).ln() / (self.high / self.low).ln()).min(1.0) as f32
    }

    fn value(&self, position: f64) -> f64 {
        self.low * (self.high / self.low).powf(position)
    }
}

/// The sky as last drawn, with its colour scale.
#[derive(Default)]
pub struct SkyPicture {
    scale: SkyScale,
    drawn: Option<Drawn>,
    pub(crate) footprint: Vec<super::instrument::Edge>,
}

struct Drawn {
    dome: SkyDome,
    shown: ComponentSet,
    scale: SkyScale,
    totals: Vec<f32>,
    texture: TextureHandle,
}

impl SkyPicture {
    /// Redraw only when the values, the components or the scale changed.
    fn update(&mut self, ctx: &egui::Context, dome: &SkyDome, shown: ComponentSet) -> &Drawn {
        let previous = self.drawn.take();
        let same_values = previous
            .as_ref()
            .is_some_and(|drawn| drawn.shown == shown && drawn.dome.shares_values_with(dome));
        let drawn = match previous {
            Some(drawn) if same_values && drawn.scale == self.scale => drawn,
            previous => {
                let (totals, texture) = match previous {
                    Some(drawn) if same_values => (drawn.totals, Some(drawn.texture)),
                    Some(drawn) => (dome.picture(shown), Some(drawn.texture)),
                    None => (dome.picture(shown), None),
                };
                self.scale.follow(&totals);
                let image = colored(&totals, &self.scale);
                let texture = match texture {
                    Some(mut texture) => {
                        texture.set(image, TextureOptions::LINEAR);
                        texture
                    }
                    None => ctx.load_texture("sky", image, TextureOptions::LINEAR),
                };
                Drawn {
                    dome: dome.clone(),
                    shown,
                    scale: self.scale,
                    totals,
                    texture,
                }
            }
        };
        self.drawn.insert(drawn)
    }
}

fn colored(totals: &[f32], scale: &SkyScale) -> ColorImage {
    let pixels = totals
        .par_iter()
        .map(|total| {
            if total.is_finite() {
                sky_color(scale.position(f64::from(*total)))
            } else {
                Color32::TRANSPARENT
            }
        })
        .collect();
    ColorImage::new([SkyRaster::SIZE; 2], pixels)
}

/// Round away from the data to two significant digits.
fn round_out(value: f64, up: bool) -> f64 {
    let unit = 10_f64.powf(value.log10().floor() - 1.0);
    let steps = value / unit;
    (if up { steps.ceil() } else { steps.floor() }) * unit
}

/// Zenith-centred equidistant projection.
#[derive(Debug, Clone, Copy)]
pub struct Projection {
    pub center: Pos2,
    pub radius: f32,
}

impl Projection {
    pub fn within(rect: Rect) -> Self {
        Self {
            center: rect.center(),
            radius: (rect.width().min(rect.height()) / 2.0 - RIM).max(10.0),
        }
    }

    pub fn project(&self, alt: f64, az: f64) -> Pos2 {
        let distance = self.radius * ((90.0 - alt) / 90.0) as f32;
        let (sin, cos) = (az.to_radians() as f32).sin_cos();
        // Looking up with North at the top, East is on the left.
        self.center - vec2(sin, cos) * distance
    }

    /// Altitude and azimuth under a point, `None` below the horizon.
    pub fn unproject(&self, at: Pos2) -> Option<(f64, f64)> {
        let offset = self.center - at;
        let distance = offset.length() / self.radius;
        if distance > 1.0 {
            return None;
        }
        let az = f64::from(offset.x.atan2(offset.y)).to_degrees();
        Some((90.0 * (1.0 - f64::from(distance)), az.rem_euclid(360.0)))
    }
}

pub fn show(
    ui: &mut Ui,
    scenario: &mut Scenario,
    results: &Results,
    picture: &mut SkyPicture,
    dimmed: bool,
) {
    let area = ui.available_rect_before_wrap();
    let (facts_area, rest) = area.split_left_right_at_x(area.left() + FACTS_WIDTH);
    let (dome_area, scale_area) = rest.split_left_right_at_x(area.right() - SCALE_WIDTH);
    let dome = results.sky.as_ref().and_then(|sky| sky.dome.as_ref());
    let shown = scenario.shown();
    let projection = Projection::within(dome_area);
    let response = ui
        .interact(dome_area, dome_id(), Sense::click_and_drag())
        .on_hover_cursor(CursorIcon::Crosshair);
    if let Some((alt, az)) = response
        .interact_pointer_pos()
        .and_then(|at| projection.unproject(at))
    {
        let tenth = |value: f64| (value * 10.0).round() / 10.0;
        let clicked = Pointing::Horizontal {
            alt: tenth(alt),
            az: tenth(az).rem_euclid(360.0),
        };
        scenario.pointing =
            clicked.in_frame(scenario.pointing.frame(), &scenario.site, scenario.time());
    }

    let painter = ui.painter_at(dome_area);
    let reason = no_night_reason(scenario);
    let dome = dome.filter(|_| reason.is_none());
    match dome {
        Some(dome) => {
            let mut faded = painter.clone();
            faded.multiply_opacity(if dimmed { 0.45 } else { 1.0 });
            let drawn = picture.update(ui.ctx(), dome, shown);
            paint_sky(ui, &faded, &projection, drawn);
        }
        None => fill_disc(ui, &painter, &projection),
    }
    paint_grid(ui, &painter, &projection, active_airglow_limit(scenario));
    paint_target_track(ui, &painter, &projection, scenario, results);
    paint_moon(ui, &painter, &projection, scenario);
    paint_target(&painter, &projection, scenario);
    if !picture.footprint.is_empty() {
        let (alt, az) = scenario.pointing.alt_az(&scenario.site, scenario.time());
        let axis = nsb::HorizontalTarget::new(alt * nsb::DEG, az * nsb::DEG);
        for edge in &picture.footprint {
            let pair = edge.map(|p| nsb_instrument::sky_direction(axis, p));
            if pair.iter().all(|p| p.alt().value() >= 0.) {
                let points = pair.map(|p| projection.project(p.alt().value(), p.az().value()));
                painter.line_segment(points, stroke(1.6, Color32::from_rgb(82, 231, 220)));
            }
        }
    }
    if let Some(reason) = &reason {
        paint_message(ui, &painter, &projection, reason);
    }

    let pointed = response.hover_pos().and_then(|at| projection.unproject(at));
    ui.scope_builder(
        egui::UiBuilder::new().max_rect(facts_area.shrink2(vec2(0.0, 6.0))),
        |ui| facts(ui, scenario, results, pointed, dome),
    );
    if dome.is_some() {
        ui.scope_builder(
            egui::UiBuilder::new().max_rect(scale_area.shrink2(vec2(0.0, RIM))),
            |ui| {
                scale_bar(
                    ui,
                    &mut picture.scale,
                    &format!("Total radiance, {RADIANCE_UNIT}"),
                )
            },
        );
    }
    ui.advance_cursor_after_rect(area);
}

fn fill_disc(ui: &Ui, painter: &Painter, projection: &Projection) {
    painter.circle_filled(projection.center, projection.radius, palette(ui).shade);
}

fn paint_sky(ui: &Ui, painter: &Painter, projection: &Projection, drawn: &Drawn) {
    let Projection { center, radius } = *projection;
    fill_disc(ui, painter, projection);
    let lowest = drawn.dome.lowest_altitude(drawn.shown).unwrap_or(90.0);
    if lowest > 0.0 {
        // Hatch the whole disc first; the defined sky then covers its centre.
        hatch_disc(ui, painter, projection);
        let defined = radius * ((90.0 - lowest) / 90.0) as f32;
        painter.circle_filled(center, defined, palette(ui).shade);
    }
    painter.image(
        drawn.texture.id(),
        Rect::from_center_size(center, Vec2::splat(2.0 * radius)),
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
        Color32::WHITE,
    );
}

fn hatch_disc(ui: &Ui, painter: &Painter, projection: &Projection) {
    let Projection { center, radius } = *projection;
    let color = palette(ui).hatch;
    let mut offset = 5.0 - radius;
    let along = vec2(1.0, -1.0).normalized();
    let across = vec2(1.0, 1.0).normalized();
    while offset < radius {
        let half = (radius * radius - offset * offset).max(0.0).sqrt();
        let middle = center + across * offset;
        painter.line_segment(
            [middle - along * half, middle + along * half],
            stroke(1.0, color),
        );
        offset += 5.0;
    }
}

fn paint_grid(ui: &Ui, painter: &Painter, projection: &Projection, limit: Option<f64>) {
    let colors = palette(ui);
    let grid = stroke(1.0, Color32::from_white_alpha(38));
    for altitude in [30.0, 60.0] {
        let radius = projection.radius * ((90.0 - altitude) / 90.0) as f32;
        let stroke = if limit == Some(altitude) {
            stroke(1.5, colors.ink_secondary)
        } else {
            grid
        };
        painter.circle_stroke(projection.center, radius, stroke);
        painter.text(
            projection.project(altitude, 0.0) + vec2(3.0, 1.0),
            Align2::LEFT_TOP,
            format!("{altitude}°"),
            theme::small(),
            Color32::from_white_alpha(190),
        );
    }
    painter.circle_stroke(
        projection.center,
        projection.radius,
        stroke(1.5, colors.ink_secondary),
    );
    for (azimuth, name) in [(0.0, "N"), (90.0, "E"), (180.0, "S"), (270.0, "W")] {
        let edge = projection.project(0.0, azimuth);
        let outward = (edge - projection.center).normalized();
        painter.text(
            edge + outward * 11.0,
            Align2::CENTER_CENTER,
            name,
            theme::semibold(theme::SMALL),
            colors.ink_secondary,
        );
    }
}

/// White over black, legible on every colour of the sky ramp.
fn outlined_line(painter: &Painter, points: Vec<Pos2>, width: f32) {
    painter.add(Shape::line(
        points.clone(),
        stroke(width + 2.0, Color32::from_black_alpha(130)),
    ));
    painter.add(Shape::line(points, stroke(width, Color32::WHITE)));
}

fn paint_target_track(
    ui: &Ui,
    painter: &Painter,
    projection: &Projection,
    scenario: &Scenario,
    results: &Results,
) {
    let (Some(series), Some(frame)) = (&results.series, results.frame_for(scenario)) else {
        return;
    };
    if !results.series_is_current(scenario)
        || matches!(scenario.pointing, Pointing::Horizontal { .. })
    {
        return;
    }
    let mut painter = painter.clone();
    painter.set_opacity(if ui.visuals().dark_mode { 0.6 } else { 0.75 });
    let visible = |point: &crate::engine::TrackPoint| {
        point.alt >= 0.0 && frame.is_astronomical_night(point.time)
    };
    for run in series.track.chunk_by(|a, b| visible(a) == visible(b)) {
        if visible(&run[0]) && run.len() > 1 {
            let points = run
                .iter()
                .map(|point| projection.project(point.alt, point.az))
                .collect();
            outlined_line(&painter, points, 1.0);
        }
    }
}

fn paint_moon(ui: &Ui, painter: &Painter, projection: &Projection, scenario: &Scenario) {
    let (alt, az) = ephemeris::moon_alt_az(&scenario.site, scenario.time());
    if alt < 0.0 {
        return;
    }
    let center = projection.project(alt, az);
    let color = palette(ui).component(Component::Moonlight);
    painter.circle(center, 7.0, color, stroke(1.5, Color32::BLACK));
    plate_beside(ui, painter, center, 11.0, "Moon");
}

fn paint_target(painter: &Painter, projection: &Projection, scenario: &Scenario) {
    let (alt, az) = scenario.pointing.alt_az(&scenario.site, scenario.time());
    if alt < 0.0 {
        return;
    }
    let center = projection.project(alt, az);
    for (width, color) in [(4.0, Color32::from_black_alpha(170)), (2.0, Color32::WHITE)] {
        let stroke = stroke(width, color);
        painter.circle_stroke(center, 8.0, stroke);
        for direction in [
            vec2(1.0, 0.0),
            vec2(-1.0, 0.0),
            vec2(0.0, 1.0),
            vec2(0.0, -1.0),
        ] {
            painter.line_segment(
                [center + direction * 8.0, center + direction * 14.0],
                stroke,
            );
        }
    }
}

fn paint_message(ui: &Ui, painter: &Painter, projection: &Projection, message: &str) {
    let colors = palette(ui);
    let galley = painter.layout(
        message.to_owned(),
        egui::FontId::proportional(theme::BODY),
        colors.ink,
        projection.radius * 1.2,
    );
    let rect = Rect::from_center_size(projection.center, galley.size() + vec2(20.0, 14.0));
    painter.rect_filled(rect, 4.0, colors.surface);
    painter.galley(rect.min + vec2(10.0, 7.0), galley, colors.ink);
}

fn facts(
    ui: &mut Ui,
    scenario: &Scenario,
    results: &Results,
    pointed: Option<(f64, f64)>,
    dome: Option<&SkyDome>,
) {
    ui.spacing_mut().item_spacing.y = 0.0;
    let heading = |ui: &mut Ui, title: &str| {
        ui.label(RichText::new(title).font(theme::semibold(theme::BODY)));
    };
    let degrees = |value: f64| text::format_degrees(value, 1);
    let (site, time) = (&scenario.site, scenario.time());

    heading(ui, "Target");
    let (alt, az) = scenario.pointing.alt_az(site, time);
    fact(ui, "Altitude", &degrees(alt));
    fact(ui, "Azimuth", &degrees(az));
    if let Pointing::Equatorial { ra, dec } =
        scenario
            .pointing
            .in_frame(crate::model::Frame::Equatorial, site, time)
    {
        fact(ui, "RA", &text::format_ra(ra));
        fact(ui, "Dec", &text::format_dec(dec));
    }
    ui.add_space(10.0);

    heading(ui, "Moon");
    let (alt, _) = ephemeris::moon_alt_az(site, time);
    fact(ui, "Altitude", &degrees(alt));
    if let Some(frame) = results.frame_for(scenario) {
        let lit = format!("{:.0}%", frame.moon_illumination * 100.0);
        fact(ui, "Illuminated", &lit);
    }
    ui.add_space(10.0);

    heading(ui, "Sun");
    fact(
        ui,
        "Altitude",
        &degrees(ephemeris::sun_alt_az(site, time).0),
    );

    if active_airglow_limit(scenario).is_some() && dome.is_some() {
        ui.add_space(14.0);
        let (rect, _) = ui.allocate_exact_size(vec2(24.0, 12.0), Sense::hover());
        hatch(ui.painter(), rect, palette(ui).hatch);
        ui.painter().rect_stroke(
            rect,
            0.0,
            stroke(1.0, palette(ui).ink_secondary),
            egui::StrokeKind::Inside,
        );
        ui.add_space(3.0);
        ui.label(
            RichText::new("Oxygen airglow is not defined below 30°, so neither is the total.")
                .font(theme::small())
                .color(palette(ui).ink_secondary),
        );
    }

    if let Some((alt, az)) = pointed {
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            ui.set_width(FACTS_WIDTH);
            let total = dome
                .and_then(|dome| dome.total_at(alt, az, scenario.shown()))
                .map_or_else(|| "n/a".to_owned(), format_radiance);
            fact(ui, "Total", &total);
            fact(ui, "Azimuth", &degrees(az));
            fact(ui, "Altitude", &degrees(alt));
            heading(ui, "Under the pointer");
        });
    }
}

pub(super) fn scale_bar(ui: &mut Ui, scale: &mut SkyScale, unit: &str) {
    const STEPS: usize = 32;
    let colors = palette(ui);
    let height = (ui.available_height() - 40.0).clamp(60.0, 260.0);
    let (rect, response) = ui.allocate_exact_size(vec2(SCALE_WIDTH, height + 14.0), Sense::hover());
    let bar = Rect::from_min_size(rect.min + vec2(12.0, 7.0), vec2(12.0, height));
    let mut mesh = Mesh::default();
    for step in 0..=STEPS {
        let position = step as f32 / STEPS as f32;
        let y = egui::lerp(bar.bottom()..=bar.top(), position);
        let color = sky_color(position);
        mesh.colored_vertex(pos2(bar.left(), y), color);
        mesh.colored_vertex(pos2(bar.right(), y), color);
        if step > 0 {
            let first = 2 * step as u32 - 2;
            mesh.add_triangle(first, first + 1, first + 2);
            mesh.add_triangle(first + 1, first + 2, first + 3);
        }
    }
    ui.painter().add(mesh);
    for tick in 0..=4 {
        let position = f64::from(tick) / 4.0;
        let y = egui::lerp(bar.bottom()..=bar.top(), position as f32);
        ui.painter().hline(
            bar.right()..=bar.right() + 4.0,
            y,
            stroke(1.0, colors.ink_secondary),
        );
        ui.painter().text(
            pos2(bar.right() + 8.0, y),
            Align2::LEFT_CENTER,
            format!(
                "{}{}",
                match tick {
                    0 => "≤",
                    4 => "≥",
                    _ => "",
                },
                format_scale_value(scale.value(position))
            ),
            theme::small_mono(),
            colors.ink_secondary,
        );
    }
    response.on_hover_text(format!(
        "{unit}\nLogarithmic scale; the darkest and brightest 1% saturate."
    ));
    ui.horizontal(|ui| {
        ui.add_space(4.0);
        ui.checkbox(&mut scale.locked, RichText::new("Lock").small())
            .on_hover_text("Keep this scale while you change time, site or components");
    });
}

/// Three significant digits, enough to read a colour.
fn format_scale_value(value: f64) -> String {
    let decimals = (2 - value.abs().log10().floor() as i32).clamp(0, 6) as usize;
    format!("{value:.decimals$}")
}

#[cfg(test)]
mod tests;
