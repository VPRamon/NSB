// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Observing windows below the radiance limit.

use super::night::format_threshold;
use super::Results;
use crate::engine::effective_min_altitude;
use crate::ephemeris::{self, ASTRONOMICAL_NIGHT};
use crate::scenario::Scenario;
use crate::text::{self, format_duration, format_number, format_radiance};
use crate::theme::{self, palette};
use crate::widgets::value_field;
use chrono::Duration;
use eframe::egui::{Align, Button, Layout, RichText, ScrollArea, Ui};

pub fn show(ui: &mut Ui, scenario: &mut Scenario, results: &Results, dragged: Option<f64>) {
    ui.label(RichText::new("Observing windows").font(theme::semibold(theme::BODY)));
    limits(ui, scenario, dragged);
    ui.add_space(2.0);

    if !results.windows_are_current(scenario) || dragged.is_some() {
        ui.weak("Searching…");
        return;
    }
    let Some(windows) = &results.windows else {
        return;
    };
    match &windows.periods {
        Err(message) => {
            ui.label(RichText::new(message).color(palette(ui).error));
        }
        Ok(periods) if periods.is_empty() => no_windows(ui, scenario, results),
        Ok(periods) => {
            ScrollArea::vertical()
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let zone = scenario.zone;
                    for period in periods {
                        let middle = period.start + period.duration() / 2;
                        let label =
                            format!("{} – {}", zone.clock(period.start), zone.clock(period.end));
                        if jump_row(ui, &label, &format_duration(period.duration()))
                            .on_hover_text(format!(
                                "{} – {} {}\nClick to go to the middle",
                                zone.date_and_clock(period.start),
                                zone.date_and_clock(period.end),
                                zone.name(period.end)
                            ))
                            .clicked()
                        {
                            scenario.set_time(middle);
                        }
                    }
                    darkest(ui, scenario, results);
                });
        }
    }
}

fn limits(ui: &mut Ui, scenario: &mut Scenario, dragged: Option<f64>) {
    ui.horizontal(|ui| {
        ui.label("Total up to");
        let shown = format_threshold(dragged.unwrap_or(scenario.max_radiance));
        let (_, value) = value_field(ui, "limit", &shown, 52.0, |input| {
            text::parse_number(input, "Limit", 0.0, 1000.0)
        });
        if let Some(value) = value {
            scenario.max_radiance = value;
        }
        ui.label("above");
        let shown = format_number(scenario.min_altitude);
        let (_, value) = value_field(ui, "min-altitude", &shown, 28.0, |input| {
            text::parse_number(input, "Altitude", 0.0, 90.0)
        });
        if let Some(value) = value {
            scenario.min_altitude = value;
        }
        ui.label("° altitude");
    });
    ui.horizontal(|ui| {
        ui.label("with the Sun below");
        let shown = format_number(scenario.max_sun_altitude);
        let (_, value) = value_field(ui, "max-sun-altitude", &shown, 36.0, |input| {
            text::parse_number(input, "Sun altitude", -90.0, ASTRONOMICAL_NIGHT)
        });
        if let Some(value) = value {
            scenario.max_sun_altitude = value;
        }
        ui.label("°");
    })
    .response
    .on_hover_text("NSB covers astronomical night only, so −18° is the highest limit.");
    let effective =
        effective_min_altitude(scenario.min_altitude, &scenario.model, scenario.shown());
    if effective > scenario.min_altitude {
        ui.label(
            RichText::new(format!(
                "Searched above {effective:.0}°, where Oxygen airglow is defined"
            ))
            .font(theme::small())
            .color(palette(ui).ink_secondary),
        );
    }
}

fn no_windows(ui: &mut Ui, scenario: &mut Scenario, results: &Results) {
    let night = results
        .frame_for(scenario)
        .is_some_and(|frame| !frame.astronomical.is_empty());
    if !night {
        ui.label("None: there is no astronomical night on this date.");
        return;
    }
    let limit = scenario.max_sun_altitude;
    let midnight = scenario.site.noon_before_night(scenario.date()) + Duration::hours(12);
    if ephemeris::sun_alt_az(&scenario.site, midnight).0 > limit {
        let limit = format_number(limit);
        ui.label(format!("None: the Sun stays above {limit}° all night."));
        self::darkest(ui, scenario, results);
        return;
    }
    let darkest = results
        .series
        .as_ref()
        .and_then(|series| series.darkest(scenario.shown()));
    match darkest {
        Some((_, radiance)) if radiance > scenario.max_radiance => {
            ui.label("None: the sky stays above the limit all night.");
        }
        Some(_) => {
            ui.label(
                "None: the target is too low, or the Sun too high, while the sky is dark enough.",
            );
        }
        None => {
            ui.label("None: the target never reaches the searched altitude.");
        }
    }
    self::darkest(ui, scenario, results);
}

fn darkest(ui: &mut Ui, scenario: &mut Scenario, results: &Results) {
    if !results.series_is_current(scenario) {
        return;
    }
    let Some((time, radiance)) = results
        .series
        .as_ref()
        .and_then(|series| series.darkest(scenario.shown()))
    else {
        return;
    };
    let label = format!("Darkest at {}", scenario.zone.clock(time));
    if jump_row(ui, &label, &format_radiance(radiance))
        .on_hover_text("Lowest total sampled during astronomical night\nClick to go there")
        .clicked()
    {
        scenario.set_time(time);
    }
}

/// Full-width row that moves the time cursor when clicked.
fn jump_row(ui: &mut Ui, label: &str, value: &str) -> eframe::egui::Response {
    ui.with_layout(Layout::top_down_justified(Align::Min), |ui| {
        ui.add(Button::new(label).right_text(RichText::new(value).monospace()))
    })
    .inner
}
