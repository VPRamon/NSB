// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
use super::map::StarlightMap;
use super::output::StarlightOutputs;
use super::photometry::scale_outputs;
use super::propagation::{PropagationTable, StarlightPropagation};
#[cfg(nsb_bundled_production_starlight)]
use super::validated::ValidatedStarlightMap;
#[cfg(nsb_bundled_production_starlight)]
use crate::data::bundled::{
    BUNDLED_PRODUCTION_STARLIGHT_MANIFEST, BUNDLED_PRODUCTION_STARLIGHT_MAP,
};
use crate::error::{NsbError, Result};
use crate::evaluator::Target;
use crate::site::AtmosphericConditions;
use crate::units::angular::Degrees;
use crate::units::length::Nanometers;
use crate::units::ScaleFactors;
use siderust::coordinates::spherical::direction;
use siderust::coordinates::transform::TransformFrame;
use std::sync::Arc;

#[derive(Debug, Clone)]
/// Directional starlight evaluator backed by one immutable shared map.
pub(crate) struct Starlight {
    map: Arc<StarlightMap>,
    /// Sky average of the map, the source of the scattered term.
    mean: StarlightOutputs,
    scale: ScaleFactors,
}

impl Starlight {
    /// Load the bundled production Gaia DR3 XP-derived starlight map.
    ///
    /// This succeeds only when a release map and runtime manifest are both
    /// registered in `crates/nsb/data/manifest.toml`, checksum-verified by the
    /// build script, embedded as static bytes, and admitted by
    /// [`ValidatedStarlightMap`](super::ValidatedStarlightMap).
    #[cfg(nsb_bundled_production_starlight)]
    pub(crate) fn bundled_production_model() -> Result<Self> {
        static MAP: std::sync::OnceLock<std::result::Result<Arc<StarlightMap>, String>> =
            std::sync::OnceLock::new();
        let map = MAP.get_or_init(|| {
            ValidatedStarlightMap::from_bytes_and_manifest(
                BUNDLED_PRODUCTION_STARLIGHT_MAP,
                BUNDLED_PRODUCTION_STARLIGHT_MANIFEST,
            )
            .map(|validated| validated.shared_map())
            .map_err(|err| err.to_string())
        });
        match map {
            Ok(map) => Ok(Self::with_shared_map(Arc::clone(map))),
            Err(message) => Err(NsbError::InvalidMap {
                message: message.clone(),
            }),
        }
    }

    /// Report a missing bundled production starlight asset.
    #[cfg(not(nsb_bundled_production_starlight))]
    pub(crate) fn bundled_production_model() -> Result<Self> {
        Err(missing_bundled_production_asset())
    }

    /// Build from shared ownership of a caller-provided map.
    pub(crate) fn with_shared_map(map: Arc<StarlightMap>) -> Self {
        Self {
            mean: map.mean(),
            map,
            scale: ScaleFactors::new(1.0),
        }
    }

    /// Top-of-atmosphere map value in the direction of a target.
    pub(crate) fn compute(&self, target: Target) -> Result<StarlightOutputs> {
        // Spectral products are measured at TOA, not at the observer.
        // Even full 300–650 nm spectral coverage cannot justify addition to
        // the ground-level total without scientifically validated transport.
        if self.map.is_spectral() {
            return Err(NsbError::Unsupported(
                "spectral starlight is top-of-atmosphere; ground-level evaluation requires validated atmospheric transport".into(),
            ));
        }
        if !self.scale.is_finite() || self.scale < ScaleFactors::new(0.0) {
            return Err(NsbError::OutOfRange(
                "starlight scale must be finite and non-negative".to_string(),
            ));
        }
        let galactic: direction::Galactic = target.to_frame();
        Ok(scale_outputs(
            self.map.lookup(galactic.to_cartesian()),
            self.scale,
        ))
    }

    /// Carry a [`Self::compute`] value to an observer that sees it at `altitude`.
    pub(crate) fn at_ground(
        &self,
        source: StarlightOutputs,
        atmosphere: AtmosphericConditions,
        altitude: Degrees,
    ) -> Result<StarlightOutputs> {
        let mean = scale_outputs(self.mean, self.scale);
        Ok(PropagationTable::shared(atmosphere)?.apply(source, mean, altitude))
    }

    /// The integrated part of [`Self::at_ground`] for any map value.
    pub(crate) fn propagation(
        &self,
        atmosphere: AtmosphericConditions,
        altitude: Degrees,
    ) -> Result<StarlightPropagation> {
        let mean = scale_outputs(self.mean, self.scale).integrated;
        Ok(PropagationTable::shared(atmosphere)?.integrated(mean, altitude))
    }

    /// Like [`Self::propagation`], for the light between two wavelengths.
    pub(crate) fn band_propagation(
        &self,
        atmosphere: AtmosphericConditions,
        altitude: Degrees,
        lower: Nanometers,
        upper: Nanometers,
    ) -> Result<StarlightPropagation> {
        let mean = scale_outputs(self.mean, self.scale).integrated;
        PropagationTable::shared(atmosphere)?.sub_band(mean, altitude, lower, upper)
    }

    pub(crate) fn shared_map(&self) -> Arc<StarlightMap> {
        Arc::clone(&self.map)
    }

    /// Return the backing map.
    pub(crate) fn map(&self) -> &StarlightMap {
        &self.map
    }
}

#[cfg(not(nsb_bundled_production_starlight))]
fn missing_bundled_production_asset() -> NsbError {
    NsbError::DataMissing {
        file: "data/manifest.toml",
        message: concat!(
            "bundled production starlight asset is not registered; generate and commit ",
            "the Gaia DR3 XP nside=128 compact release map and runtime manifest, then register both ",
            "as runtime_embedded production assets"
        )
        .to_string(),
    }
}

#[cfg(test)]
pub(super) mod test_support {
    use super::{ScaleFactors, Starlight};

    pub(in crate::components::starlight) fn with_scale(
        mut model: Starlight,
        scale: ScaleFactors,
    ) -> Starlight {
        model.scale = scale;
        model
    }
}
