// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Airglow model-selection and evaluation-outcome contracts.
//!
//! Distinguishes:
//! - configuration/selection metadata (known before evaluation);
//! - evaluation outcome (known only after a time-dependent query).
//!
//! The global climatological planning model is not yet admitted; automatic
//! selection currently resolves to the current Paranal-derived PALACE Oxygen
//! planning fallback with that fallback machine-visible via typed reason enums.
//! Selection describes runtime routing, not independent scientific admission;
//! Oxygen retains Experimental component maturity pending absolute metrology (#280).

use super::model::AirglowModel;
use crate::error::Result;

/// How the Airglow scientific model is chosen for an evaluator.
///
/// Automatic selection is a durable policy hook for future validated global climatology and
/// site-calibration refinement. Explicit selection always wins and never falls
/// back to another model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum AirglowSelection {
    /// Deterministic automatic selection policy.
    ///
    /// Until a global climatological model is admitted, this resolves to
    /// the current Paranal-derived PALACE Oxygen planning fallback
    /// ([`AirglowModel::ParanalPalaceOxygenV1`]). That fallback is always
    /// reported in selection metadata and is not presented as a globally
    /// validated climatology. Selection does not change the experimental
    /// scientific maturity recorded in component metadata (see NSB issue #280).
    /// Explicit [`AirglowModel::ParanalPalaceV1`] remains
    /// available for continuum-only historical reproducibility.
    Automatic,
    /// Caller explicitly selected this scientific model.
    ///
    /// Unsupported explicit selections fail; they do not silently switch models.
    Explicit(AirglowModel),
}

impl AirglowSelection {
    /// Stable machine-readable selection-policy identifier.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Automatic => "automatic",
            Self::Explicit(_) => "explicit",
        }
    }

    /// Return the explicitly requested model, if any.
    pub const fn requested_model(self) -> Option<AirglowModel> {
        match self {
            Self::Automatic => None,
            Self::Explicit(model) => Some(model),
        }
    }
}

/// Whether configuration selected Airglow automatically or explicitly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum AirglowSelectionKind {
    /// [`AirglowSelection::Automatic`].
    Automatic,
    /// [`AirglowSelection::Explicit`].
    Explicit,
}

impl AirglowSelectionKind {
    /// Stable machine-readable identifier.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Automatic => "automatic",
            Self::Explicit => "explicit",
        }
    }
}

/// Why automatic Airglow policy deliberately selected an experimental planning fallback.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum AirglowFallbackReason {
    /// No independently admitted global climatological planning model is available.
    GlobalPlanningModelUnavailable,
}

impl AirglowFallbackReason {
    /// Stable machine-readable identifier (canonical contract).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::GlobalPlanningModelUnavailable => "global-planning-model-unavailable",
        }
    }
}

/// Why the Airglow of a result is zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum AirglowPhysicalZeroReason {
    /// The Sun is not 10° below the horizon, so it is day or bright twilight. The
    /// models cover the night and astronomical twilight.
    OutsideAstronomicalNight,
    /// The target is at or below the horizon, so the view ends on the ground.
    TargetBelowHorizon,
}

impl AirglowPhysicalZeroReason {
    /// Stable machine-readable identifier (canonical contract).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::OutsideAstronomicalNight => "outside-astronomical-night",
            Self::TargetBelowHorizon => "target-below-horizon",
        }
    }
}

/// Physical evaluation outcome distinct from selection/fallback policy.
///
/// Invalid input, and a direction outside the limits of the selected model, are errors
/// and have no outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum AirglowPhysicalOutcome {
    /// Model produced a physical radiance estimate for the query domain.
    Evaluated,
    /// No Airglow reaches the observer from the direction, so zero is its value.
    PhysicalZero,
    /// There is Airglow, but the model does not cover the instant. The zero of the
    /// result means that NSB adds nothing, not that the sky is dark.
    OutsideModelDomain,
}

impl AirglowPhysicalOutcome {
    /// Stable machine-readable identifier.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Evaluated => "evaluated",
            Self::PhysicalZero => "physical-zero",
            Self::OutsideModelDomain => "outside-model-domain",
        }
    }
}

/// Configuration/selection metadata known without a time-dependent evaluation.
///
/// [`crate::NsbEvaluator::describe_components`] may populate this without
/// inventing a physical evaluation outcome. When automatic selection later
/// becomes context-dependent, `resolved_model` / fallback fields may be
/// `None` until evaluation resolves them.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct AirglowSelectionMetadata {
    /// Automatic versus explicit configuration choice.
    pub selection_kind: AirglowSelectionKind,
    /// Model requested by an explicit selection, if any.
    pub requested_model: Option<AirglowModel>,
    /// Model resolved for evaluation when already known.
    pub resolved_model: Option<AirglowModel>,
    /// True when runtime policy uses a temporary model; not a scientific admission.
    pub used_automatic_fallback: bool,
    /// Typed runtime fallback reason, not an independent validation verdict.
    pub fallback_reason: Option<AirglowFallbackReason>,
}

/// Evaluation-specific physical outcome known only after a query is evaluated.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct AirglowEvaluationOutcome {
    /// Physical evaluation outcome for the query.
    pub physical_outcome: AirglowPhysicalOutcome,
    /// Why the value is zero. `None` when the model was evaluated.
    pub physical_zero_reason: Option<AirglowPhysicalZeroReason>,
}

impl AirglowEvaluationOutcome {
    pub(crate) const EVALUATED: Self = Self {
        physical_outcome: AirglowPhysicalOutcome::Evaluated,
        physical_zero_reason: None,
    };

