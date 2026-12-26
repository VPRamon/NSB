// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Site, night, instant, target and theme.

use super::site_map;
use crate::clock::Zone;
use crate::model::{Frame, Site};
use crate::scenario::Scenario;
use crate::text;
use crate::theme;
use crate::widgets::{menu_button, segmented, step_button, text_edit, value_field};
use chrono::{DateTime, Datelike, Duration, NaiveDate, Utc};
use eframe::egui::{
    self, Id, Popup, PopupCloseBehavior, RichText, ScrollArea, TextEdit, ThemePreference, Ui,
};

/// An observatory offered by name.
pub struct SiteEntry {
    pub site: Site,
    /// Lower-case name and aliases, for searching.
    pub search: String,
}

pub fn show(ui: &mut Ui, scenario: &mut Scenario, sites: &[SiteEntry]) {
    ui.horizontal_centered(|ui| {
        site_menu(ui, scenario, sites);
        ui.separator();
        night_controls(ui, scenario);
        ui.separator();
        time_controls(ui, scenario);
        ui.separator();
        target_controls(ui, scenario);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            theme_menu(ui);
        });
    });
}

/// How the site menu offers places.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum SitePicker {
    #[default]
    List,
    Map,
}

fn site_menu(ui: &mut Ui, scenario: &mut Scenario, sites: &[SiteEntry]) {
    let button = ui
        .scope(|ui| {
            ui.set_max_width(190.0);
            menu_button(ui, &scenario.site.name)
        })
        .inner
        .on_hover_ui(|ui| {
            ui.label(format!(
                "Longitude {:.4}°, latitude {:.4}°, height {:.0} m",
                scenario.site.longitude, scenario.site.latitude, scenario.site.height_m
            ));
        });
    let picker_id = Id::unique("site-picker");
    let picker = ui.data(|d| d.get_temp(picker_id)).unwrap_or_default();
    Popup::menu(&button)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.set_width(match picker {
                SitePicker::List => 334.0,
                SitePicker::Map => 640.0,
            });
            let choices = [
                (SitePicker::List, "Observatories"),
                (SitePicker::Map, "Map"),
            ];
            let other = ui.horizontal(|ui| segmented(ui, picker, &choices)).inner;
            if let Some(picker) = other {
                ui.data_mut(|d| d.insert_temp(picker_id, picker));
            }
            match picker {
                SitePicker::List => {
                    if let Some(site) = site_list(ui, scenario, sites, button.clicked()) {
                        scenario.set_site(site);
                        ui.close();
                    }
                }
                SitePicker::Map => {
                    if let Some(site) = site_map::show(ui, &scenario.site, sites) {
                        scenario.set_site(site);
                    }
                    ui.weak("Scroll to zoom, drag to move. A new place is at sea level until you type its height.");
                }
            }
            ui.separator();
            custom_site(ui, scenario);
        });
}

/// Observatories by name; returns the one that was chosen.
fn site_list(
    ui: &mut Ui,
    scenario: &Scenario,
    sites: &[SiteEntry],
    just_opened: bool,
) -> Option<Site> {
    let query_id = Id::unique("site-search");
    let mut query: String = ui.data(|d| d.get_temp(query_id)).unwrap_or_default();
    let search = text_edit(
        ui,
        TextEdit::singleline(&mut query)
            .hint_text("Search observatories")
            .desired_width(f32::INFINITY),
    );
    if just_opened {
        search.request_focus();
    }
    let needle = query.trim().to_lowercase();
    ui.data_mut(|d| d.insert_temp(query_id, query));

    let matches: Vec<_> = sites
        .iter()
        .filter(|entry| entry.search.contains(&needle))
        .collect();
    let confirmed = search.lost_focus()
        && !needle.is_empty()
        && ui.input(|input| input.key_pressed(egui::Key::Enter));
    let mut chosen = confirmed.then(|| matches.first().copied()).flatten();
    ScrollArea::vertical()
        .max_height(280.0)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.with_layout(egui::Layout::top_down_justified(egui::Align::Min), |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for entry in &matches {
                    let selected = entry.site == scenario.site;
                    if ui
                        .selectable_label(selected, entry.site.name.as_str())
                        .clicked()
                    {
                        chosen = Some(entry);
                    }
                }
                if matches.is_empty() {
                    ui.weak("No observatory matches. Enter coordinates below.");
                }
            });
        });
    chosen.map(|entry| {
        ui.data_mut(|d| d.remove_temp::<String>(query_id));
        entry.site.clone()
    })
}

