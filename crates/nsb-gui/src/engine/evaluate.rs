// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! One component at one instant, through the public NSB API.

use crate::model::{library_time, Component, Contribution, ModelChoice, Pointing, Site};
use chrono::{DateTime, Utc};
use nsb::solar_activity::resolve_f107;
use nsb::{NsbError, NsbEvaluator, PointQuery, Sky, TargetDirection};
use rayon::prelude::*;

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
/// A fine sky takes longer than a frame on screen; without this, every change of
/// time would wait for the previous sky to finish.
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
    cached: [Option<(ModelChoice, NsbEvaluator)>; Component::COUNT],
}

impl Evaluators {
    pub fn get(
        &mut self,
        component: Component,
        model: &ModelChoice,
    ) -> Result<NsbEvaluator, String> {
        let scope = model.scoped_to(component);
        let slot = &mut self.cached[component.index()];
        if let Some((cached, evaluator)) = slot {
            if *cached == scope {
                return Ok(evaluator.clone());
            }
        }
        let evaluator = NsbEvaluator::with_config(scope.config()).map_err(|e| e.to_string())?;
        *slot = Some((scope, evaluator.clone()));
        Ok(evaluator)
    }
}

/// One component of the sky over a site at one instant.
pub struct ComponentSky {
    component: Component,
    sky: Sky,
}

impl ComponentSky {
    pub fn new(
        evaluator: &NsbEvaluator,
        component: Component,
        site: &Site,
        time: DateTime<Utc>,
    ) -> Result<Self, String> {
        let sky = evaluator
            .sky(site.observer(), library_time(time), component.mask())
            .map_err(|error| format!("{}: {error}", component.label()))?;
        Ok(Self { component, sky })
    }

    /// `Ok(None)` when the model is not defined there, `Err` for real failures.
    pub fn contribution(&self, target: TargetDirection) -> Result<Option<Contribution>, String> {
        let result = self.defined(self.sky.evaluate(target))?;
        let value = result.and_then(|result| result.components.into_iter().next());
        Ok(value.map(|value| Contribution {
            radiance: value.integrated.value(),
            s10: value
                .bv_diagnostics_available
                .then(|| (value.b_flux_s10.value(), value.v_flux_s10.value())),
        }))
    }

    /// The radiance of [`Self::contribution`] at an altitude and azimuth, in less time.
    pub fn radiance(&self, alt: f64, az: f64) -> Result<Option<f64>, String> {
        let direction = Pointing::Horizontal { alt, az }.direction();
        let radiance = self.defined(self.sky.radiance(direction))?;
        Ok(radiance.map(|value| value.value()))
    }

    fn defined<T>(&self, result: Result<T, NsbError>) -> Result<Option<T>, String> {
        match result {
            Ok(value) => Ok(Some(value)),
            Err(NsbError::OutOfRange(_)) => Ok(None),
            Err(error) => Err(format!("{}: {error}", self.component.label())),
        }
    }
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
