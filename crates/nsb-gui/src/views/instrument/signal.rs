// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Incident rate on the effective aperture and per-pixel camera rates.

use super::{Geometry, Instrument, SkyScale};
use crate::theme::{self, palette, sky_color, stroke};
use crate::widgets::fact;
use eframe::egui::{self, vec2, Align2, Color32, Sense, Ui, UiBuilder};
use nsb_instrument::{CameraSignal, PixelSignal};

pub fn show(
    ui: &mut Ui,
    item: &Instrument,
    map: &Geometry,
    signal: &CameraSignal,
    detected: &mut bool,
    scales: &mut [SkyScale; 2],
    stars: bool,
) {
    ui.horizontal(|ui| {
        ui.strong("Camera");
        ui.selectable_value(detected, false, "Incident");
        ui.selectable_value(detected, true, "Detected");
        ui.label("MHz / pixel");
        ui.separator();
        ui.label(format!(
            "{} pixels   ·   {}–{} nm",
            map.len(),
            item.curve[0][0],
            item.curve.last().unwrap()[0]
        ));
        if stars {
            ui.small("Solar spectrum assumed for stars").on_hover_text(
                "Stars are spread over about 0.46°. Individual bright stars are not resolved.",
            );
        }
    });
    let rate = |p: &PixelSignal| {
        if *detected {
            p.detected.value() / 1e6
        } else {
            p.incident.value() / 1e6
        }
    };
    let scale = &mut scales[usize::from(*detected)];
    let dark = signal.pixels.iter().all(|p| rate(p) == 0.);
    if !dark && !scale.locked {
        scale.follow(
            &signal
                .pixels
                .iter()
                .map(|p| rate(p) as f32)
                .collect::<Vec<_>>(),
        );
    }
    let area = ui.available_rect_before_wrap().shrink2(vec2(0., 4.));
    let (left, rest) = area.split_left_right_at_x(area.left() + 192.);
    let (rest, right) = rest.split_left_right_at_x(area.right() - 217.);
    let (camera, legend) = rest.split_left_right_at_x(rest.right() - 96.);
    let hovered = map.paint(ui, camera, |i| {
        sky_color(scale.position(rate(&signal.pixels[i])))
    });
    ui.scope_builder(UiBuilder::new().max_rect(legend), |ui| {
        if dark {
            ui.label(
                "All pixels
0 MHz",
            );
        } else {
            super::super::dome::scale_bar(ui, scale, "Camera rate, MHz per pixel");
        }
    });
    ui.scope_builder(UiBuilder::new().max_rect(left), |ui| {
        let total = signal
            .pixels
            .iter()
            .map(|p| p.incident.value())
            .sum::<f64>();
        mirror(ui, item.area_m2, total);
    });
    ui.scope_builder(UiBuilder::new().max_rect(right), |ui| {
        let index = hovered.unwrap_or(0);
        pixel(ui, index, &signal.pixels[index]);
    });
    ui.advance_cursor_after_rect(area);
}

fn mirror(ui: &mut Ui, area: f64, total: f64) {
    ui.strong("Mirror  ·  incident");
    let mean = total / area;
    // Absolute scale across instruments and times. IdealOptics has no spatial variation.
    let position = ((mean.log10() - 6.) / 6.).clamp(0., 1.) as f32;
    let size = (ui.available_height() - 127.).clamp(58., 135.);
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), size), Sense::hover());
    let radius = size / 2. - 3.;
    ui.painter().circle(
        rect.center(),
        radius,
        sky_color(position),
        stroke(1.5, palette(ui).ink_secondary),
    );
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        format!("{area} m²"),
        theme::semibold(14.),
        if position > 0.6 {
            Color32::BLACK
        } else {
            Color32::WHITE
        },
    );
    response.on_hover_text(
        "Uniform effective aperture. Fixed logarithmic colour from 10⁶ to 10¹² photons/s/m².",
    );
    ui.small("Photons/s in the camera field");
    ui.monospace(format!("{total:.4e}"));
    ui.small("Mean photons/s/m²");
    ui.monospace(format!("{mean:.4e}"));
    ui.small("Ideal optics · uniform aperture");
}

// Keep small positive rates distinct from zero and large rates inside the panel.
fn mhz(hz: f64, digits: usize) -> String {
    let value = hz / 1e6;
    if value != 0. && !(10_f64.powi(-(digits as i32))..1e5).contains(&value) {
        format!("{value:.2e}")
    } else {
        format!("{value:.digits$}")
    }
}

fn pixel(ui: &mut Ui, index: usize, p: &PixelSignal) {
    ui.strong(format!("Pixel {}  ·  MHz", index + 1));
    ui.small("Hover over a pixel to inspect it.");
    ui.separator();
    fact(ui, "Incident", &mhz(p.incident.value(), 3));
    fact(ui, "Detected", &mhz(p.detected.value(), 3));
    ui.separator();
    egui::Grid::new("pixel-rates")
        .min_col_width(0.)
        .spacing(vec2(9., 6.))
        .show(ui, |ui| {
            ui.small("Component");
            ui.small("Incident");
            ui.small("Detected");
            ui.end_row();
            for c in &p.components {
                ui.small(c.name);
                for r in [c.incident, c.detected] {
                    ui.label(egui::RichText::new(mhz(r.value(), 2)).font(theme::small_mono()));
                }
                ui.end_row();
            }
        });
}