fn custom_site(ui: &mut Ui, scenario: &mut Scenario) {
    let current = scenario.site.clone();
    let mut edited = current.clone();
    for (label, unit, field, limit) in [
        (
            "Longitude",
            "° East",
            &mut edited.longitude,
            (-180.0, 180.0),
        ),
        ("Latitude", "° North", &mut edited.latitude, (-90.0, 90.0)),
        ("Height", "m", &mut edited.height_m, (-500.0, 10_000.0)),
    ] {
        ui.horizontal(|ui| {
            let name_size = egui::vec2(64.0, theme::CONTROL_HEIGHT);
            ui.allocate_ui_with_layout(name_size, *ui.layout(), |ui| {
                ui.set_min_width(name_size.x);
                ui.label(label);
            });
            let shown = format!("{:.6}", *field);
            let shown = shown.trim_end_matches('0').trim_end_matches('.');
            let id = format!("site-{label}");
            let (_, value) = value_field(ui, &id, shown, 110.0, |input| {
                text::parse_number(input, label, limit.0, limit.1)
            });
            if let Some(value) = value {
                *field = value;
            }
            ui.weak(unit);
        });
    }
    if edited != current {
        edited.name = "Custom site".into();
        scenario.set_site(edited);
    }
}

fn night_controls(ui: &mut Ui, scenario: &mut Scenario) {
    ui.spacing_mut().item_spacing.x = 4.0;
    if step_button(ui, false)
        .on_hover_text("Previous night")
        .clicked()
    {
        scenario.step_night(-1);
    }
    let button = menu_button(
        ui,
        &format!("Night of {}", text::format_night(scenario.date())),
    );
    Popup::menu(&button)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .width(230.0)
        .show(|ui| {
            if button.clicked() {
                ui.data_mut(|d| d.insert_temp(month_id(), first_of_month(scenario.date())));
            }
            if let Some(date) = calendar(ui, scenario.date()) {
                scenario.set_date(date);
                ui.close();
            }
        });
    if step_button(ui, true).on_hover_text("Next night").clicked() {
        scenario.step_night(1);
    }
    if ui
        .button("Tonight")
        .on_hover_text("Go to the current or coming night at this site")
        .clicked()
    {
        scenario.go_to_tonight(Utc::now());
    }
    ui.spacing_mut().item_spacing.x = 8.0;
}

fn month_id() -> Id {
    Id::unique("calendar-month")
}

fn first_of_month(date: NaiveDate) -> NaiveDate {
    date.with_day(1).expect("every month has a first day")
}

/// One month of evenings; returns the day that was clicked.
fn calendar(ui: &mut Ui, selected: NaiveDate) -> Option<NaiveDate> {
    let mut month: NaiveDate = ui
        .data(|d| d.get_temp(month_id()))
        .unwrap_or_else(|| first_of_month(selected));
    ui.horizontal(|ui| {
        if step_button(ui, false).clicked() {
            month = first_of_month(month - Duration::days(1));
        }
        let title = month.format("%B %Y").to_string();
        ui.add_sized(
            [ui.available_width() - 34.0, theme::CONTROL_HEIGHT],
            egui::Label::new(RichText::new(title).font(theme::semibold(theme::BODY))),
        );
        if step_button(ui, true).clicked() {
            month = first_of_month(month + Duration::days(31));
        }
    });
    ui.data_mut(|d| d.insert_temp(month_id(), month));

    let mut clicked = None;
    let nights = crate::ephemeris::supported_nights();
    let monday = month - Duration::days(i64::from(month.weekday().num_days_from_monday()));
    egui::Grid::new("calendar")
        .spacing([2.0, 2.0])
        .min_col_width(30.0)
        .show(ui, |ui| {
            for day in ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"] {
                ui.vertical_centered(|ui| {
                    ui.weak(RichText::new(day).small());
                });
            }
            ui.end_row();
            for week in 0..6 {
                for day in 0..7 {
                    let date = monday + Duration::days(week * 7 + day);
                    let label = RichText::new(date.day().to_string());
                    let label = if date.month() == month.month() {
                        label
                    } else {
                        label.weak()
                    };
                    let button = egui::Button::selectable(date == selected, label)
                        .min_size(egui::vec2(30.0, theme::CONTROL_HEIGHT));
                    if ui.add_enabled(nights.contains(&date), button).clicked() {
                        clicked = Some(date);
                    }
                }
                ui.end_row();
            }
        });
    clicked
}

