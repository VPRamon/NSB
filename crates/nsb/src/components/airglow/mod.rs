// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Empirical continuum airglow component.
//!
//! Airglow is terrestrial atmospheric emission and a natural part of the night
//! sky background. NSB supports geometry at arbitrary valid Earth locations,
//! but geographic support is not scientific site calibration.
//!
//! # Model selection
//!
//! Configuration distinguishes **automatic** selection
//! ([`AirglowSelection::Automatic`]) from **explicit** caller selection
//! ([`AirglowSelection::Explicit`]). Explicit selection always wins and never
//! silently switches models. Automatic selection is deterministic; until NSB
//! has a global climatological model it resolves to the temporary
//! Paranal-derived **PALACE Oxygen** planning fallback
//! ([`AirglowModel::ParanalPalaceOxygenV1`]) with that fallback visible in
//! [`AirglowSelectionMetadata`] via [`AirglowFallbackReason`].
//!
//! Explicit [`AirglowModel::ParanalPalaceV1`] (continuum-only) remains fully
//! supported for historical reproducibility and does not silently add Oxygen.
//! Automatic Oxygen is a release-policy reference-model choice; it is not a
//! globally validated climatology and does not by itself constitute independent
//! absolute observational admission. Future climatology adds a new
//! [`AirglowModel`] variant when admitted — the enum is `#[non_exhaustive]` so
//! no speculative public placeholder is frozen.
//!
//! # Outcome semantics
//!
//! [`AirglowSelectionMetadata`] is known from configuration (and current
//! construction-time resolution). [`AirglowEvaluationOutcome`] is known only
//! after a time-dependent evaluation. [`crate::NsbEvaluator::describe_components`]
//! must not invent an evaluation outcome.
//!
//! A zero always says why it is zero:
//!
//! - [`AirglowPhysicalOutcome::PhysicalZero`]: the target is at or below the horizon,
//!   so no Airglow reaches the observer from there.
//! - [`AirglowPhysicalOutcome::OutsideModelDomain`]: the Sun is not 10° below the
//!   horizon. NSB adds nothing, but the sky is not dark.
//!
//! Everything else that cannot be evaluated is an error, also by day and below the
//! horizon: invalid input, a direction outside the limits of the selected model or
//! geometry, and a query outside a selected calibration. NSB never replaces what the
//! caller selected. No calibration is the normal case and not an error.
//!
//! This module is the deliberately narrow advanced Airglow configuration API.
//! Normal applications select the scientific model and configure geometry through
//! [`crate::NsbModelConfig`], then evaluate with [`crate::NsbEvaluator`]; they do
//! not construct component evaluators or continuum calibrations directly.
//!
//! Van Rhijn is the unchanged default thin-shell approximation. A validated
//! [`VerticalEmissionProfile`] can instead be selected through
//! [`AirglowGeometryModel::VerticalProfile`]. Emitting-volume geometry is
//! independent of the Noll Rayleigh/Mie atmospheric attenuation stage and does
//! not change calibration maturity.

pub(crate) mod calibration;
mod climatology;
mod extinction;
mod geometry;
mod model;
mod output;
mod oxygen;
mod oxygen_f107_domain;
mod selection;
pub(crate) mod temporal;
mod zenith_domain;

pub(crate) use extinction::NOLL_AIRGLOW_SCATTERING_FIT_MAX_ZENITH;
pub use geometry::{
    AirglowGeometryMetadata, AirglowGeometryModel, AirglowWavelengthApplicability,
    ValidatedZenithDomain, VanRhijnConfig, VerticalEmissionProfile,
    VerticalEmissionProfileDefinition, VerticalEmissionProfileError, VerticalProfileNormalization,
    VERTICAL_EMISSION_PROFILE_SCHEMA_VERSION,
};
pub use model::AirglowModel;
pub(crate) use model::{Airglow, AirglowEmission, AirglowMoment};
pub use oxygen_f107_domain::{OxygenF107DomainDiagnostic, OxygenF107NumericalRange};
pub(crate) use selection::{resolve_airglow_selection, ResolvedAirglowSelection};
pub use selection::{
    AirglowEvaluationOutcome, AirglowFallbackReason, AirglowPhysicalOutcome,
    AirglowPhysicalZeroReason, AirglowSelection, AirglowSelectionKind, AirglowSelectionMetadata,
};
pub use zenith_domain::AirglowZenithDomainDiagnostic;

#[cfg(test)]
mod tests;
