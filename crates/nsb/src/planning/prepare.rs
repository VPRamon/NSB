// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Target-independent and target-specific preparation for window searches.

use super::ephemeris::WindowEphemeris;
use super::types::{PreparedStarlight, PreparedThresholdQuery, SiteWindowContext, ThresholdQuery};
use crate::components::airglow;
use crate::components::twilight::{self, TwilightSky};
use crate::error::{NsbError, Result};
use crate::evaluator::{ComponentMask, HorizontalTarget, NsbEvaluator, TargetDirection};
use crate::spectra::BAND;
use crate::units::angular::Degrees;
use siderust::time::{intersect_periods, Interval as TimePeriod, ModifiedJulianDate};
use std::sync::Arc;

pub(crate) fn validate_query(query: &ThresholdQuery) -> Result<()> {
    crate::evaluator::validate_geometry(query.observer, query.target)?;
    if query
        .sun_altitude_ceiling
        .is_some_and(|angle| !angle.is_finite())
        || query
            .target_altitude_floor
            .is_some_and(|angle| !angle.is_finite())
    {
        return Err(NsbError::OutOfRange(
            "altitude filters must be finite".into(),
        ));
    }
    if !query.threshold.is_finite() {
        return Err(NsbError::OutOfRange("threshold must be finite".to_string()));
    }
    if query.window.start > query.window.end {
        return Err(NsbError::OutOfRange(
            "query window start must not be after end".to_string(),
        ));
    }
    crate::time_range::validate_time(query.window.end)
}

pub(crate) fn prepare_site_context(
    evaluator: &NsbEvaluator,
    query: &ThresholdQuery,
    tt_window: TimePeriod<ModifiedJulianDate>,
) -> Result<SiteWindowContext> {
    let time_data = tempoch::time_data_status();
    let ephemeris = WindowEphemeris::new(tt_window, query.observer, query.components);
    let sun_altitude_ceiling = sun_ceiling(query);
    let sun_filter_periods = match sun_altitude_ceiling {
        Some(ceiling) => ephemeris.sun_below(ceiling),
        None => vec![tt_window],
    };
    let uses_airglow = query.components.contains(ComponentMask::AIRGLOW);
    // Under a low enough ceiling there is airglow whenever the search looks.
    let needs_nights = uses_airglow
        && sun_altitude_ceiling.is_none_or(|ceiling| ceiling > airglow::temporal::HIGHEST_SUN);
    let night_periods = needs_nights.then(|| ephemeris.sun_below(airglow::temporal::HIGHEST_SUN));
    let uses_moonlight = query.components.contains(ComponentMask::MOON);
    let moon_visible_periods = uses_moonlight.then(|| ephemeris.moon_up());
    let air = evaluator.air_column(query.observer)?;
    let moonlight = uses_moonlight
        .then(|| evaluator.config().moonlight_model().in_air(air.conditions))
        .transpose()?;
    let airglow_model = uses_airglow.then(|| evaluator.airglow_at(query.observer, &air));
    let solar_activity_cache = uses_airglow
        .then(|| {
            crate::solar_activity::SolarActivityValueCache::new(evaluator.config().solar_activity())
        })
        .transpose()?;
    validate_time_data(&time_data)?;
    Ok(SiteWindowContext {
        evaluator: evaluator.clone(),
        time_data,
        ephemeris: Arc::new(ephemeris),
        observer: query.observer,
        window: query.window,
        components: query.components,
        sun_altitude_ceiling: query.sun_altitude_ceiling,
        tt_window,
        sun_filter_periods: Arc::from(sun_filter_periods),
        night_periods: night_periods.map(Arc::from),
        air,
        airglow_model,
        solar_activity_cache,
        moonlight,
        moon_visible_periods: moon_visible_periods.map(Arc::from),
    })
}

pub(crate) fn validate_site_context(
    evaluator: &NsbEvaluator,
    context: &SiteWindowContext,
    query: &ThresholdQuery,
) -> Result<()> {
    if !context.evaluator.is(evaluator) {
        return Err(NsbError::OutOfRange(
            "site window context belongs to a different evaluator".to_string(),
        ));
    }
    if context.observer != query.observer
        || context.window != query.window
        || context.components != query.components
        || context.sun_altitude_ceiling != query.sun_altitude_ceiling
    {
        return Err(NsbError::OutOfRange(
            "query site, window, components, or Sun filter is incompatible with the site window context"
                .to_string(),
        ));
    }
    validate_time_data(&context.time_data)
}

