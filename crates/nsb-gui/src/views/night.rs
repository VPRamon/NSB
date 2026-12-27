// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! The whole night: stacked components, threshold, windows and altitudes.

use super::{active_airglow_limit, shown_total, Results};
use crate::clock::Zone;
use crate::engine::{NightFrame, NightSeries, Span, TrackPoint};
use crate::model::Component;
use crate::scenario::Scenario;
use crate::text::{format_degrees, format_radiance, RADIANCE_UNIT};
use crate::theme::{self, palette, stroke};
use crate::widgets::{hatch, plate};
use chrono::{DateTime, Duration, Utc};
use eframe::egui::{
    self, pos2, vec2, Align2, CursorIcon, Id, Mesh, Painter, Pos2, Rangef, Rect, RichText, Sense,
    Shape, Stroke, Ui,
};

const LEFT_AXIS: f32 = 52.0;
const RIGHT_MARGIN: f32 = 16.0;
const TIME_AXIS: f32 = 20.0;
const ALTITUDE_HEIGHT: f32 = 62.0;
const WINDOWS_HEIGHT: f32 = 10.0;
const GAP: f32 = 8.0;

/// Id of the chart's interactive area.
pub fn chart_id() -> Id {
    Id::unique("night-chart")
}

/// Id of the draggable threshold handle.
pub fn threshold_id() -> Id {
    Id::unique("night-threshold")
}

/// Screen positions for one night; also maps the pointer back.
#[derive(Debug, Clone, Copy)]
pub struct Layout {
    pub radiance: Rect,
    windows: Rect,
    altitude: Rect,
    span: Span,
    pub maximum: f64,
}

impl Layout {
    pub fn new(area: Rect, span: Span, maximum: f64) -> Self {
        let x = Rangef::new(area.left() + LEFT_AXIS, area.right() - RIGHT_MARGIN);
        let altitude_bottom = area.bottom() - TIME_AXIS;
        let altitude_top = altitude_bottom - ALTITUDE_HEIGHT;
        let windows_bottom = altitude_top - GAP;
        let windows_top = windows_bottom - WINDOWS_HEIGHT;
        Self {
            radiance: Rect::from_x_y_ranges(x, area.top()..=windows_top - GAP),
            windows: Rect::from_x_y_ranges(x, windows_top..=windows_bottom),
            altitude: Rect::from_x_y_ranges(x, altitude_top..=altitude_bottom),
            span,
            maximum,
        }
    }

    pub fn x(&self, time: DateTime<Utc>) -> f32 {
        let fraction = (time - self.span.start).num_milliseconds() as f64
            / self.span.duration().num_milliseconds() as f64;
        egui::lerp(self.radiance.x_range(), fraction as f32)
    }

    /// Instant under a horizontal position, to the whole minute.
    pub fn time(&self, x: f32) -> DateTime<Utc> {
        let fraction = f64::from((x - self.radiance.left()) / self.radiance.width());
        let seconds = self.span.duration().num_seconds() as f64 * fraction.clamp(0.0, 1.0);
        let timestamp = self.span.start.timestamp() + seconds as i64;
        DateTime::from_timestamp((timestamp + 30).div_euclid(60) * 60, 0).unwrap_or(self.span.start)
    }

    pub fn y(&self, radiance: f64) -> f32 {
        let fraction = (radiance / self.maximum) as f32;
        egui::lerp(self.radiance.bottom()..=self.radiance.top(), fraction)
    }

    pub fn radiance_at(&self, y: f32) -> f64 {
        let fraction = (self.radiance.bottom() - y) / self.radiance.height();
        self.maximum * f64::from(fraction.clamp(0.0, 1.0))
    }

    fn altitude_y(&self, altitude: f64) -> f32 {
        egui::lerp(
            self.altitude.bottom()..=self.altitude.top() + 3.0,
            (altitude / 90.0) as f32,
        )
    }
}

