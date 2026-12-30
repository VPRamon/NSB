// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
use super::harmonics::Tilt;
use super::map::StarlightMap;
use super::output::StarlightOutputs;
use super::propagation::{source_fraction, GroundStarlight, PropagationTable};
#[cfg(nsb_bundled_production_starlight)]
use super::validated::ValidatedStarlightMap;
use super::whole_sky::{zenith_from_pole, Horizon, WholeSky};
#[cfg(nsb_bundled_production_starlight)]
use crate::data::bundled::{
    BUNDLED_PRODUCTION_STARLIGHT_MANIFEST, BUNDLED_PRODUCTION_STARLIGHT_MAP,
};
use crate::error::{NsbError, Result};
use crate::evaluator::{HorizontalTarget, Observer, Orientation, Sight, Target};
use crate::recent::Recent;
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

    /// The starlight that an observer sees, or the map itself without a place.
    pub(crate) fn over(
        &self,
        place: Option<&StarlightPlace>,
        orientation: &Orientation,
    ) -> StarlightSky {
        let ground = |place: &StarlightPlace| {
            let sky = self.map.whole_sky().turned_to(&place.horizon(orientation));
            (Arc::clone(&place.table), Box::new(sky))
        };
        StarlightSky {
            model: self.clone(),
            ground: place.map(ground),
        }
    }

    /// [`StarlightSky::integrated`] for a known map value, when one direction is enough.
    pub(crate) fn integrated_at_ground(
        &self,
        source: BandPhotonRadiance,
        place: &StarlightPlace,
        orientation: &Orientation,
        direction: HorizontalTarget,
    ) -> BandPhotonRadiance {
        let [integrated, ..] = &self.map.whole_sky().parts;
        let sky = place.horizon(orientation).turn(integrated);
        place.table.apply_integrated(source, &sky, direction)
    }

    pub(crate) fn shared_map(&self) -> Arc<StarlightMap> {
        Arc::clone(&self.map)
    }

    /// Return the backing map.
    pub(crate) fn map(&self) -> &StarlightMap {
        &self.map
    }
}

/// Starlight over one place at one instant.
#[derive(Debug, Clone)]
pub(crate) struct StarlightSky {
    model: Starlight,
    /// The air, and the light of the whole map in the axes of the horizon.
    ground: Option<(Arc<PropagationTable>, Box<WholeSky>)>,
}

impl StarlightSky {
    pub(crate) fn light(&self, sight: Sight) -> Result<StarlightOutputs> {
        let source = self.model.compute(sight.target)?;
        Ok(match &self.ground {
            None => source,
            Some((table, sky)) => table.apply(source, sky, sight.direction),
        })
    }

    /// The integrated part of [`Self::light`].
    pub(crate) fn integrated(&self, sight: Sight) -> Result<BandPhotonRadiance> {
        let source = self.model.compute(sight.target)?.integrated;
        Ok(match &self.ground {
            None => source,
            Some((table, sky)) => table.apply_integrated(source, &sky.parts[0], sight.direction),
        })
    }

    /// The part of [`Self::integrated`] between two wavelengths.
    pub(crate) fn between(
        &self,
        sight: Sight,
        band: [Nanometers; 2],
    ) -> Result<BandPhotonRadiance> {
        let source = self.model.compute(sight.target)?.integrated;
        let air = self.band_propagation(band)?.towards(sight.direction)?;
        Ok(source * air.direct.value() + air.scattered)
    }

    /// [`Self::integrated`] for any map value and direction.
    pub(crate) fn propagation(&self) -> GroundStarlight {
        match &self.ground {
            None => GroundStarlight::above_atmosphere(1.0),
            Some((table, sky)) => table.whole_band(sky.parts[0].clone()),
        }
    }

    /// [`Self::between`] for any map value and direction.
    pub(crate) fn band_propagation(
        &self,
        [lower, upper]: [Nanometers; 2],
    ) -> Result<GroundStarlight> {
        match &self.ground {
            None => source_fraction(lower, upper).map(GroundStarlight::above_atmosphere),
            Some((table, sky)) => table.sub_band(sky.parts[0].clone(), [lower, upper]),
        }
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