    pub(crate) const fn zero(reason: AirglowPhysicalZeroReason) -> Self {
        Self {
            physical_outcome: match reason {
                AirglowPhysicalZeroReason::OutsideAstronomicalNight => {
                    AirglowPhysicalOutcome::OutsideModelDomain
                }
                AirglowPhysicalZeroReason::TargetBelowHorizon => {
                    AirglowPhysicalOutcome::PhysicalZero
                }
            },
            physical_zero_reason: Some(reason),
        }
    }
}

/// Resolved Airglow model identity after applying selection policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ResolvedAirglowSelection {
    pub model: AirglowModel,
    pub selection_kind: AirglowSelectionKind,
    pub requested_model: Option<AirglowModel>,
    pub used_automatic_fallback: bool,
    pub fallback_reason: Option<AirglowFallbackReason>,
}

impl ResolvedAirglowSelection {
    pub(crate) fn selection_metadata(self) -> AirglowSelectionMetadata {
        AirglowSelectionMetadata {
            selection_kind: self.selection_kind,
            requested_model: self.requested_model,
            resolved_model: Some(self.model),
            used_automatic_fallback: self.used_automatic_fallback,
            fallback_reason: self.fallback_reason,
        }
    }
}

/// Resolve configuration selection to a concrete supported model.
///
/// Explicit selections never fall back. Automatic selection is deterministic and
/// currently resolves to the current Paranal-derived PALACE Oxygen planning
/// fallback ([`AirglowModel::ParanalPalaceOxygenV1`]). This is a release-policy
/// reference-model choice supported by physical completeness and retrospective
/// Patat development evidence; it is not an independent absolute observational
/// admission. Missing absolute oxygen-line metrology is tracked in NSB #280.
pub(crate) fn resolve_airglow_selection(
    selection: AirglowSelection,
) -> Result<ResolvedAirglowSelection> {
    match selection {
        AirglowSelection::Automatic => Ok(ResolvedAirglowSelection {
            model: AirglowModel::ParanalPalaceOxygenV1,
            selection_kind: AirglowSelectionKind::Automatic,
            requested_model: None,
            used_automatic_fallback: true,
            fallback_reason: Some(AirglowFallbackReason::GlobalPlanningModelUnavailable),
        }),
        AirglowSelection::Explicit(model) => match model {
            AirglowModel::ParanalPalaceV1 | AirglowModel::ParanalPalaceOxygenV1 => {
                Ok(ResolvedAirglowSelection {
                    model,
                    selection_kind: AirglowSelectionKind::Explicit,
                    requested_model: Some(model),
                    used_automatic_fallback: false,
                    fallback_reason: None,
                })
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automatic_selection_uses_visible_oxygen_planning_fallback() {
        let resolved = resolve_airglow_selection(AirglowSelection::Automatic).unwrap();
        assert_eq!(resolved.model, AirglowModel::ParanalPalaceOxygenV1);
        assert!(resolved.used_automatic_fallback);
        assert_eq!(
            resolved.fallback_reason,
            Some(AirglowFallbackReason::GlobalPlanningModelUnavailable)
        );
        assert_eq!(
            resolved.fallback_reason.unwrap().as_str(),
            "global-planning-model-unavailable"
        );
        assert_eq!(resolved.selection_kind, AirglowSelectionKind::Automatic);
    }

    #[test]
    fn automatic_matches_explicit_oxygen_identity() {
        let automatic = resolve_airglow_selection(AirglowSelection::Automatic).unwrap();
        let explicit = resolve_airglow_selection(AirglowSelection::Explicit(
            AirglowModel::ParanalPalaceOxygenV1,
        ))
        .unwrap();
        assert_eq!(automatic.model, explicit.model);
        assert_eq!(automatic.model, AirglowModel::ParanalPalaceOxygenV1);
        assert!(automatic.used_automatic_fallback);
        assert!(!explicit.used_automatic_fallback);
    }

    #[test]
    fn explicit_continuum_selection_is_not_reported_as_fallback() {
        let resolved =
            resolve_airglow_selection(AirglowSelection::Explicit(AirglowModel::ParanalPalaceV1))
                .unwrap();
        assert_eq!(resolved.model, AirglowModel::ParanalPalaceV1);
        assert!(!resolved.used_automatic_fallback);
        assert_eq!(resolved.fallback_reason, None);
        assert_eq!(resolved.selection_kind, AirglowSelectionKind::Explicit);
        assert_eq!(
            resolved.requested_model,
            Some(AirglowModel::ParanalPalaceV1)
        );
    }

    #[test]
    fn outcomes_and_their_reasons_have_stable_identifiers() {
        use AirglowPhysicalZeroReason::{OutsideAstronomicalNight, TargetBelowHorizon};
        for (reason, expected) in [
            (
                OutsideAstronomicalNight,
                ["outside-model-domain", "outside-astronomical-night"],
            ),
            (
                TargetBelowHorizon,
                ["physical-zero", "target-below-horizon"],
            ),
        ] {
            let outcome = AirglowEvaluationOutcome::zero(reason);
            assert_eq!(outcome.physical_outcome.as_str(), expected[0]);
            assert_eq!(outcome.physical_zero_reason, Some(reason));
            assert_eq!(reason.as_str(), expected[1]);
        }
        let evaluated = AirglowEvaluationOutcome::EVALUATED;
        assert_eq!(evaluated.physical_outcome.as_str(), "evaluated");
        assert_eq!(evaluated.physical_zero_reason, None);
    }
}
