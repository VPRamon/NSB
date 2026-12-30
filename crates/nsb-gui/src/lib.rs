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
    launch(Box::new(|cc| Ok(Box::new(NsbApp::new(cc)))))
}

/// Exercise window creation and a real sky evaluation before closing.
#[doc(hidden)]
pub fn run_smoke_test() -> Result<(), String> {
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    };
    use std::time::Duration;

    struct SmokeTest {
        app: NsbApp,
        ready: Arc<AtomicBool>,
    }

    impl eframe::App for SmokeTest {
        fn ui(&mut self, ui: &mut eframe::egui::Ui, _: &mut eframe::Frame) {
            self.app.draw(ui);
            let results = self.app.results();
            if results.sky_is_current(self.app.scenario())
                && results.sky.as_ref().is_some_and(|sky| sky.dome.is_some())
            {
                self.ready.store(true, Ordering::Relaxed);
                ui.ctx()
                    .send_viewport_cmd(eframe::egui::ViewportCommand::Close);
            } else {
                ui.ctx().request_repaint_after(Duration::from_millis(100));
            }
        }
    }

    let ready = Arc::new(AtomicBool::new(false));
    let state = Arc::clone(&ready);
    launch(Box::new(move |cc| {
        let instant = chrono::DateTime::parse_from_rfc3339("2026-06-19T03:00:00Z")?.to_utc();
        Ok(Box::new(SmokeTest {
            app: NsbApp::with_context(&cc.egui_ctx, instant),
            ready: state,
        }))
    }))
    .map_err(|error| error.to_string())?;
    if ready.load(Ordering::Relaxed) {
        Ok(())
    } else {
        Err("the window closed before the first sky evaluation".into())
    }
}

fn launch(creator: eframe::AppCreator<'_>) -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([1100.0, 700.0]),
        ..Default::default()
    };
    eframe::run_native("NSB — Night Sky Brightness", options, creator)
}
