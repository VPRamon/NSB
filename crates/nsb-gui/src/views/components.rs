// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Component values at the selected instant, their models and parameters.

use super::{airglow_label, Reading, Results};
use crate::model::{
    total_magnitudes, total_radiance, Atmosphere, Component, ComponentSet, Contributions,
    ModelChoice,
};
use crate::scenario::Scenario;
use crate::text::{format_radiance, RADIANCE_UNIT};
use crate::theme::{self, palette, stroke};
use eframe::egui::{
    self, pos2, vec2, Align, Color32, ComboBox, Id, Layout, Rect, RichText, Sense, Shape, Slider,
    StrokeKind, Ui,
};
use nsb::{AirglowModel, MoonlightModel, StarlightExtinction, ZodiacalExtinction};

/// Id of the switch that shows or hides a component.
pub fn toggle_id(component: Component) -> Id {
    Id::unique(("component-toggle", component.index()))
}

/// Id of the switch that shows a component alone.
pub fn solo_id(component: Component) -> Id {
    Id::unique(("component-solo", component.index()))
}

pub fn show(ui: &mut Ui, scenario: &mut Scenario, results: &Results) {
    let reading = results.reading(scenario);
    summary(ui, scenario, results, &reading);
    ui.add_space(4.0);
    let values = match &reading {
        Reading::Values { values, .. } => Some(values),
        _ => None,
    };
    let current = !matches!(reading, Reading::Values { current: false, .. });
    // Same order as the stacked chart, top first.
    for component in Component::ALL.into_iter().rev() {
        ui.separator();
        row(ui, scenario, results, component, values, current);
    }
    ui.separator();
    ui.horizontal(|ui| {
        ui.label("Atmosphere");
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            choice(
                ui,
                "atmosphere",
                &mut scenario.model.atmosphere,
                &Atmosphere::ALL.map(|profile| (profile, profile.label())),
            );
        });
    })
    .response
    .on_hover_text("Scattering and extinction profile used by airglow and moonlight.\nThe CTAO presets are application assumptions, not observatory calibrations.");
}

fn summary(ui: &mut Ui, scenario: &Scenario, results: &Results, reading: &Reading) {
    let colors = palette(ui);
    let title = match scenario.solo {
        Some(component) => format!("{} only, {}", component.label(), scenario.clock()),
        None => format!("Total at {}", scenario.clock()),
    };
    ui.label(RichText::new(title).font(theme::semibold(theme::BODY)));
    let (number, note) = match reading {
        Reading::Values { values, .. } => match total_radiance(values, scenario.shown()) {
            Some(total) => (format_radiance(total), magnitudes(values, scenario.shown())),
            None => {
                let altitude = scenario.pointing.alt_az(&scenario.site, scenario.time()).0;
                (
                    "n/a".into(),
                    results.missing_total_reason(scenario, altitude),
                )
            }
        },
        Reading::Unavailable(reason) => ("n/a".into(), reason.clone()),
        Reading::Pending => ("…".into(), String::new()),
    };
    if matches!(reading, Reading::Values { current: false, .. }) {
        ui.multiply_opacity(0.5);
    }
    ui.horizontal(|ui| {
        ui.label(RichText::new(number).font(egui::FontId::monospace(theme::LARGE)));
        ui.with_layout(Layout::left_to_right(Align::Max), |ui| {
            ui.label(
                RichText::new(RADIANCE_UNIT)
                    .font(theme::small())
                    .color(colors.ink_secondary),
            );
        });
    });
    // Two lines are always reserved, so the rows below never jump.
    let height = theme::SMALL * 2.9;
    ui.allocate_ui(vec2(ui.available_width(), height), |ui| {
        ui.set_min_height(height);
        ui.label(
            RichText::new(note)
                .font(theme::small())
                .color(colors.ink_secondary),
        );
    });
    ui.set_opacity(1.0);
}

/// The B/V line, or which components make it impossible.
fn magnitudes(values: &Contributions, shown: ComponentSet) -> String {
    if let Some((b, v)) = total_magnitudes(values, shown) {
        return format!(
            "B {b:.2}   V {v:.2} mag/arcsec²\nMonochromatic proxies, not filter photometry"
        );
    }
    let missing: Vec<&str> = shown
        .iter()
        .filter(|component| values[component.index()].is_some_and(|value| value.s10.is_none()))
        .map(Component::label)
        .collect();
    if missing.is_empty() {
        "B and V n/a for a zero radiance".into()
    } else {
        format!("B and V n/a: {} has no B/V values", missing.join(", "))
    }
}

