// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Target-independent and target-specific preparation for window searches.

use super::ephemeris::WindowEphemeris;
use super::types::{PreparedStarlight, PreparedThresholdQuery, SiteWindowContext, ThresholdQuery};
use crate::components::airglow;
use crate::components::starlight::StarlightExtinction;
use crate::error::{NsbError, Result};
use crate::evaluator::{ComponentMask, NsbEvaluator, TargetDirection};
use siderust::bodies::Moon as MoonBody;
use siderust::coordinates::{spherical::direction, transform::TransformFrame};
use siderust::event::altitude::{above_threshold as altitude_above_threshold, SearchOpts};
use siderust::qtty::Degrees;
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
    let ephemeris = Arc::new(WindowEphemeris::new(tt_window, query.components));
    let uses_airglow = query.components.contains(ComponentMask::AIRGLOW);
    let uses_moon = query.components.contains(ComponentMask::MOON);
    // Under a low enough ceiling there is airglow whenever the search looks.
    let needs_nights = uses_airglow
        && query
            .sun_altitude_ceiling
            .is_none_or(|sun_max| sun_max > airglow::temporal::HIGHEST_SUN);
    let prepare_nights = || {
        needs_nights
            .then(|| airglow::temporal::airglow_nights_for_window(tt_window, query.observer))
    };
    let prepare_sun_filter = || match query.sun_altitude_ceiling {
        Some(sun_max) => {
            airglow::temporal::sun_below_threshold_periods(tt_window, query.observer, sun_max)
        }
        None => vec![tt_window],
    };
    let prepare_moon = || {
        uses_moon.then(|| {
            altitude_above_threshold(
                &MoonBody,
                &query.observer,
                tt_window,
                Degrees::new(0.0),
                SearchOpts::default(),
            )
        })
    };
    let (sun_filter_periods, (night_periods, moon_visible_periods)) =
        rayon::join(prepare_sun_filter, || {
            rayon::join(prepare_nights, prepare_moon)
        });
    let airglow_model = uses_airglow.then(|| {
        let profile = evaluator
            .model_config()
            .site_profile()
            .resolve(query.observer);
        airglow::Airglow::with_shared_continuum(
            query.observer,
            Arc::clone(evaluator.airglow_continuum()),
        )
        .with_atmosphere(profile.atmosphere)
        .with_geometry(evaluator.model_config().airglow_geometry().clone())
        .with_scale(profile.airglow.scale)
        .with_calibration(
            evaluator
                .model_config()
                .site_profile()
                .airglow_profile
                .clone(),
        )
    });
    let solar_activity_cache = uses_airglow
        .then(|| {
            crate::solar_activity::SolarActivityValueCache::new(
                evaluator.model_config().solar_activity(),
            )
        })
        .transpose()?;
    validate_time_data(&time_data)?;
    Ok(SiteWindowContext {
        evaluator_identity: Arc::clone(evaluator.identity()),
        time_data,
        ephemeris,
        observer: query.observer,
        window: query.window,
        components: query.components,
        sun_altitude_ceiling: query.sun_altitude_ceiling,
        tt_window,
        sun_filter_periods: Arc::from(sun_filter_periods),
        night_periods: night_periods.map(Arc::from),
        airglow_model,
        solar_activity_cache,
        moon_visible_periods: moon_visible_periods.map(Arc::from),
    })
}

pub(crate) fn validate_site_context(
    evaluator: &NsbEvaluator,
    context: &SiteWindowContext,
    query: &ThresholdQuery,
) -> Result<()> {
    if !Arc::ptr_eq(&context.evaluator_identity, evaluator.identity()) {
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
    let starlight = prepare_starlight(evaluator, query)?;
    let target_visible_periods = target_visible_periods(query, context.tt_window)?;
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
        airglow_model: context.airglow_model.clone(),
        solar_activity_cache: context.solar_activity_cache.clone(),
        moon_visible_periods: context.moon_visible_periods.clone(),
    };
    Ok(prepared)
}

fn prepare_starlight(
    evaluator: &NsbEvaluator,
    query: &ThresholdQuery,
) -> Result<PreparedStarlight> {
    if !query.components.contains(ComponentMask::STARLIGHT) {
        return Ok(PreparedStarlight::Disabled);
    }
    match query.target {
        TargetDirection::Equatorial(target) => {
            let source = evaluator.starlight_source(target)?.integrated;
            Ok(match evaluator.config().starlight_extinction() {
                StarlightExtinction::None => PreparedStarlight::Constant(source),
                StarlightExtinction::SolarShapeFirstOrder => PreparedStarlight::Propagated(source),
            })
        }
        TargetDirection::Horizontal(_) => Ok(PreparedStarlight::Dynamic),
    }
}

/// Target altitude eligibility over the search window.
///
/// Fixed equatorial targets use Siderust ICRS altitude-event periods. Fixed
/// horizontal targets have constant altitude, so the filter is all-or-nothing
/// for the whole TT window (equality at the floor remains eligible).
fn target_visible_periods(
    query: &ThresholdQuery,
    tt_window: TimePeriod<ModifiedJulianDate>,
) -> Result<Vec<TimePeriod<ModifiedJulianDate>>> {
    let Some(target_min) = query.target_altitude_floor else {
        return Ok(vec![tt_window]);
    };
    match query.target {
        TargetDirection::Equatorial(target) => {
            let target_dir: direction::ICRS = target.to_frame();
            Ok(altitude_above_threshold(
                &target_dir,
                &query.observer,
                tt_window,
                target_min,
                SearchOpts::default(),
            ))
        }
        TargetDirection::Horizontal(direction) => {
            let alt = direction.alt();
            if alt >= target_min {
                Ok(vec![tt_window])
            } else {
                Ok(Vec::new())
            }
        }
    }
}
