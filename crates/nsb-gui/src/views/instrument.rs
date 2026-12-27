// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Instrument library and a synchronized mirror and camera view.

mod editor;
mod geometry;
mod signal;

use super::dome::{SkyPicture, SkyScale};
use crate::engine::{
    instrument::{CameraWorker, Request},
    Wake,
};
use crate::instrument::{Instrument, Library};
use crate::scenario::Scenario;
use crate::theme::palette;
use editor::Editor;
use eframe::egui::{self, Ui};
pub(super) use geometry::Edge;
use geometry::Geometry;
use std::path::PathBuf;

pub(crate) struct Instruments {
    pub visible: bool,
    library: Library,
    path: Option<PathBuf>,
    warning: Option<String>,
    selected: usize,
    editor: Option<Editor>,
    deleting: bool,
    footprint: bool,
    geometry: Option<Geometry>,
    worker: CameraWorker,
    detected: bool,
    scales: [SkyScale; 2],
}

impl Instruments {
    pub fn new(wake: Wake) -> Self {
        Self {
            visible: false,
            library: Library::default(),
            path: None,
            warning: None,
            selected: 0,
            editor: None,
            deleting: false,
            footprint: false,
            geometry: None,
            worker: CameraWorker::new(wake),
            detected: true,
            scales: [SkyScale::default(); 2],
        }
    }

    /// The headless app never reads or modifies the user's library.
    pub fn load(&mut self, path: Result<PathBuf, String>) {
        match path.and_then(|path| {
            Library::load(&path)
                .map(|lib| (path.clone(), lib))
                .map_err(|e| format!("{}: {e}", path.display()))
        }) {
            Ok((path, library)) => {
                self.path = Some(path);
                self.library = library;
            }
            Err(error) => self.warning = Some(format!("Session only. Cannot load {error}")),
        }
    }

    fn persist(&mut self) {
        if let Some(path) = &self.path {
            self.warning = self.library.save(path).err().map(|e| {
                format!(
                    "Changes in memory only. Cannot save {}: {e}",
                    path.display()
                )
            });
        }
    }

    pub fn toolbar(&mut self, ui: &mut Ui, picture: &mut SkyPicture) {
        let before = self.selected;
        let old_overlay = self.footprint;
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.visible, false, "Sky");
            if ui
                .selectable_value(&mut self.visible, true, "Instruments")
                .changed()
                && self.geometry.is_none()
            {
                self.footprint = true;
            }
            ui.separator();
            let items = &self.library.instruments;
            if self.visible {
                if let Some(item) = items.get(self.selected) {
                    egui::ComboBox::from_id_salt("instrument")
                        .width(176.)
                        .truncate()
                        .selected_text(&item.name)
                        .show_ui(ui, |ui| {
                            for (i, item) in items.iter().enumerate() {
                                ui.selectable_value(&mut self.selected, i, &item.name);
                            }
                        });
                }
                if ui.button("+ New").clicked() {
                    let mut item = Instrument::synthetic();
                    item.name.clear();
                    self.editor = Some(Editor::new(item, false));
                }
                if let Some(item) = items.get(self.selected) {
                    if ui.button("Edit").clicked() {
                        self.editor = Some(Editor::new(item.clone(), true));
                    }
                    if ui.button("Duplicate").clicked() {
                        let mut copy = item.clone();
                        copy.name.push_str(" copy");
                        self.editor = Some(Editor::new(copy, false));
                    }
                    if ui.button("Delete").clicked() {
                        self.deleting = true;
                    }
                }
            } else if let Some(item) = items.get(self.selected) {
                ui.checkbox(&mut self.footprint, "Field of view");
                if self.footprint {
                    if let Some(map) = &self.geometry {
                        ui.label(format!("{:.3}° across", map.span_deg));
                    }
                    ui.add(egui::Label::new(&item.name).truncate());
                }
            }
        });
        if self.dialogs(ui)
            || self.selected != before
            || old_overlay != self.footprint
            || (self.visible && self.geometry.is_none() && !self.library.instruments.is_empty())
        {
            self.geometry = self
                .library
                .instruments
                .get(self.selected)
                .and_then(|item| item.camera().ok())
                .map(|camera| Geometry::new(&camera));
            picture.footprint = match &self.geometry {
                Some(g) if self.footprint => g.boundary(),
                _ => Vec::new(),
            };
        }
    }

    fn dialogs(&mut self, ui: &Ui) -> bool {
        let items = &mut self.library.instruments;
        if let Some(editor) = &mut self.editor {
            let Some(save) = editor.show(ui.ctx(), items, self.selected) else {
                return false;
            };
            let editor = self.editor.take().unwrap();
            if !save {
                return false;
            }
            if editor.replace {
                items[self.selected] = editor.draft;
            } else {
                self.selected = items.len();
                items.push(editor.draft);
            }
            self.persist();
            return true;
        }
        if self.deleting {
            let mut delete = false;
            let response =
                egui::Modal::new(egui::Id::unique("delete-instrument")).show(ui.ctx(), |ui| {
                    ui.set_width(300.);
                    ui.label(format!("Delete {}?", items[self.selected].name));
                    ui.horizontal(|ui| {
                        delete = ui.button("Delete").clicked();
                        if ui.button("Cancel").clicked() {
                            self.deleting = false;
                        }
                    });
                });
            if response.should_close() || delete {
                self.deleting = false;
            }
            if delete {
                items.remove(self.selected);
                self.selected = self.selected.min(items.len().saturating_sub(1));
                self.persist();
                return true;
            }
        }
        false
    }

    pub fn show(&mut self, ui: &mut Ui, scenario: &Scenario) {
        if let Some(error) = &self.warning {
            ui.colored_label(palette(ui).error, error);
        }
        let Some(item) = self.library.instruments.get(self.selected) else {
            ui.label("Choose + New to create an instrument from the synthetic template.");
            return;
        };
        let Some(map) = self.geometry.as_ref() else {
            return;
        };
        if let Some(reason) = super::no_night_reason(scenario) {
            ui.label(reason);
            return;
        }
        let request = Request {
            sky: scenario.sky_request(),
            shown: scenario.shown(),
            instrument: item.clone(),
        };
        match self.worker.signal(request) {
            None => {
                ui.spinner();
                ui.label("Evaluating camera…");
            }
            Some(Err(message)) => {
                ui.colored_label(palette(ui).error, message);
            }
            Some(Ok(signal)) => {
                signal::show(
                    ui,
                    item,
                    map,
                    signal,
                    &mut self.detected,
                    &mut self.scales,
                    scenario
                        .shown()
                        .contains(crate::model::Component::Starlight),
                );
            }
        }
    }
}
