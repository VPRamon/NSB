// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! What the user has chosen, and the requests that follow from it.

use crate::clock::Zone;
use crate::engine::{SeriesKey, SkyRequest, WindowsKey};
use crate::ephemeris::{supported_nights, ASTRONOMICAL_NIGHT};
use crate::model::{Atmosphere, Component, ComponentSet, ModelChoice, Pointing, Site};
use chrono::{DateTime, Duration, NaiveDate, Utc};

#[derive(Debug, Clone, PartialEq)]
pub struct Scenario {
    pub site: Site,
    date: NaiveDate,
    time: DateTime<Utc>,
    pub zone: Zone,
    pub pointing: Pointing,
    pub model: ModelChoice,
    pub enabled: ComponentSet,
    /// Component shown alone; the enabled set is kept for afterwards.
    pub solo: Option<Component>,
    pub max_radiance: f64,
    pub min_altitude: f64,
    /// Highest altitude of the Sun in an observing window.
    pub max_sun_altitude: f64,
}

impl Scenario {
    pub fn new(site: Site, now: DateTime<Utc>) -> Self {
        let mut scenario = Self {
            date: site.night_containing(now),
            time: now,
            zone: Zone::default(),
            site,
            pointing: Pointing::Horizontal { alt: 90.0, az: 0.0 },
            model: ModelChoice {
                atmosphere: Atmosphere::GenericClearSky,
                ..ModelChoice::default()
            },
            enabled: ComponentSet::all_available(),
            solo: None,
            max_radiance: 0.25,
            min_altitude: 0.0,
            max_sun_altitude: ASTRONOMICAL_NIGHT,
        };
        scenario.go_to_tonight(now);
        scenario
    }

    /// Evening date of the selected night.
    pub fn date(&self) -> NaiveDate {
        self.date
    }

    pub fn time(&self) -> DateTime<Utc> {
        self.time
    }

    /// The selected instant with its time zone, such as `03:15 UTC`.
    pub fn clock(&self) -> String {
        format!(
            "{} {}",
            self.zone.clock(self.time),
            self.zone.name(self.time)
        )
    }

    /// Move to an instant, and to the night that contains it.
    pub fn set_time(&mut self, time: DateTime<Utc>) {
        self.time = time;
        self.date = self.site.night_containing(time);
        self.set_date(self.date);
    }

    /// Move to another night at the same clock time, or to the nearest one that
    /// can be computed.
    pub fn set_date(&mut self, date: NaiveDate) {
        let nights = supported_nights();
        let date = date.clamp(*nights.start(), *nights.end());
        self.time += Duration::days((date - self.date).num_days());
        self.date = date;
    }

    /// Go to the night in progress at `now`, at that instant if it is dark and
    /// otherwise at the clock time already selected.
    pub fn go_to_tonight(&mut self, now: DateTime<Utc>) {
        let is_supported = supported_nights().contains(&self.site.night_containing(now));
        if !is_supported || crate::ephemeris::is_astronomical_night(&self.site, now) {
            self.set_time(now);
        } else {
            self.set_date(self.site.night_to_observe(now));
        }
    }

    pub fn step_night(&mut self, nights: i64) {
        if let Some(date) = self.date.checked_add_signed(Duration::days(nights)) {
            self.set_date(date);
        }
    }

    /// Move to another place, keeping the calendar night.
    pub fn set_site(&mut self, site: Site) {
        self.time += site.noon_before_night(self.date) - self.site.noon_before_night(self.date);
        self.site = site;
    }

    /// Components summed into every total on screen.
    pub fn shown(&self) -> ComponentSet {
        self.solo.map_or(self.enabled, ComponentSet::only)
    }

    pub fn toggle(&mut self, component: Component) {
        if self.solo.take().is_none() {
            self.enabled.toggle(component);
        }
    }

    pub fn toggle_solo(&mut self, component: Component) {
        self.solo = (self.solo != Some(component)).then_some(component);
    }

    pub fn sky_request(&self) -> SkyRequest {
        SkyRequest {
            site: self.site.clone(),
            time: self.time,
            pointing: self.pointing,
            model: self.model,
        }
    }

    pub fn series_key(&self) -> SeriesKey {
        SeriesKey {
            site: self.site.clone(),
            date: self.date,
            pointing: self.pointing,
            model: self.model,
        }
    }

    pub fn windows_key(&self) -> WindowsKey {
        WindowsKey {
            series: self.series_key(),
            enabled: self.shown(),
            max_radiance: self.max_radiance,
            min_altitude: self.min_altitude,
            max_sun_altitude: self.max_sun_altitude,
        }
    }
}

#[cfg(test)]
mod tests;
