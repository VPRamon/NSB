// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! The panels of the main window.
//!
//! Views read the latest results and change the [`Scenario`]; the application
//! turns scenario changes into engine requests afterwards.

pub mod components;
pub mod dome;
pub(crate) mod instrument;
pub mod night;
pub mod site_map;
pub mod top_bar;
pub mod windows;

use crate::engine::{NightFrame, NightSeries, ObservingWindows, SkyView};
use crate::ephemeris;
use crate::model::{total_radiance, Component, Contributions, ModelChoice};
use crate::scenario::Scenario;
use crate::text::format_degrees;
use std::sync::Arc;

/// Latest answers from the engine, possibly for an earlier scenario.
#[derive(Default)]
pub struct Results {
    pub sky: Option<Arc<SkyView>>,
    pub frame: Option<Arc<NightFrame>>,
    pub series: Option<Arc<NightSeries>>,
    pub windows: Option<Arc<ObservingWindows>>,
    /// Why the latest sky or night request failed, if it did.
    pub sky_error: Option<String>,
    pub night_error: Option<String>,
}

/// What can be said about the target at the selected instant.
pub enum Reading {
    Values {
        values: Contributions,
        /// False while an earlier scenario is still being shown.
        current: bool,
    },
    /// No number applies; the text says why.
    Unavailable(String),
    Pending,
}

impl Results {
    pub fn frame_for(&self, scenario: &Scenario) -> Option<&NightFrame> {
        self.frame
            .as_deref()
            .filter(|frame| frame.site == scenario.site && frame.date == scenario.date())
    }

    pub fn sky_is_current(&self, scenario: &Scenario) -> bool {
        self.sky
            .as_ref()
            .is_some_and(|sky| sky.request == scenario.sky_request())
    }

    pub fn series_is_current(&self, scenario: &Scenario) -> bool {
        self.series
            .as_ref()
            .is_some_and(|series| series.key == scenario.series_key())
    }

    pub fn windows_are_current(&self, scenario: &Scenario) -> bool {
        self.windows
            .as_ref()
            .is_some_and(|windows| windows.key == scenario.windows_key())
    }

    /// Component values at the selected instant: the exact evaluation if it
    /// has arrived, otherwise the night series between its samples.
    pub fn reading(&self, scenario: &Scenario) -> Reading {
        if let Some(reason) = no_night_reason(scenario) {
            return Reading::Unavailable(reason);
        }
        if scenario.pointing.alt_az(&scenario.site, scenario.time()).0 < 0.0 {
            return Reading::Unavailable("The target is below the horizon.".into());
        }
        let exact = self
            .sky
            .as_ref()
            .filter(|sky| sky.request == scenario.sky_request())
            .map(|sky| sky.target);
        let interpolated = || {
            self.series
                .as_ref()
                .filter(|series| series.key == scenario.series_key())
                .and_then(|series| series.at(scenario.time()))
        };
        if let Some(values) = exact.or_else(interpolated) {
            return Reading::Values {
                values,
                current: true,
            };
        }
        match &self.sky {
            Some(sky) if sky.dome.is_some() => Reading::Values {
                values: sky.target,
                current: false,
            },
            _ => Reading::Pending,
        }
    }

    /// Why the sum of the shown components is missing at `altitude`.
    pub fn missing_total_reason(&self, scenario: &Scenario, altitude: f64) -> String {
        let shown = scenario.shown();
        if shown.is_empty() {
            return "Turn on a component to see a total.".into();
        }
        if altitude < 0.0 {
            return "The target is below the horizon.".into();
        }
        if shown.contains(Component::Airglow) {
            if let Some(limit) = scenario
                .model
                .airglow_min_altitude()
                .filter(|limit| altitude < *limit)
            {
                return format!("Oxygen airglow is not defined below {limit}° altitude.");
            }
            if let Some(Err(message)) = self.series.as_ref().map(|series| &series.solar_flux) {
                return message.clone();
            }
        }
        "A shown component has no value here.".into()
    }
}

/// Why nothing is evaluated at the selected instant, if it is not dark.
pub fn no_night_reason(scenario: &Scenario) -> Option<String> {
    let altitude = ephemeris::sun_alt_az(&scenario.site, scenario.time()).0;
    if altitude < ephemeris::ASTRONOMICAL_NIGHT {
        return None;
    }
    let phase = if altitude > 0.0 {
        "Daylight"
    } else {
        "Twilight"
    };
    Some(format!(
        "{phase}: the Sun is at {}. NSB covers astronomical night only, with the Sun below −18°.",
        format_degrees(altitude, 0)
    ))
}

/// Whether the Oxygen limit applies to the totals being shown.
pub fn active_airglow_limit(scenario: &Scenario) -> Option<f64> {
    scenario
        .model
        .airglow_min_altitude()
        .filter(|_| scenario.shown().contains(Component::Airglow))
}

/// Total of the shown components.
pub fn shown_total(values: &Contributions, scenario: &Scenario) -> Option<f64> {
    total_radiance(values, scenario.shown())
}

pub fn airglow_label(model: &ModelChoice) -> &'static str {
    match model.airglow {
        None => "Automatic",
        Some(nsb::AirglowModel::ParanalPalaceV1) => "PALACE continuum",
        Some(nsb::AirglowModel::ParanalPalaceOxygenV1) => "PALACE continuum + Oxygen",
        Some(other) => other.as_str(),
    }
}
