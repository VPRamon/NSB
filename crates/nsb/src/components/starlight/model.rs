// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
use super::harmonics::{Harmonics, Tilt};
use super::map::StarlightMap;
use super::output::StarlightOutputs;
use super::propagation::{GroundStarlight, PropagationTable};
use super::recent::Recent;
#[cfg(nsb_bundled_production_starlight)]
use super::validated::ValidatedStarlightMap;
use super::whole_sky::{zenith_from_pole, Horizon};
#[cfg(nsb_bundled_production_starlight)]
use crate::data::bundled::{
    BUNDLED_PRODUCTION_STARLIGHT_MANIFEST, BUNDLED_PRODUCTION_STARLIGHT_MAP,
};
use crate::error::{NsbError, Result};
use crate::evaluator::{HorizontalTarget, Observer, Orientation, Target};
use crate::site::AtmosphericConditions;
use crate::units::length::Nanometers;
use crate::units::radiometry::PhotonsPerSquareCentimeterNanosecondSteradian as BandPhotonRadiance;
use siderust::coordinates::spherical::direction;
use siderust::coordinates::transform::TransformFrame;
use std::sync::Arc;

/// How the air of one place carries starlight, at any instant.
#[derive(Debug, Clone)]
pub(crate) struct StarlightPlace {
    table: Arc<PropagationTable>,
    tilt: Arc<Tilt>,
}

impl StarlightPlace {
    pub(crate) fn new(observer: Observer, atmosphere: AtmosphericConditions) -> Result<Self> {
        static TILTS: Recent<f64, Tilt> = Recent::new();
        let from_pole = zenith_from_pole(observer);
        Ok(Self {
            table: PropagationTable::shared(atmosphere)?,
            tilt: TILTS.get(from_pole, || Ok(Tilt::new(from_pole)))?,
        })
    }

    fn horizon(&self, orientation: &Orientation) -> Horizon<'_> {
        Horizon::new(&self.tilt, orientation)
    }
}

#[derive(Debug, Clone)]
/// Directional starlight evaluator backed by one immutable shared map.
pub(crate) struct Starlight {
    map: Arc<StarlightMap>,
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
        Self { map }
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
        let galactic: direction::Galactic = target.to_frame();
        Ok(self.map.lookup(galactic.to_cartesian()))
    }

    /// Carry a [`Self::compute`] value to an observer that sees it in `direction`.
    pub(crate) fn at_ground(
        &self,
        source: StarlightOutputs,
        place: &StarlightPlace,
        orientation: &Orientation,
        direction: HorizontalTarget,
    ) -> StarlightOutputs {
        let horizon = place.horizon(orientation);
        place
            .table
            .apply(source, self.map.whole_sky(), &horizon, direction)
    }

    /// The integrated part of [`Self::at_ground`].
    pub(crate) fn integrated_at_ground(
        &self,
        source: BandPhotonRadiance,
        place: &StarlightPlace,
        orientation: &Orientation,
        direction: HorizontalTarget,
    ) -> BandPhotonRadiance {
        let sky = self.sky_over(place, orientation);
        place.table.apply_integrated(source, &sky, direction)
    }

    /// The integrated part of [`Self::at_ground`] for any map value and direction.
    pub(crate) fn propagation(
        &self,
        place: &StarlightPlace,
        orientation: &Orientation,
    ) -> GroundStarlight {
        place.table.whole_band(self.sky_over(place, orientation))
    }

    /// Like [`Self::propagation`], for the light between two wavelengths.
    pub(crate) fn band_propagation(
        &self,
        place: &StarlightPlace,
        orientation: &Orientation,
        band: [Nanometers; 2],
    ) -> Result<GroundStarlight> {
        place
            .table
            .sub_band(self.sky_over(place, orientation), band)
    }

    /// The integrated light of the map in the axes of an observer.
    fn sky_over(&self, place: &StarlightPlace, orientation: &Orientation) -> Harmonics {
        let [integrated, ..] = &self.map.whole_sky().parts;
        place.horizon(orientation).turn(integrated)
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