/// `dragged_threshold` holds the value while the line is being moved, so the
/// window search only runs once it is released.
pub fn show(
    ui: &mut Ui,
    scenario: &mut Scenario,
    results: &Results,
    dragged_threshold: &mut Option<f64>,
    dimmed: bool,
) {
    legend(ui, scenario);
    let area = ui.available_rect_before_wrap();
    let Some(frame) = results.frame_for(scenario) else {
        ui.weak("Computing the night…");
        ui.advance_cursor_after_rect(area);
        return;
    };
    let series = results
        .series
        .as_deref()
        .filter(|series| series.key.site == scenario.site && series.key.date == scenario.date());

    let threshold = dragged_threshold.unwrap_or(scenario.max_radiance);
    let usual_peak = series.and_then(|series| usual_peak(series, scenario));
    let layout = Layout::new(
        area,
        frame.display,
        chart_maximum(usual_peak, scenario.max_radiance),
    );

    let response = ui
        .interact(area, chart_id(), Sense::click_and_drag())
        .on_hover_cursor(CursorIcon::ResizeHorizontal);
    if let Some(at) = response.interact_pointer_pos() {
        scenario.set_time(layout.time(at.x));
    }

    let painter = ui.painter_at(area.expand(2.0));
    paint_night(ui, &painter, &layout, frame);
    paint_axes(ui, &painter, &layout, scenario.zone);
    paint_twilight_labels(ui, &painter, &layout, frame);
    let mut reasons = Vec::new();
    if let Some(series) = series {
        let mut faded = painter.clone();
        faded.multiply_opacity(if dimmed { 0.4 } else { 1.0 });
        reasons = paint_components(ui, &faded, &layout, scenario, results, series);
        paint_clipped_peaks(ui, &faded, &layout, scenario, series);
        paint_altitudes(ui, &faded, &layout, scenario, frame, series);
    }
    if frame.astronomical.is_empty() {
        plate(
            ui,
            &painter,
            layout.radiance.center(),
            Align2::CENTER_CENTER,
            "No astronomical night on this date: the Sun stays above −18°.",
        );
    }
    paint_windows(ui, &painter, &layout, scenario, results);
    // The baseline stays on top of the areas that rest on it.
    painter.hline(
        layout.radiance.x_range(),
        layout.radiance.bottom(),
        stroke(1.0, palette(ui).ink_secondary),
    );
    threshold_line(
        ui,
        &painter,
        &layout,
        scenario,
        threshold,
        dragged_threshold,
    );
    // Drawn last so that no line crosses their text.
    for (rect, reason) in &reasons {
        paint_reason(ui, &painter, *rect, reason);
    }

    let x = layout.x(scenario.time());
    if layout.radiance.x_range().contains(x) {
        painter.vline(
            x,
            layout.radiance.top()..=layout.altitude.bottom(),
            stroke(1.5, palette(ui).ink),
        );
    }
    if let (Some(at), Some(series)) = (response.hover_pos(), series) {
        if layout.radiance.x_range().contains(at.x) && !response.dragged() {
            let time = layout.time(at.x);
            painter.vline(
                at.x,
                layout.radiance.top()..=layout.altitude.bottom(),
                stroke(1.0, palette(ui).ink_secondary),
            );
            response.on_hover_ui_at_pointer(|ui| tooltip(ui, scenario, results, series, time));
        }
    }
    ui.advance_cursor_after_rect(area);
}

/// Largest total that lasts longer than a bright star takes to cross the
/// target: the maximum of a five-sample running median.
fn usual_peak(series: &NightSeries, scenario: &Scenario) -> Option<f64> {
    let totals: Vec<f64> = series
        .samples()
        .filter_map(|sample| shown_total(&sample.values, scenario))
        .collect();
    running_median_peak(&totals)
}

fn running_median_peak(totals: &[f64]) -> Option<f64> {
    let median = |values: &[f64]| {
        let mut values = values.to_vec();
        values.sort_by(f64::total_cmp);
        values[values.len() / 2]
    };
    totals
        .windows(5.min(totals.len()).max(1))
        .map(median)
        .max_by(f64::total_cmp)
}

/// Top of the radiance axis: the data, plus the threshold when it is near.
fn chart_maximum(brightest: Option<f64>, threshold: f64) -> f64 {
    let brightest = brightest.filter(|value| *value > 0.0);
    let reach = match brightest {
        Some(value) if threshold <= value * 2.5 => value.max(threshold * 1.08),
        Some(value) => value,
        None => threshold.max(1e-3) * 1.5,
    };
    reach * 1.06
}