fn row(
    ui: &mut Ui,
    scenario: &mut Scenario,
    results: &Results,
    component: Component,
    values: Option<&Contributions>,
    current: bool,
) {
    let shown = scenario.shown().contains(component);
    let total = values.and_then(|values| total_radiance(values, scenario.shown()));
    let value = values.and_then(|values| values[component.index()]);
    let share = value
        .filter(|_| shown)
        .zip(total.filter(|total| *total > 0.0))
        .map(|(value, total)| value.radiance / total);

    ui.horizontal(|ui| {
        if swatch(ui, component, shown).clicked() {
            scenario.toggle(component);
        }
        let name = RichText::new(component.label());
        let name = ui.label(if shown { name } else { name.weak() });
        if let Some(info) = results
            .series
            .as_ref()
            .and_then(|series| series.info[component.index()].as_ref())
        {
            name.on_hover_ui(|ui| {
                ui.set_max_width(380.0);
                ui.label(
                    RichText::new(format!("{} model", info.status))
                        .font(theme::semibold(theme::BODY)),
                );
                ui.label(
                    RichText::new(format!("Validated for: {}", info.validated_domain)).small(),
                );
                ui.label(RichText::new(&info.provenance).small().weak());
            });
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if !current {
                ui.multiply_opacity(0.5);
            }
            solo_button(ui, scenario, component);
            let percent = share.map_or(String::new(), |share| format!("{:.0}%", share * 100.0));
            sized_value(ui, 38.0, &percent, shown);
            let text = match (values, value) {
                (None, _) => "–".to_owned(),
                (Some(_), None) => "n/a".into(),
                (Some(_), Some(value)) => format_radiance(value.radiance),
            };
            sized_value(ui, 62.0, &text, shown);
        });
    });
    share_bar(ui, component, share);
    match component {
        Component::Moonlight => moonlight_model(ui, scenario),
        Component::Airglow => airglow_model(ui, scenario, results),
        Component::Zodiacal => zodiacal_model(ui, scenario),
        Component::Starlight => starlight_model(ui, scenario),
    }
}

fn sized_value(ui: &mut Ui, width: f32, text: &str, shown: bool) {
    ui.allocate_ui_with_layout(
        vec2(width, theme::CONTROL_HEIGHT),
        Layout::right_to_left(Align::Center),
        |ui| {
            ui.set_min_width(width);
            let text = RichText::new(text).monospace();
            ui.label(if shown { text } else { text.weak() });
        },
    );
}

/// The component's colour doubles as its on/off switch.
fn swatch(ui: &mut Ui, component: Component, shown: bool) -> egui::Response {
    let (_, rect) = ui.allocate_space(vec2(18.0, theme::CONTROL_HEIGHT));
    let enabled = component.available();
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let response = ui.interact(rect, toggle_id(component), sense);
    let color = palette(ui).component(component);
    let square = Rect::from_center_size(rect.center(), vec2(16.0, 16.0));
    if shown {
        ui.painter().rect_filled(square, 3.0, color);
        let tick = [vec2(-3.5, 0.0), vec2(-1.0, 3.0), vec2(4.0, -3.0)]
            .map(|offset| square.center() + offset);
        ui.painter()
            .add(Shape::line(tick.to_vec(), stroke(2.0, Color32::WHITE)));
    } else {
        let stroke = stroke(1.5, if enabled { color } else { palette(ui).hairline });
        ui.painter()
            .rect_stroke(square, 3.0, stroke, StrokeKind::Inside);
    }
    let action = match (enabled, shown) {
        (false, _) => "This build has no data for this component",
        (true, true) => "Hide",
        (true, false) => "Show",
    };
    response.on_hover_text(action)
}

fn solo_button(ui: &mut Ui, scenario: &mut Scenario, component: Component) {
    let solo = scenario.solo == Some(component);
    let (_, rect) = ui.allocate_space(vec2(44.0, theme::CONTROL_HEIGHT));
    let sense = if component.available() {
        Sense::click()
    } else {
        Sense::hover()
    };
    let response = ui.interact(rect, solo_id(component), sense);
    let colors = palette(ui);
    let (fill, ink) = if solo {
        (colors.ink, colors.surface)
    } else if response.hovered() {
        (colors.hover, colors.ink)
    } else {
        (colors.raised, colors.ink)
    };
    ui.painter().rect_filled(rect, 4.0, fill);
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        "Only",
        theme::small(),
        ink,
    );
    if response.clicked() {
        scenario.toggle_solo(component);
    }
    response.on_hover_text(if solo {
        "Show the previous components again"
    } else {
        "Show this component alone"
    });
}

fn share_bar(ui: &mut Ui, component: Component, share: Option<f64>) {
    let colors = palette(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 4.0), Sense::hover());
    ui.painter().rect_filled(rect, 2.0, colors.raised);
    if let Some(share) = share.filter(|share| *share > 0.0) {
        let width = (rect.width() * share as f32).max(2.0);
        ui.painter().rect_filled(
            Rect::from_min_size(rect.min, vec2(width, rect.height())),
            2.0,
            colors.component(component),
        );
    }
}

/// Full-width combo box over a fixed list.
fn choice<T: Copy + PartialEq>(ui: &mut Ui, id: &str, value: &mut T, options: &[(T, &str)]) {
    let selected = options
        .iter()
        .find(|(option, _)| option == value)
        .map_or("", |(_, label)| *label);
    ComboBox::from_id_salt(id)
        .selected_text(selected)
        .width(196.0)
        .show_ui(ui, |ui| {
            for (option, label) in options {
                ui.selectable_value(value, *option, *label);
            }
        });
}

