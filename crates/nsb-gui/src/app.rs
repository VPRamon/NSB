// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! The main window: lays out the views and keeps the engine up to date.

use crate::engine::{
    self, NightUpdate, ObservingWindows, SeriesKey, SkyRequest, SkyUpdate, Wake, WindowsKey,
    WindowsUpdate, Worker,
};
use crate::model::Site;
use crate::scenario::Scenario;
use crate::theme;
use crate::views::dome::SkyPicture;
use crate::views::instrument::Instruments;
use crate::views::top_bar::SiteEntry;
use crate::views::{components, dome, night, top_bar, windows, Results};
use chrono::{DurationRound, TimeDelta, Utc};
use eframe::egui::{self, CentralPanel, Frame, Margin, Panel, Ui};
use nsb_presets::observatories;
use std::sync::Arc;

/// Older results are only faded after this delay, so quick updates do not
/// flicker while the cursor is dragged.
const FADE_DELAY: f64 = 0.35;

pub struct NsbApp {
    scenario: Scenario,
    results: Results,
    sites: Vec<SiteEntry>,
    picture: SkyPicture,
    instruments: Instruments,
    dragged_threshold: Option<f64>,
    sky: Worker<SkyRequest, SkyUpdate>,
    night: Worker<SeriesKey, NightUpdate>,
    windows: Worker<WindowsKey, WindowsUpdate>,
    sky_requested: Option<SkyRequest>,
    night_requested: Option<SeriesKey>,
    windows_requested: Option<WindowsKey>,
    /// When the results on screen stopped matching the scenario.
    stale_since: [Option<f64>; 2],
    /// Move the cursor into the dark once the first night is known.
    find_darkness: bool,
}