fn time_controls(ui: &mut Ui, scenario: &mut Scenario) {
    let zone = scenario.zone;
    let shown = zone.clock(scenario.time());
    let site = scenario.site.clone();
    let date = scenario.date();
    let (field, time) = value_field::<DateTime<Utc>>(ui, "time", &shown, 48.0, |input| {
        text::parse_time(input, &site, date, zone)
    });
    field.on_hover_ui(|ui| {
        ui.label("Type HH:MM, an ISO date and time, JD or MJD");
        ui.weak(text::format_julian_dates(scenario.time()));
        ui.weak("Left and right arrows step 5 minutes");
    });
    if let Some(time) = time {
        scenario.set_time(time);
    }
    zone_menu(ui, scenario);
}

fn zone_menu(ui: &mut Ui, scenario: &mut Scenario) {
    let time = scenario.time();
    let button = menu_button(ui, &scenario.zone.name(time))
        .on_hover_text("Time zone of every time on screen");
    Popup::menu(&button)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .width(230.0)
        .show(|ui| {
            let computer = format!("This computer ({})", Zone::Computer.name(time));
            for (zone, label) in [(Zone::Utc, "UTC".into()), (Zone::Computer, computer)] {
                if ui.selectable_label(scenario.zone == zone, label).clicked() {
                    scenario.zone = zone;
                    ui.close();
                }
            }
            ui.horizontal(|ui| {
                ui.label("Offset from UTC");
                let shown = scenario.zone.offset(time).to_string();
                let (_, offset) = value_field(ui, "zone-offset", &shown, 58.0, text::parse_offset);
                if let Some(offset) = offset {
                    scenario.zone = Zone::Offset(offset);
                }
            });
        });
}

fn target_controls(ui: &mut Ui, scenario: &mut Scenario) {
    let frame = scenario.pointing.frame();
    let choices = [(Frame::Horizontal, "Alt/Az"), (Frame::Equatorial, "RA/Dec")];
    if let Some(frame) = segmented(ui, frame, &choices) {
        scenario.pointing = scenario
            .pointing
            .in_frame(frame, &scenario.site, scenario.time());
        // A half-typed value belongs to the other frame.
        ui.memory_mut(|memory| memory.stop_text_input());
    }
    let (id, width, hint) = match scenario.pointing.frame() {
        Frame::Equatorial => (
            "target-equatorial",
            196.0,
            "Right ascension and declination (ICRS/J2000), sexagesimal or degrees.\nThe target follows the sky through the night.",
        ),
        Frame::Horizontal => (
            "target-horizontal",
            108.0,
            "Altitude and azimuth in degrees, azimuth from North through East.\nThe direction stays fixed through the night.",
        ),
    };
    let frame = scenario.pointing.frame();
    let shown = text::format_pointing(scenario.pointing);
    let (field, pointing) = value_field(ui, id, &shown, width, |input| {
        text::parse_pointing(input, frame)
    });
    field.on_hover_text(hint);
    if let Some(pointing) = pointing {
        scenario.pointing = pointing;
    }
}

fn theme_menu(ui: &mut Ui) {
    let preference = ui.ctx().options(|options| options.theme_preference);
    // Laid out from the right edge, so listed in reverse.
    let choices = [
        (ThemePreference::System, "System"),
        (ThemePreference::Dark, "Dark"),
        (ThemePreference::Light, "Light"),
    ];
    if let Some(preference) = segmented(ui, preference, &choices) {
        ui.ctx().set_theme(preference);
    }
}