fn labelled(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(label)
                .font(theme::small())
                .color(palette(ui).ink_secondary),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), add);
    });
}

fn moonlight_model(ui: &mut Ui, scenario: &mut Scenario) {
    labelled(ui, "Model", |ui| {
        choice(
            ui,
            "moonlight-model",
            &mut scenario.model.moonlight,
            &[
                (MoonlightModel::Jones2013Spectral, "Jones 2013 spectral"),
                (
                    MoonlightModel::KrisciunasSchaefer1991,
                    "Krisciunas & Schaefer 1991",
                ),
            ],
        );
    });
}

fn zodiacal_model(ui: &mut Ui, scenario: &mut Scenario) {
    labelled(ui, "Extinction", |ui| {
        choice(
            ui,
            "zodiacal-extinction",
            &mut scenario.model.zodiacal_extinction,
            &[
                (
                    ZodiacalExtinction::Noll2012Approx,
                    "Noll 2012 approximation",
                ),
                (
                    ZodiacalExtinction::DirectRayleighMie,
                    "Direct transmission, site atmosphere",
                ),
                (ZodiacalExtinction::None, "None (above the atmosphere)"),
            ],
        );
    });
}

fn starlight_model(ui: &mut Ui, scenario: &mut Scenario) {
    labelled(ui, "Extinction", |ui| {
        choice(
            ui,
            "starlight-extinction",
            &mut scenario.model.starlight_extinction,
            &[
                (
                    StarlightExtinction::SolarShapeFirstOrder,
                    "Solar shape, first order",
                ),
                (StarlightExtinction::None, "None (above the atmosphere)"),
            ],
        );
    });
}

fn airglow_model(ui: &mut Ui, scenario: &mut Scenario, results: &Results) {
    labelled(ui, "Model", |ui| {
        let options = [
            None,
            Some(AirglowModel::ParanalPalaceOxygenV1),
            Some(AirglowModel::ParanalPalaceV1),
        ]
        .map(|airglow| {
            let model = ModelChoice {
                airglow,
                ..scenario.model
            };
            (airglow, airglow_label(&model))
        });
        choice(ui, "airglow-model", &mut scenario.model.airglow, &options);
    });
    solar_flux(ui, scenario, results);
}

const FLUX_RANGE: std::ops::RangeInclusive<f64> = 60.0..=260.0;

fn solar_flux(ui: &mut Ui, scenario: &mut Scenario, results: &Results) {
    let resolved = results
        .series
        .as_ref()
        .map(|series| &series.solar_flux)
        .and_then(|flux| flux.as_ref().ok());
    let automatic = scenario.model.f107_sfu.is_none();
    let mut value = scenario
        .model
        .f107_sfu
        .or(resolved.map(|flux| flux.sfu))
        .unwrap_or(100.0)
        // The slider moves in whole units and would report a change otherwise.
        .round();
    let range = resolved.and_then(|flux| flux.training_range);

    ui.horizontal(|ui| {
        ui.label(
            RichText::new("F10.7")
                .font(theme::small())
                .color(palette(ui).ink_secondary),
        )
        .on_hover_text("Solar radio flux at 10.7 cm, which scales airglow");
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let auto = ui.selectable_label(automatic, "Auto");
            if auto.clicked() {
                scenario.model.f107_sfu = automatic.then_some(value);
            }
            if let Some(flux) = resolved.filter(|_| automatic) {
                auto.on_hover_text(format!(
                    "From the bundled solar-activity data\n{}",
                    flux.source
                ));
            }
            sized_value(ui, 52.0, &format!("{value:.0} sfu"), true);
            ui.spacing_mut().slider_width = ui.available_width() - 8.0;
            let slider = ui.add(
                Slider::new(&mut value, FLUX_RANGE)
                    .show_value(false)
                    .step_by(1.0),
            );
            if slider.changed() {
                scenario.model.f107_sfu = Some(value);
            }
            if let Some((low, high)) = range {
                training_range(ui, slider.rect, low, high);
                let relation = if (low..=high).contains(&value) {
                    "Inside"
                } else {
                    "Outside"
                };
                slider.on_hover_text(format!(
                    "{relation} the {low:.0}–{high:.0} sfu interval the Oxygen model was fitted on"
                ));
            }
        });
    });
}

/// Bracket under the slider rail over the interval used to fit the model.
fn training_range(ui: &Ui, slider: Rect, low: f64, high: f64) {
    let handle = slider.height() / 2.5;
    let rail = slider.x_range().shrink(handle);
    let x = |value: f64| {
        let position = (value - FLUX_RANGE.start()) / (FLUX_RANGE.end() - FLUX_RANGE.start());
        egui::lerp(rail, position as f32)
    };
    let y = slider.bottom() - 1.0;
    let stroke = stroke(1.5, palette(ui).ink_secondary);
    ui.painter().hline(x(low)..=x(high), y, stroke);
    for end in [low, high] {
        ui.painter()
            .line_segment([pos2(x(end), y - 3.0), pos2(x(end), y)], stroke);
    }
}
