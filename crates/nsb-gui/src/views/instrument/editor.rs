// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Work on a private draft until the user applies it.

use super::Geometry;
use crate::instrument::{Instrument, Layout};
use crate::theme::{palette, sky_color};
use eframe::egui::{self, vec2, Context, DragValue, Grid, Modal, Sense, Ui};

pub struct Editor {
    pub draft: Instrument,
    pub replace: bool,
    flat: bool,
    previous_curve: Option<Vec<[f64; 2]>>,
}

impl Editor {
    pub fn new(draft: Instrument, replace: bool) -> Self {
        let flat = draft.curve.len() == 2 && draft.curve[0][1] == draft.curve[1][1];
        Self {
            draft,
            replace,
            flat,
            previous_curve: None,
        }
    }

    /// None while open, true on save.
    pub fn show(&mut self, ctx: &Context, items: &[Instrument], selected: usize) -> Option<bool> {
        let mut action = None;
        let modal = Modal::new(egui::Id::unique("instrument-editor")).show(ctx, |ui| {
            ui.set_width(590.);
            ui.heading(if self.replace {
                "Edit instrument"
            } else {
                "New instrument"
            });
            ui.separator();
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(320.);
                    geometry_fields(ui, &mut self.draft);
                    ui.separator();
                    ui.strong("Total efficiency  ·  300–650 nm");
                    ui.small("Include mirror, optics and detector losses once.");
                    self.band_fields(ui);
                });
                ui.vertical(|ui| {
                    ui.set_width(250.);
                    if let Ok(camera) = self.draft.camera() {
                        let map = Geometry::new(&camera);
                        let (rect, _) = ui.allocate_exact_size(vec2(246., 246.), Sense::hover());
                        map.paint(ui, rect, |_| sky_color(0.55));
                        ui.label(format!(
                            "{} pixels  ·  {:.3}° across",
                            map.len(),
                            map.span_deg
                        ));
                        ui.small("Increasing azimuth to the right, zenith up.");
                    }
                });
            });
            ui.separator();
            let name = self.draft.name.trim().to_owned();
            let valid = if items
                .iter()
                .enumerate()
                .any(|(i, item)| (!self.replace || i != selected) && item.name == name)
            {
                Err("Choose a different name.".to_owned())
            } else {
                self.draft.validate()
            };
            if let Err(message) = &valid {
                ui.colored_label(palette(ui).error, message);
            }
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(valid.is_ok(), egui::Button::new("Save"))
                    .clicked()
                {
                    self.draft.name = name;
                    action = Some(true);
                }
                if ui.button("Cancel").clicked() {
                    action = Some(false);
                }
            });
        });
        action.or_else(|| modal.should_close().then_some(false))
    }

    fn band_fields(&mut self, ui: &mut Ui) {
        let points = &mut self.draft.curve;
        ui.horizontal(|ui| {
            if ui
                .selectable_value(&mut self.flat, true, "Constant")
                .changed()
            {
                let [nm, _] = *points.last().unwrap();
                self.previous_curve = Some(points.clone());
                points.truncate(1);
                points.push([nm, points[0][1]]);
            }
            if ui
                .selectable_value(&mut self.flat, false, "Curve")
                .changed()
            {
                if let Some(curve) = self.previous_curve.take() {
                    *points = curve;
                }
            }
        });
        if self.flat {
            ui.horizontal(|ui| {
                ui.label("Band");
                for point in points.iter_mut() {
                    ui.add(DragValue::new(&mut point[0]).speed(1.).suffix(" nm"));
                }
            });
            ui.horizontal(|ui| {
                ui.label("Efficiency");
                efficiency(ui, &mut points[0][1]);
                points[1][1] = points[0][1];
            });
            return;
        }
        let mut change = None;
        egui::ScrollArea::vertical()
            .max_height(210.)
            .show(ui, |ui| {
                Grid::new("efficiency").show(ui, |ui| {
                    ui.label("Wavelength");
                    ui.label("Efficiency");
                    ui.end_row();
                    let n = points.len();
                    for (i, [nm, e]) in points.iter_mut().enumerate() {
                        ui.add(DragValue::new(nm).speed(1.).suffix(" nm"));
                        efficiency(ui, e);
                        if ui
                            .add_enabled(i + 1 < n, egui::Button::new("+"))
                            .on_hover_text("Insert point below")
                            .clicked()
                        {
                            change = Some((i, true));
                        }
                        if ui
                            .add_enabled(n > 2, egui::Button::new("−"))
                            .on_hover_text("Remove point")
                            .clicked()
                        {
                            change = Some((i, false));
                        }
                        ui.end_row();
                    }
                });
            });
        if let Some((i, insert)) = change {
            if insert {
                let middle = std::array::from_fn(|k| (points[i][k] + points[i + 1][k]) / 2.);
                points.insert(i + 1, middle);
            } else {
                points.remove(i);
            }
        }
    }
}

fn efficiency(ui: &mut Ui, value: &mut f64) {
    ui.add(
        DragValue::new(value)
            .speed(0.001)
            .range(0.0..=1.0)
            .min_decimals(3),
    );
}

fn geometry_fields(ui: &mut Ui, draft: &mut Instrument) {
    Grid::new("optics").show(ui, |ui| {
        ui.label("Name");
        ui.add(egui::TextEdit::singleline(&mut draft.name).desired_width(178.));
        ui.end_row();
        for (label, value, speed, unit) in [
            ("Effective area", &mut draft.area_m2, 0.1, " m²"),
            ("Focal length", &mut draft.focal_m, 0.01, " m"),
            ("Pixel width", &mut draft.width_mm, 0.1, " mm"),
            ("Rotation", &mut draft.rotation_deg, 0.5, "°"),
        ] {
            ui.label(label);
            ui.add(DragValue::new(value).speed(speed).suffix(unit));
            ui.end_row();
        }
        ui.label("Camera");
        ui.horizontal(|ui| {
            let hex = matches!(draft.layout, Layout::Hexagonal { .. });
            if ui.selectable_label(hex, "Hexagonal").clicked() && !hex {
                draft.layout = Layout::Hexagonal { rings: 3 };
            }
            if ui.selectable_label(!hex, "Square").clicked() && hex {
                draft.layout = Layout::Square { side: 7 };
            }
        });
        ui.end_row();
        match &mut draft.layout {
            Layout::Hexagonal { rings } => {
                ui.label("Rings");
                ui.add(DragValue::new(rings).range(0..=57));
            }
            Layout::Square { side } => {
                ui.label("Pixels per side");
                ui.add(DragValue::new(side).range(1..=100));
            }
        }
        ui.end_row();
    });
}