impl NsbApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let mut app = Self::with_context(&cc.egui_ctx, Utc::now());
        app.instruments.load(crate::instrument::Library::path());
        app
    }

    /// Start at `now` with the default site; also used without a window.
    pub fn with_context(ctx: &egui::Context, now: chrono::DateTime<Utc>) -> Self {
        theme::install(ctx);
        let sites = site_entries();
        let site = sites
            .iter()
            .find(|entry| entry.site.name == "CTAO South")
            .or(sites.first())
            .map(|entry| entry.site.clone())
            .expect("the bundled observatory catalog is not empty");
        let wake: Wake = {
            let ctx = ctx.clone();
            Arc::new(move || ctx.request_repaint())
        };
        Self {
            scenario: Scenario::new(site, now),
            results: Results::default(),
            sites,
            picture: SkyPicture::default(),
            instruments: Instruments::new(Arc::clone(&wake)),
            dragged_threshold: None,
            sky: engine::spawn_sky(Arc::clone(&wake)),
            night: engine::spawn_night(Arc::clone(&wake)),
            windows: engine::spawn_windows(wake),
            sky_requested: None,
            night_requested: None,
            windows_requested: None,
            stale_since: [None; 2],
            find_darkness: true,
        }
    }

    pub fn scenario(&self) -> &Scenario {
        &self.scenario
    }

    pub fn scenario_mut(&mut self) -> &mut Scenario {
        &mut self.scenario
    }

    pub fn results(&self) -> &Results {
        &self.results
    }

    /// True once the full-resolution sky belongs to the current scenario.
    pub fn sky_is_settled(&self) -> bool {
        self.results.sky_is_current(&self.scenario)
            && self
                .results
                .sky
                .as_ref()
                .is_some_and(|sky| sky.dome.as_ref().is_none_or(|dome| dome.is_fine()))
    }

    /// Draw one frame and exchange messages with the engine.
    pub fn draw(&mut self, ui: &mut Ui) {
        self.receive();
        night::arrow_keys(ui.ctx(), &mut self.scenario);
        let [sky_faded, night_faded] = self.faded(ui.ctx());

        let bar = Frame::new()
            .fill(ui.visuals().panel_fill)
            .inner_margin(Margin::symmetric(12, 0));
        Panel::top("top-bar")
            .exact_size(44.0)
            .frame(bar)
            .show(ui, |ui| {
                top_bar::show(ui, &mut self.scenario, &self.sites);
            });
        let errors = [&self.results.sky_error, &self.results.night_error];
        if let Some(message) = errors.into_iter().flatten().next().cloned() {
            Panel::top("error")
                .frame(bar.inner_margin(Margin::symmetric(12, 6)))
                .show(ui, |ui| {
                    ui.colored_label(ui.visuals().error_fg_color, message);
                });
        }
        Panel::right("components")
            .exact_size(336.0)
            .resizable(false)
            .frame(bar.inner_margin(Margin::symmetric(14, 10)))
            .show(ui, |ui| {
                components::show(ui, &mut self.scenario, &self.results);
                ui.separator();
                windows::show(
                    ui,
                    &mut self.scenario,
                    &self.results,
                    self.dragged_threshold,
                );
            });
        let night_height = (ui.available_height() * 0.44).clamp(250.0, 420.0);
        Panel::bottom("night")
            .exact_size(night_height)
            .frame(bar.inner_margin(Margin {
                left: 12,
                right: 4,
                top: 8,
                bottom: 4,
            }))
            .show(ui, |ui| {
                night::show(
                    ui,
                    &mut self.scenario,
                    &self.results,
                    &mut self.dragged_threshold,
                    night_faded,
                );
            });
        CentralPanel::default()
            .frame(bar.inner_margin(Margin::symmetric(12, 6)))
            .show(ui, |ui| {
                self.instruments.toolbar(ui, &mut self.picture);
                if self.instruments.visible {
                    self.instruments.show(ui, &self.scenario);
                    return;
                }
                dome::show(
                    ui,
                    &mut self.scenario,
                    &self.results,
                    &mut self.picture,
                    sky_faded,
                );
            });

        self.request();
    }

    fn receive(&mut self) {
        while let Some(update) = self.sky.try_recv() {
            match update {
                SkyUpdate::View(view) => {
                    self.results.sky = Some(view);
                    self.results.sky_error = None;
                }
                SkyUpdate::Failed(message) => self.results.sky_error = Some(message),
            }
        }
        while let Some(update) = self.night.try_recv() {
            match update {
                NightUpdate::Frame(frame) => {
                    if std::mem::take(&mut self.find_darkness)
                        && self.scenario.date() == frame.date
                        && !frame.is_astronomical_night(self.scenario.time())
                    {
                        if let Ok(time) = frame.middle().duration_trunc(TimeDelta::minutes(1)) {
                            self.scenario.set_time(time);
                        }
                    }
                    self.results.frame = Some(frame);
                }
                NightUpdate::Series(series) => {
                    self.results.series = Some(series);
                    self.results.night_error = None;
                }
                NightUpdate::Failed(message) => self.results.night_error = Some(message),
            }
        }
        while let Some(update) = self.windows.try_recv() {
            // A breakdown answers for the request that was waiting.
            let failed = |message| {
                let key = self.windows_requested.clone()?;
                let periods = Err(message);
                Some(Arc::new(ObservingWindows { key, periods }))
            };
            self.results.windows = update.map_or_else(failed, Some);
        }
    }

    /// Send whatever changed; the workers skip superseded requests.
    fn request(&mut self) {
        let sky = self.scenario.sky_request();
        if self.sky_requested.as_ref() != Some(&sky) {
            self.sky.submit(sky.clone());
            self.sky_requested = Some(sky);
        }
        let night = self.scenario.series_key();
        if self.night_requested.as_ref() != Some(&night) {
            self.night.submit(night.clone());
            self.night_requested = Some(night);
        }
        let windows = self.scenario.windows_key();
        if self.windows_requested.as_ref() != Some(&windows) {
            self.windows.submit(windows.clone());
            self.windows_requested = Some(windows);
        }
    }

    fn faded(&mut self, ctx: &egui::Context) -> [bool; 2] {
        let now = ctx.input(|input| input.time);
        let current = [
            self.results.sky_is_current(&self.scenario),
            self.results.series_is_current(&self.scenario),
        ];
        std::array::from_fn(|index| {
            if current[index] {
                self.stale_since[index] = None;
                return false;
            }
            let age = now - *self.stale_since[index].get_or_insert(now);
            if age < FADE_DELAY {
                ctx.request_repaint_after_secs((FADE_DELAY - age) as f32);
            }
            age >= FADE_DELAY
        })
    }
}

impl eframe::App for NsbApp {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        self.draw(ui);
    }
}

fn site_entries() -> Vec<SiteEntry> {
    let catalog = observatories::bundled_catalog()
        .expect("the bundled observatory catalog is checked by its own tests");
    let mut entries: Vec<SiteEntry> = catalog
        .iter()
        .map(|observatory| {
            let name = observatory.name.to_string();
            let mut search = name.to_lowercase();
            for alias in observatories::aliases_for(&name) {
                search.push('\n');
                search.push_str(&alias.to_lowercase());
            }
            let position = observatory.geodetic();
            SiteEntry {
                site: Site {
                    name,
                    longitude: position.lon.value(),
                    latitude: position.lat.value(),
                    height_m: position.height.value(),
                },
                search,
            }
        })
        .collect();
    entries.sort_by(|a, b| a.site.name.cmp(&b.site.name));
    entries
}

#[cfg(test)]
mod tests;
