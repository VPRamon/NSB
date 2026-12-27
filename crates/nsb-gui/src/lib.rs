// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Native desktop interface for the NSB scientific library.

pub mod app;
pub mod clock;
pub mod engine;
pub mod ephemeris;
mod instrument;
pub mod model;
pub mod scenario;
pub mod text;
pub mod theme;
pub mod views;
mod widgets;

pub use app::NsbApp;

/// Launch the native NSB desktop application.
pub fn run() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([1100.0, 700.0]),
        ..Default::default()
    };
    eframe::run_native(
        "NSB — Night Sky Brightness",
        options,
        Box::new(|cc| Ok(Box::new(NsbApp::new(cc)))),
    )
}
