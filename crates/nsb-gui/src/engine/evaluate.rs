// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! One component at one direction and instant, through the public NSB API.

use crate::model::{library_time, Component, Contribution, ModelChoice, Pointing, Site};
use chrono::{DateTime, Utc};
use nsb::solar_activity::resolve_f107;
use nsb::{NsbError, NsbEvaluator, PointQuery, Target, TargetDirection};
use rayon::prelude::*;
use std::sync::Arc;

/// Why a stage produced nothing.
pub enum Stop {
    /// Newer work is waiting, so the rest of this job is not worth doing.
    Superseded,
    Failed(String),
}

impl From<String> for Stop {
    fn from(message: String) -> Self {
        Self::Failed(message)
    }
}

/// Evaluate `count` items in parallel, giving up as soon as `superseded`.
///
/// A fine sky takes most of a second; without this, every change of time
/// would wait for the previous sky to finish.
pub fn evaluate_all<T: Send>(
    count: usize,
    superseded: &(impl Fn() -> bool + Sync),
    evaluate: impl Fn(usize) -> Result<T, String> + Sync + Send,
) -> Result<Vec<T>, Stop> {
    (0..count)
        .into_par_iter()
        .map(|index| {
            if superseded() {
                return Err(Stop::Superseded);
            }
            Ok(evaluate(index)?)
        })
        .collect()
}

/// Evaluators for the last model choice, one per component scope.
#[derive(Default)]
pub struct Evaluators {
    cached: [Option<(ModelChoice, Arc<NsbEvaluator>)>; Component::COUNT],
}

impl Evaluators {
    pub fn get(
        &mut self,
        component: Component,
        model: &ModelChoice,
    ) -> Result<Arc<NsbEvaluator>, String> {
        let scope = model.scoped_to(component);
        let slot = &mut self.cached[component.index()];
        if let Some((cached, evaluator)) = slot {
            if *cached == scope {
                return Ok(Arc::clone(evaluator));
            }
        }
        let evaluator =
            Arc::new(NsbEvaluator::with_config(scope.config()).map_err(|e| e.to_string())?);
        *slot = Some((scope, Arc::clone(&evaluator)));
        Ok(evaluator)
    }
}

/// `Ok(None)` when the model is not defined there, `Err` for real failures.
pub fn contribution(
    evaluator: &NsbEvaluator,
    component: Component,
    site: &Site,
    time: DateTime<Utc>,
    target: impl Into<TargetDirection>,
) -> Result<Option<Contribution>, String> {
    let query = PointQuery::new(site.observer(), library_time(time), target)
        .with_components(component.mask());
    match evaluator.evaluate(&query) {
        Ok(result) => Ok(result.components.first().map(|value| Contribution {
            radiance: value.integrated.value(),
            s10: value
                .bv_diagnostics_available
                .then(|| (value.b_flux_s10.value(), value.v_flux_s10.value())),
        })),
        Err(NsbError::OutOfRange(_)) => Ok(None),
        Err(error) => Err(format!("{}: {error}", component.label())),
    }
}

/// Resolve a pointing once so the components share the frame transformation.
pub fn resolve(
    target: TargetDirection,
    site: &Site,
    time: DateTime<Utc>,
) -> Result<Target, String> {
    target
        .resolve(site.observer(), library_time(time))
        .map_err(|error| error.to_string())
}

/// Scientific standing of the model behind one component.
#[derive(Debug, Clone, PartialEq)]
pub struct ComponentInfo {
    pub status: &'static str,
    pub provenance: String,
    pub validated_domain: String,
}

impl ComponentInfo {
    pub fn describe(
        evaluator: &NsbEvaluator,
        component: Component,
        site: &Site,
    ) -> Result<Self, String> {
        let metadata = evaluator
            .describe_components(site.observer(), component.mask())
            .map_err(|error| error.to_string())?
            .into_iter()
            .next()
            .ok_or_else(|| format!("{} has no metadata", component.label()))?
            .metadata;
        Ok(Self {
            status: metadata.status.as_str(),
            provenance: metadata.provenance.into_owned(),
            validated_domain: metadata.validated_domain.into_owned(),
        })
    }
}

/// The F10.7 value applied to airglow and where it comes from.
#[derive(Debug, Clone, PartialEq)]
pub struct SolarFlux {
    pub sfu: f64,
    pub source: String,
    /// Interval the Oxygen model was fitted on; absent for other models.
    pub training_range: Option<(f64, f64)>,
}

impl SolarFlux {
    pub fn resolve(
        evaluator: &NsbEvaluator,
        site: &Site,
        time: DateTime<Utc>,
    ) -> Result<Self, String> {
        let resolved = resolve_f107(library_time(time), evaluator.config().solar_activity())
            .map_err(|error| error.to_string())?;
        // The interval belongs to the loaded asset and is only reported with an
        // evaluated component, so ask at the zenith, where it is always defined.
        let zenith = PointQuery::new(
            site.observer(),
            library_time(time),
            Pointing::Horizontal { alt: 90.0, az: 0.0 }.direction(),
        )
        .with_components(Component::Airglow.mask());
        let training_range = evaluator
            .evaluate(&zenith)
            .ok()
            .and_then(|result| result.components.into_iter().next())
            .and_then(|airglow| airglow.metadata.oxygen_f107_domain)
            .map(|domain| {
                (
                    domain.training_range_low_sfu,
                    domain.training_range_high_sfu,
                )
            });
        Ok(Self {
            sfu: resolved.value.value(),
            source: resolved.provenance_fragment(),
            training_range,
        })
    }
}