/// Civil times keep their meaning only with the time data that prepared a context.
fn validate_time_data(prepared_with: &tempoch::TimeDataStatus) -> Result<()> {
    if *prepared_with == tempoch::time_data_status() {
        return Ok(());
    }
    Err(NsbError::Unsupported(
        "time-data bundle changed; prepare a new site window context; no partial schedule returned"
            .into(),
    ))
}

pub(crate) fn prepare_target_threshold(
    evaluator: &NsbEvaluator,
    context: &SiteWindowContext,
    query: &ThresholdQuery,
) -> Result<PreparedThresholdQuery> {
    validate_twilight_threshold(evaluator, query)?;
    let starlight = prepare_starlight(evaluator, query)?;
    let target_visible_periods = target_visible_periods(query, context);
    let candidate_windows =
        intersect_periods(context.sun_filter_periods.as_ref(), &target_visible_periods);
    let prepared = PreparedThresholdQuery {
        ephemeris: Arc::clone(&context.ephemeris),
        observer: query.observer,
        target: query.target,
        components: query.components,
        starlight,
        tt_window: context.tt_window,
        night_periods: context.night_periods.clone(),
        candidate_windows,
        air: Arc::clone(&context.air),
        airglow_model: context.airglow_model.clone(),
        solar_activity_cache: context.solar_activity_cache.clone(),
        moonlight: context.moonlight.clone(),
        moon_visible_periods: context.moon_visible_periods.clone(),
    };
    Ok(prepared)
}

/// The search only looks when the Sun is below this.
///
/// With a higher Sun, twilight is brighter than every threshold that
/// [`validate_twilight_threshold`] accepts.
fn sun_ceiling(query: &ThresholdQuery) -> Option<Degrees> {
    let ceiling = query.sun_altitude_ceiling;
    if !query.components.contains(ComponentMask::TWILIGHT) {
        return ceiling;
    }
    let highest = twilight::HIGHEST_SUN;
    Some(ceiling.map_or(highest, |ceiling| ceiling.min(highest)))
}

/// A search with twilight leaves out the times when the Sun is too high for the model.
///
/// That is right while the darkest direction, the zenith, is above the threshold when the
/// model ends: the sky only gets brighter as the Sun rises.
fn validate_twilight_threshold(evaluator: &NsbEvaluator, query: &ThresholdQuery) -> Result<()> {
    let ceiling = query.sun_altitude_ceiling;
    if sun_ceiling(query) == ceiling {
        return Ok(());
    }
    let highest = twilight::HIGHEST_SUN;
    let site = evaluator.config().site_profile();
    let pressure = site.atmosphere_at(query.observer).surface_pressure;
    let towards = |altitude: Degrees| HorizontalTarget::new(altitude, Degrees::new(0.0));
    let darkest = TwilightSky::new(towards(highest), pressure)?;
    if query.threshold < darkest.between(towards(Degrees::new(90.0)), BAND)? {
        return Ok(());
    }
    Err(NsbError::OutOfRange(format!(
        "the threshold may accept a sky with the Sun less than {}° below the horizon, where there is no twilight model; use a lower threshold or a Sun-altitude ceiling of {}° or less",
        -highest.value(),
        highest.value()
    )))
}

fn prepare_starlight(
    evaluator: &NsbEvaluator,
    query: &ThresholdQuery,
) -> Result<PreparedStarlight> {
    if !query.components.contains(ComponentMask::STARLIGHT) {
        return Ok(PreparedStarlight::Disabled);
    }
    let place = evaluator.starlight_place(query.observer)?;
    Ok(match query.target {
        TargetDirection::Equatorial(target) => {
            let source = evaluator.starlight_source(target)?.integrated;
            match place {
                None => PreparedStarlight::Constant(source),
                Some(place) => PreparedStarlight::Propagated { source, place },
            }
        }
        TargetDirection::Horizontal(_) => PreparedStarlight::Dynamic { place },
    })
}

/// When the target is above its floor.
fn target_visible_periods(
    query: &ThresholdQuery,
    context: &SiteWindowContext,
) -> Vec<TimePeriod<ModifiedJulianDate>> {
    match (query.target, query.target_altitude_floor) {
        (TargetDirection::Equatorial(target), Some(floor)) => {
            context.ephemeris.target_above(target, floor)
        }
        // A horizontal target does not move.
        (TargetDirection::Horizontal(direction), Some(floor)) if direction.alt() < floor => {
            Vec::new()
        }
        _ => vec![context.tt_window],
    }
}
