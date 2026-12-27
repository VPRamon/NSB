// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Observing windows, from the library's own threshold search.
//!
//! A search can take seconds and cannot be interrupted, so it has a worker of
//! its own and never delays the night chart.

use super::night::{to_utc, whole_day, SeriesKey, Span};
use super::worker::Job;
use crate::model::{library_time, Component, ComponentSet, ModelChoice, Site};
use chrono::NaiveDate;
use nsb::units::angular::Degrees;
use nsb::units::radiometry::PhotonsPerSquareCentimeterNanosecondSteradian as BandPhotonRadiance;
use nsb::{NsbEvaluator, SiteWindowContext, ThresholdQuery};
use std::sync::Arc;
use tempoch::Period;

/// Everything the observing-window search depends on.
#[derive(Debug, Clone, PartialEq)]
pub struct WindowsKey {
    pub series: SeriesKey,
    pub enabled: ComponentSet,
    pub max_radiance: f64,
    pub min_altitude: f64,
    pub max_sun_altitude: f64,
}

impl WindowsKey {
    /// Requested altitude limit, raised to the airglow model's own limit.
    pub fn effective_min_altitude(&self) -> f64 {
        effective_min_altitude(self.min_altitude, &self.series.model, self.enabled)
    }
}

pub fn effective_min_altitude(requested: f64, model: &ModelChoice, enabled: ComponentSet) -> f64 {
    match model.airglow_min_altitude() {
        Some(limit) if enabled.contains(Component::Airglow) => requested.max(limit),
        _ => requested,
    }
}

/// Periods of the night that satisfy the criteria, from the library's search.
#[derive(Debug, Clone)]
pub struct ObservingWindows {
    pub key: WindowsKey,
    pub periods: Result<Vec<Span>, String>,
}

/// `Err` only if the search itself broke down.
pub type WindowsUpdate = Result<Arc<ObservingWindows>, String>;

#[derive(Default)]
pub struct WindowsState {
    context: Option<SearchContext>,
}

struct SearchContext {
    site: Site,
    date: NaiveDate,
    model: ModelChoice,
    enabled: ComponentSet,
    max_sun_altitude: f64,
    evaluator: NsbEvaluator,
    context: SiteWindowContext,
}

/// Failures are part of the answer: they belong next to the window list.
pub fn run(
    state: &mut WindowsState,
    key: WindowsKey,
    job: &Job<'_, WindowsKey, WindowsUpdate>,
) -> Result<(), String> {
    let periods = state.search(&key);
    job.publish(Ok(Arc::new(ObservingWindows { key, periods })));
    Ok(())
}

impl WindowsState {
    fn search(&mut self, key: &WindowsKey) -> Result<Vec<Span>, String> {
        if key.enabled.is_empty() {
            return Err("Turn on at least one component".into());
        }
        let SeriesKey {
            site,
            date,
            pointing,
            model,
        } = &key.series;
        let whole = whole_day(site, *date);
        let query = ThresholdQuery::new(
            site.observer(),
            pointing.direction(),
            Period::new(library_time(whole.start), library_time(whole.end)),
            BandPhotonRadiance::new(key.max_radiance),
        )
        .with_components(key.enabled.mask())
        .with_sun_altitude_ceiling(Some(Degrees::new(key.max_sun_altitude)))
        .with_target_altitude_floor(Some(Degrees::new(key.effective_min_altitude())));

        let reusable = self.context.as_ref().is_some_and(|search| {
            search.site == *site
                && search.date == *date
                && search.model == *model
                && search.enabled == key.enabled
                && search.max_sun_altitude == key.max_sun_altitude
        });
        if !reusable {
            let evaluator =
                NsbEvaluator::with_config(model.config()).map_err(|error| error.to_string())?;
            let context = evaluator
                .prepare_site_window_context(&query)
                .map_err(|error| error.to_string())?;
            self.context = Some(SearchContext {
                site: site.clone(),
                date: *date,
                model: *model,
                enabled: key.enabled,
                max_sun_altitude: key.max_sun_altitude,
                evaluator,
                context,
            });
        }
        let search = self
            .context
            .as_ref()
            .expect("the context was just prepared");
        search
            .evaluator
            .periods_below_threshold_with_context(&search.context, &query)
            .map_err(|error| error.to_string())?
            .periods
            .iter()
            .map(|period| {
                Ok(Span {
                    start: to_utc(period.start)?,
                    end: to_utc(period.end)?,
                })
            })
            .collect()
    }
}