/// 1, 2 or 5 times a power of ten, giving three to six steps.
fn tick_step(maximum: f64) -> f64 {
    let rough = maximum / 5.0;
    let power = 10_f64.powf(rough.log10().floor());
    [1.0, 2.0, 5.0, 10.0]
        .into_iter()
        .map(|factor| factor * power)
        .find(|step| *step >= rough)
        .unwrap_or(10.0 * power)
}

fn legend(ui: &mut Ui, scenario: &Scenario) {
    let colors = palette(ui);
    ui.horizontal(|ui| {
        ui.label(RichText::new("Towards the target").font(theme::semibold(theme::BODY)));
        ui.label(
            RichText::new(RADIANCE_UNIT)
                .font(theme::small())
                .color(colors.ink_secondary),
        );
        ui.add_space(8.0);
        for component in scenario.shown().iter() {
            let (rect, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
            ui.painter()
                .rect_filled(rect, 2.0, colors.component(component));
            ui.add_space(-3.0);
            ui.label(RichText::new(component.label()).font(theme::small()));
        }
    });
}

fn paint_night(ui: &Ui, painter: &Painter, layout: &Layout, frame: &NightFrame) {
    let colors = palette(ui);
    // Everything is twilight until proven dark.
    for rect in [layout.radiance, layout.altitude] {
        painter.rect_filled(rect, 0.0, colors.shade);
        for span in &frame.astronomical {
            painter.rect_filled(
                Rect::from_x_y_ranges(layout.x(span.start)..=layout.x(span.end), rect.y_range()),
                0.0,
                colors.surface,
            );
        }
    }
}

fn paint_twilight_labels(ui: &Ui, painter: &Painter, layout: &Layout, frame: &NightFrame) {
    let colors = palette(ui);
    let (Some(first), Some(last)) = (frame.astronomical.first(), frame.astronomical.last()) else {
        return;
    };
    for (from, to) in [
        (layout.radiance.left(), layout.x(first.start)),
        (layout.x(last.end), layout.radiance.right()),
    ] {
        if to - from > 48.0 {
            let galley =
                painter.layout_no_wrap("Twilight".into(), theme::small(), colors.ink_secondary);
            let at = pos2((from + to) / 2.0, layout.radiance.top() + 4.0);
            let rect = Align2::CENTER_TOP.anchor_size(at, galley.size());
            painter.rect_filled(rect.expand(2.0), 0.0, colors.shade);
            painter.galley(rect.min, galley, colors.ink_secondary);
        }
    }
}

/// Returns the hatched spans wide enough for text, with why they have no total.
fn paint_components(
    ui: &Ui,
    painter: &Painter,
    layout: &Layout,
    scenario: &Scenario,
    results: &Results,
    series: &NightSeries,
) -> Vec<(Rect, String)> {
    let mut reasons = Vec::new();
    let colors = palette(ui);
    let shown: Vec<Component> = scenario.shown().iter().collect();
    let painter = painter.with_clip_rect(layout.radiance);
    for run in &series.runs {
        for part in run.chunk_by(|a, b| {
            shown_total(&a.values, scenario).is_some() == shown_total(&b.values, scenario).is_some()
        }) {
            let (Some(first), Some(last)) = (part.first(), part.last()) else {
                continue;
            };
            if shown_total(&first.values, scenario).is_none() {
                let rect = Rect::from_x_y_ranges(
                    layout.x(first.time)..=layout.x(last.time),
                    layout.radiance.y_range(),
                );
                hatch(&painter, rect, colors.hatch);
                let altitude = series.key.pointing.alt_az(&series.key.site, first.time).0;
                let altitude =
                    altitude.max(series.key.pointing.alt_az(&series.key.site, last.time).0);
                let reason = results.missing_total_reason(scenario, altitude);
                if rect.width() > 110.0 {
                    reasons.push((rect, reason));
                }
                continue;
            }
            let mut floor = vec![0.0; part.len()];
            for component in &shown {
                let ceiling: Vec<f64> = part
                    .iter()
                    .zip(&floor)
                    .map(|(sample, base)| {
                        base + sample.values[component.index()].map_or(0.0, |v| v.radiance)
                    })
                    .collect();
                let edge = |levels: &[f64]| -> Vec<Pos2> {
                    part.iter()
                        .zip(levels)
                        .map(|(sample, level)| pos2(layout.x(sample.time), layout.y(*level)))
                        .collect()
                };
                let (bottom, top) = (edge(&floor), edge(&ceiling));
                let color = colors.component(*component);
                paint_band(&painter, &bottom, &top, color);
                painter.add(Shape::line(top, stroke(1.0, color)));
                // A hairline of background keeps neighbouring bands apart.
                if *component != shown[0] {
                    painter.add(Shape::line(bottom, stroke(1.5, colors.surface)));
                }
                floor = ceiling;
            }
        }
    }
    reasons
}

/// Totals above the axis are cut off, so write their value where they leave.
fn paint_clipped_peaks(
    ui: &Ui,
    painter: &Painter,
    layout: &Layout,
    scenario: &Scenario,
    series: &NightSeries,
) {
    let totals: Vec<_> = series
        .samples()
        .filter_map(|sample| Some((sample.time, shown_total(&sample.values, scenario)?)))
        .collect();
    let mut free_from = f32::NEG_INFINITY;
    for run in totals.chunk_by(|a, b| (a.1 > layout.maximum) == (b.1 > layout.maximum)) {
        let Some((time, value)) = run
            .iter()
            .filter(|(_, value)| *value > layout.maximum)
            .max_by(|a, b| a.1.total_cmp(&b.1))
        else {
            continue;
        };
        let x = layout.x(*time);
        if x - 24.0 > free_from {
            let at = pos2(x, layout.radiance.top());
            let text = format!("↑ {value:.2}");
            free_from = plate(ui, painter, at, Align2::CENTER_TOP, &text).right();
        }
    }
}

fn paint_band(painter: &Painter, bottom: &[Pos2], top: &[Pos2], color: egui::Color32) {
    let mut mesh = Mesh::default();
    for (index, (low, high)) in bottom.iter().zip(top).enumerate() {
        mesh.colored_vertex(*low, color);
        mesh.colored_vertex(*high, color);
        if index > 0 {
            let first = 2 * index as u32 - 2;
            mesh.add_triangle(first, first + 1, first + 2);
            mesh.add_triangle(first + 1, first + 2, first + 3);
        }
    }
    painter.add(mesh);
}

fn paint_reason(ui: &Ui, painter: &Painter, rect: Rect, reason: &str) {
    let colors = palette(ui);
    let width = (rect.width() - 20.0).min(190.0);
    let galley = painter.layout(reason.to_owned(), theme::small(), colors.ink, width);
    let plate = Rect::from_center_size(rect.center(), galley.size() + vec2(10.0, 6.0));
    painter.rect_filled(plate, 3.0, colors.surface);
    painter.galley(plate.min + vec2(5.0, 3.0), galley, colors.ink);
}

fn paint_altitudes(
    ui: &Ui,
    painter: &Painter,
    layout: &Layout,
    scenario: &Scenario,
    frame: &NightFrame,
    series: &NightSeries,
) {
    let colors = palette(ui);
    let painter = painter.with_clip_rect(layout.altitude);
    if let Some(limit) = active_airglow_limit(scenario) {
        let y = layout.altitude_y(limit);
        painter.extend(Shape::dashed_line(
            &[
                pos2(layout.altitude.left(), y),
                pos2(layout.altitude.right(), y),
            ],
            stroke(1.0, colors.ink_secondary),
            3.0,
            4.0,
        ));
    }
    let curve = |track: &[TrackPoint], stroke: Stroke| {
        let points: Vec<Pos2> = track
            .iter()
            .map(|point| pos2(layout.x(point.time), layout.altitude_y(point.alt)))
            .collect();
        painter.add(Shape::line(points, stroke));
    };
    let moon = colors.component(Component::Moonlight);
    curve(&frame.moon, stroke(2.0, moon));
    curve(&series.track, stroke(2.0, colors.ink));
    label_curve(ui, &painter, layout, &series.track, "Target", -1.0);
    label_curve(ui, &painter, layout, &frame.moon, "Moon", 1.0);
}

/// Name a curve at its highest point, on the side that stays in the strip.
fn label_curve(
    ui: &Ui,
    painter: &Painter,
    layout: &Layout,
    track: &[TrackPoint],
    name: &str,
    nudge: f32,
) {
    let Some(peak) = track
        .iter()
        .filter(|point| point.alt > 0.0)
        .max_by(|a, b| a.alt.total_cmp(&b.alt))
    else {
        return;
    };
    let x = (layout.x(peak.time) + nudge * 34.0).clamp(
        layout.altitude.left() + 24.0,
        layout.altitude.right() - 24.0,
    );
    let y = layout.altitude_y(peak.alt);
    let (y, anchor) = if peak.alt > 55.0 {
        (y + 5.0, Align2::CENTER_TOP)
    } else {
        (y - 5.0, Align2::CENTER_BOTTOM)
    };
    painter.text(pos2(x, y), anchor, name, theme::small(), palette(ui).ink);
}

fn paint_windows(
    ui: &Ui,
    painter: &Painter,
    layout: &Layout,
    scenario: &Scenario,
    results: &Results,
) {
    let colors = palette(ui);
    painter.text(
        pos2(layout.windows.left() - 6.0, layout.windows.center().y),
        Align2::RIGHT_CENTER,
        "Windows",
        theme::small(),
        colors.ink_secondary,
    );
    painter.rect_filled(layout.windows, 2.0, colors.shade);
    if !results.windows_are_current(scenario) {
        return;
    }
    let Some(Ok(periods)) = results.windows.as_ref().map(|windows| &windows.periods) else {
        return;
    };
    for period in periods {
        let (start, end) = (layout.x(period.start), layout.x(period.end));
        painter.rect_filled(
            Rect::from_x_y_ranges(start..=end.max(start + 2.0), layout.windows.y_range()),
            2.0,
            colors.ink,
        );
    }
}

fn paint_axes(ui: &Ui, painter: &Painter, layout: &Layout, zone: Zone) {
    let colors = palette(ui);
    let hairline = stroke(1.0, colors.hairline);
    let step = tick_step(layout.maximum);
    let decimals = (-step.log10().floor()).max(0.0) as usize;
    let mut tick = 0;
    while step * f64::from(tick) <= layout.maximum {
        let value = step * f64::from(tick);
        let y = layout.y(value);
        painter.hline(layout.radiance.x_range(), y, hairline);
        painter.text(
            pos2(layout.radiance.left() - 6.0, y),
            Align2::RIGHT_CENTER,
            format!("{value:.decimals$}"),
            theme::small_mono(),
            colors.ink_secondary,
        );
        tick += 1;
    }
    for altitude in [0.0, 90.0] {
        painter.text(
            pos2(layout.altitude.left() - 6.0, layout.altitude_y(altitude)),
            if altitude == 0.0 {
                Align2::RIGHT_BOTTOM
            } else {
                Align2::RIGHT_TOP
            },
            format!("{altitude}°"),
            theme::small_mono(),
            colors.ink_secondary,
        );
    }
    painter.hline(
        layout.altitude.x_range(),
        layout.altitude.bottom(),
        stroke(1.0, colors.ink_secondary),
    );

    let hours = layout.span.duration().num_minutes() as f32 / 60.0;
    let every = [1, 2, 3, 6]
        .into_iter()
        .find(|every| layout.radiance.width() / hours * *every as f32 >= 48.0)
        .unwrap_or(6);
    let step = every * 3600;
    let start = layout.span.start;
    let ahead = i64::from(zone.offset(start).local_minus_utc());
    let mut next = (start.timestamp() + ahead).div_euclid(step) * step + step - ahead;
    while let Some(time) = DateTime::from_timestamp(next, 0).filter(|t| *t < layout.span.end) {
        let x = layout.x(time);
        painter.vline(
            x,
            layout.altitude.bottom()..=layout.altitude.bottom() + 4.0,
            stroke(1.0, colors.ink_secondary),
        );
        painter.text(
            pos2(x, layout.altitude.bottom() + 5.0),
            Align2::CENTER_TOP,
            zone.clock(time),
            theme::small_mono(),
            colors.ink_secondary,
        );
        next += step;
    }
}

fn threshold_line(
    ui: &Ui,
    painter: &Painter,
    layout: &Layout,
    scenario: &mut Scenario,
    threshold: f64,
    dragged: &mut Option<f64>,
) {
    let above = threshold > layout.maximum;
    let y = layout.y(threshold.min(layout.maximum));
    let handle = Rect::from_x_y_ranges(layout.radiance.x_range(), y - 5.0..=y + 5.0);
    let response = ui
        .interact(handle, threshold_id(), Sense::drag())
        .on_hover_cursor(CursorIcon::ResizeVertical);
    if let Some(at) = response
        .interact_pointer_pos()
        .filter(|_| response.dragged())
    {
        *dragged = Some(round_threshold(layout.radiance_at(at.y)));
    }
    if response.drag_stopped() {
        if let Some(value) = dragged.take() {
            scenario.max_radiance = value;
        }
    }
    let colors = palette(ui);
    let active = response.hovered() || response.dragged();
    if !above {
        painter.extend(Shape::dashed_line(
            &[
                pos2(layout.radiance.left(), y),
                pos2(layout.radiance.right(), y),
            ],
            stroke(if active { 2.5 } else { 1.5 }, colors.ink),
            6.0,
            4.0,
        ));
    }
    let text = if above {
        format!("Limit {} is above the chart", format_threshold(threshold))
    } else {
        format!("Limit {}", format_threshold(threshold))
    };
    let below = y - layout.radiance.top() < 20.0;
    let (offset, anchor) = if below {
        (3.0, Align2::RIGHT_TOP)
    } else {
        (-3.0, Align2::RIGHT_BOTTOM)
    };
    plate(
        ui,
        painter,
        pos2(layout.radiance.right() - 4.0, y + offset),
        anchor,
        &text,
    );
}

fn round_threshold(value: f64) -> f64 {
    (value * 1000.0).round().max(1.0) / 1000.0
}

pub fn format_threshold(value: f64) -> String {
    format!("{value:.3}")
}

fn tooltip(
    ui: &mut Ui,
    scenario: &Scenario,
    results: &Results,
    series: &NightSeries,
    time: DateTime<Utc>,
) {
    ui.set_width(190.0);
    ui.spacing_mut().item_spacing.y = 1.0;
    let zone = scenario.zone;
    let clock = format!("{} {}", zone.clock(time), zone.name(time));
    ui.label(RichText::new(clock).font(theme::semibold(theme::BODY)));
    let altitude = scenario.pointing.alt_az(&scenario.site, time).0;
    if let Some(values) = series.at(time) {
        // Same order as the stack, top first.
        for component in Component::ALL.into_iter().rev() {
            if scenario.shown().contains(component) {
                let value = values[component.index()]
                    .map_or_else(|| "n/a".into(), |value| format_radiance(value.radiance));
                tooltip_row(ui, component, &value);
            }
        }
        let total = shown_total(&values, scenario);
        crate::widgets::fact(
            ui,
            "Total",
            &total.map_or_else(|| "n/a".into(), format_radiance),
        );
        if total.is_none() {
            ui.weak(RichText::new(results.missing_total_reason(scenario, altitude)).small());
        }
    } else {
        ui.weak(RichText::new("Outside astronomical night").small());
    }
    crate::widgets::fact(ui, "Target altitude", &format_degrees(altitude, 1));
}

fn tooltip_row(ui: &mut Ui, component: Component, value: &str) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
        ui.painter()
            .rect_filled(rect, 2.0, palette(ui).component(component));
        crate::widgets::fact(ui, component.label(), value);
    });
}

/// Move the instant by keyboard while no field is being edited.
pub fn arrow_keys(ctx: &egui::Context, scenario: &mut Scenario) {
    if ctx.memory(|memory| memory.focused().is_some()) {
        return;
    }
    let steps = ctx.input(|input| {
        input.num_presses(egui::Key::ArrowRight) as i64
            - input.num_presses(egui::Key::ArrowLeft) as i64
    });
    if steps != 0 {
        scenario.set_time(scenario.time() + Duration::minutes(5 * steps));
    }
}

#[cfg(test)]
mod tests;
