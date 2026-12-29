// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Evaluator construction and the public point-evaluation facade.

use super::metadata::{
    airglow_selection_metadata, moonlight_metadata, starlight_metadata, zodiacal_metadata,
};
use super::orientation::{Orientation, Sight};
use super::point;
use super::target::{validate_observer, HorizontalTarget};
use super::types::*;
use crate::components::airglow::AirglowContinuum;
use crate::components::moonlight::MoonlightModel;
use crate::components::zodiacal::{self, ZodiacalLight};
use crate::components::{airglow, moonlight, starlight};
use crate::error::{NsbError, Result};
use crate::units::length::Nanometers;
use crate::units::radiometry::PhotonsPerSquareCentimeterNanosecondSteradian;
use std::sync::Arc;
use tempoch::{Time, JD, TT, UTC};

/// Reusable evaluator with parsed immutable component data.
#[cfg_attr(feature = "python", pyo3::pyclass(frozen, module = "nsb"))]
pub struct NsbEvaluator {
    identity: Arc<()>,
    zodiacal: ZodiacalLight,
    airglow_continuum: Arc<AirglowContinuum>,
    airglow_resolved: airglow::ResolvedAirglowSelection,
    starlight: Option<starlight::Starlight>,
    config: NsbModelConfig,
}

impl NsbEvaluator {
    /// Construct the generic production-safe planning configuration.
    pub fn new() -> Result<Self> {
        Self::with_config(NsbModelConfig::generic_clear_sky())
    }

    /// Construct from explicit immutable model choices.
    pub fn with_config(config: NsbModelConfig) -> Result<Self> {
        let airglow_resolved = airglow::resolve_airglow_selection(config.airglow_selection())?;
        if (config.site_profile().airglow_profile.is_some()
            || airglow_resolved.model == airglow::AirglowModel::ParanalPalaceOxygenV1)
            && !matches!(config.airglow_geometry(), airglow::AirglowGeometryModel::VanRhijn(g) if *g == airglow::VanRhijnConfig::default())
        {
            return Err(NsbError::Unsupported("registered continuum fits and experimental oxygen require the standard continuum geometry; oxygen uses separate source heights".into()));
        }
        let zodiacal = match config.zodiacal_model() {
            zodiacal::ZodiacalModel::Leinert1998 => ZodiacalLight::leinert1998()?,
        }
        .with_extinction(config.zodiacal_extinction());
        let airglow_continuum = airglow::load_continuum_for_model(airglow_resolved.model)?;
        let starlight = match config.starlight_product() {
            None => None,
            Some(starlight::StarlightProduct::BundledProductionGaiaDr3) => {
                Some(starlight::Starlight::bundled_production_model()?)
            }
            Some(starlight::StarlightProduct::ExperimentalMap(map)) => {
                Some(starlight::Starlight::with_shared_map(Arc::clone(map)))
            }
            Some(starlight::StarlightProduct::ValidatedExternalMap(map)) => {
                Some(starlight::Starlight::with_shared_map(map.shared_map()))
            }
        };
        Ok(Self {
            identity: Arc::new(()),
            zodiacal,
            airglow_continuum,
            airglow_resolved,
            starlight,
            config,
        })
    }

    /// Borrow the evaluator configuration.
    pub fn config(&self) -> &NsbModelConfig {
        &self.config
    }

    /// Describe selected components without performing a time-dependent
    /// radiance evaluation.
    pub fn describe_components(
        &self,
        observer: Observer,
        components: ComponentMask,
    ) -> Result<Vec<NsbComponentDescriptor>> {
        let mut descriptions = Vec::new();
        if components.contains(ComponentMask::ZODIACAL) {
            descriptions.push(NsbComponentDescriptor {
                name: "zodiacal",
                metadata: zodiacal_metadata(
                    self.config.zodiacal_model(),
                    self.config.zodiacal_extinction(),
                    self.config.site_profile(),
                ),
            });
        }
        if components.contains(ComponentMask::STARLIGHT) {
            if self.starlight.is_none() {
                return Err(NsbError::Unsupported(
                    "starlight component requested but no starlight product is configured".into(),
                ));
            }
            descriptions.push(NsbComponentDescriptor {
                name: "starlight",
                metadata: starlight_metadata(
                    self.config.starlight_product(),
                    self.starlight
                        .as_ref()
                        .map(|model| model.map().provenance()),
                    self.config.starlight_extinction(),
                    self.config.site_profile(),
                ),
            });
        }
        if components.contains(ComponentMask::AIRGLOW) {
            descriptions.push(NsbComponentDescriptor {
                name: "airglow",
                metadata: airglow_selection_metadata(
                    self.airglow_resolved,
                    self.config.site_profile(),
                    observer,
                    self.config.airglow_geometry(),
                    None,
                ),
            });
        }
        if components.contains(ComponentMask::MOON) {
            descriptions.push(NsbComponentDescriptor {
                name: "moon",
                metadata: moonlight_metadata(
                    self.config.moonlight_model(),
                    self.config.site_profile(),
                    observer,
                ),
            });
        }
        Ok(descriptions)
    }

    /// Evaluate selected components for one point query.
    pub fn evaluate(&self, query: &PointQuery) -> Result<NsbResult> {
        super::validate_geometry(query.observer, query.target)?;
        crate::time_range::validate_time(query.time)?;
        point::evaluate(self, query)
    }

    /// Effect of the configured propagation on Starlight, for any direction.
    ///
    /// Applied to the values of the same configuration with
    /// [`crate::StarlightExtinction::None`], it gives what [`Self::evaluate`]
    /// reports. Use it for images of the whole sky, where the altitude and azimuth
    /// of each pixel are already known.
    ///
    /// # Errors
    /// Fails when no Starlight product is configured, the map is spectral, the
    /// observer is not finite, or the time is beyond the UT1 predictions.
    pub fn starlight_propagation(
        &self,
        observer: Observer,
        time: Time<UTC>,
    ) -> Result<starlight::GroundStarlight> {
        validate_observer(observer)?;
        crate::time_range::validate_time(time)?;
        let model = self.integrated_starlight_model()?;
        Ok(match self.starlight_place(observer)? {
            None => starlight::GroundStarlight::above_atmosphere(1.0),
            Some(place) => {
                let orientation = Orientation::at(observer, time.to::<TT>().to::<JD>());
                model.propagation(&place, &orientation)
            }
        })
    }

    /// The air that starlight crosses over a place, unless the map values are wanted.
    pub(crate) fn starlight_place(
        &self,
        observer: Observer,
    ) -> Result<Option<starlight::StarlightPlace>> {
        match self.config.starlight_extinction() {
            starlight::StarlightExtinction::None => Ok(None),
            starlight::StarlightExtinction::SolarShapeFirstOrder => {
                let atmosphere = self.config.site_profile().atmosphere_at(observer);
                starlight::StarlightPlace::new(observer, atmosphere).map(Some)
            }
        }
    }

    /// Like [`Self::starlight_propagation`], for the light between two wavelengths.
    ///
    /// `direct` multiplies the 300–650 nm map value, so it includes the fraction
    /// of the source light that the band holds. Applied to the values of the same
    /// configuration with [`crate::StarlightExtinction::None`], it gives the
    /// Starlight of [`Self::integrate_band_components`].
    ///
    /// # Errors
    /// Fails as [`Self::starlight_propagation`] does, when the band leaves
    /// 300–650 nm, or when the configuration does not accept an assumed spectrum;
    /// see [`NsbModelConfig::with_starlight_spectrum`].
    pub fn starlight_band_propagation(
        &self,
        observer: Observer,
        time: Time<UTC>,
        lower: Nanometers,
        upper: Nanometers,
    ) -> Result<starlight::GroundStarlight> {
        validate_observer(observer)?;
        crate::time_range::validate_time(time)?;
        crate::band::validate_band(lower, upper)?;
        let orientation = Orientation::at(observer, time.to::<TT>().to::<JD>());
        self.ground_starlight_band(observer, &orientation, [lower, upper])
    }

    /// [`Self::starlight_band_propagation`] of a validated query.
    fn ground_starlight_band(
        &self,
        observer: Observer,
        orientation: &Orientation,
        [lower, upper]: [Nanometers; 2],
    ) -> Result<starlight::GroundStarlight> {
        let model = self.starlight_with_sub_bands()?;
        match self.starlight_place(observer)? {
            None => {
                let fraction = starlight::source_fraction(lower, upper)?;
                Ok(starlight::GroundStarlight::above_atmosphere(fraction))
            }
            Some(place) => model.band_propagation(&place, orientation, [lower, upper]),
        }
    }

    /// The Starlight model, when its map holds one value for the whole band.
    fn integrated_starlight_model(&self) -> Result<&starlight::Starlight> {
        let model = self
            .starlight
            .as_ref()
            .ok_or_else(|| NsbError::Unsupported("no starlight product is configured".into()))?;
        if model.map().is_spectral() {
            return Err(NsbError::Unsupported(
                "spectral starlight needs evaluate_spectral_starlight".into(),
            ));
        }
        Ok(model)
    }

    /// The Starlight model, when its sub-bands have a declared spectral basis.
    pub(crate) fn starlight_with_sub_bands(&self) -> Result<&starlight::Starlight> {
        let model = self.integrated_starlight_model()?;
        match self.config.starlight_spectrum() {
            starlight::StarlightSpectrum::SolarShape => Ok(model),
            starlight::StarlightSpectrum::Unknown => Err(NsbError::Unsupported(
                "the starlight map has no spectrum; accept an assumed one with NsbModelConfig::with_starlight_spectrum".into(),
            )),
        }
    }

    /// Starlight at the ground between two wavelengths.
    pub(crate) fn evaluate_starlight_band(
        &self,
        observer: Observer,
        orientation: &Orientation,
        sight: Sight,
        band: [Nanometers; 2],
    ) -> Result<PhotonsPerSquareCentimeterNanosecondSteradian> {
        let air = self.ground_starlight_band(observer, orientation, band)?;
        let air = air.towards(sight.direction)?;
        Ok(self.starlight_source(sight.target)?.integrated * air.direct.value() + air.scattered)
    }

    /// Moonlight between two wavelengths.
    pub(crate) fn evaluate_moonlight_band(
        &self,
        observer: Observer,
        direction: HorizontalTarget,
        sky: &moonlight::MoonlightSky,
        [lower, upper]: [Nanometers; 2],
    ) -> Result<PhotonsPerSquareCentimeterNanosecondSteradian> {
        match self.config.moonlight_model() {
            MoonlightModel::Jones2013Spectral => {
                moonlight::Jones2013Spectral::for_site_profile(observer, self.config.site_profile())
                    .compute_band(direction, sky, lower, upper)
            }
            MoonlightModel::KrisciunasSchaefer1991 => {
                // Without light there is nothing to divide among wavelengths.
                let full = self
                    .evaluate_moonlight(observer, direction, sky)?
                    .integrated;
                if full.value() == 0.0 {
                    return Ok(full);
                }
                Err(NsbError::Unsupported(
                    "the Krisciunas & Schaefer moonlight model has no spectrum for a sub-band; use Jones2013Spectral".into(),
                ))
            }
        }
    }

    pub(crate) fn identity(&self) -> &Arc<()> {
        &self.identity
    }

    pub(crate) fn zodiacal(&self) -> &ZodiacalLight {
        &self.zodiacal
    }

    pub(crate) fn airglow_continuum(&self) -> &Arc<AirglowContinuum> {
        &self.airglow_continuum
    }

    pub(crate) fn airglow_resolved(&self) -> airglow::ResolvedAirglowSelection {
        self.airglow_resolved
    }

    pub(crate) fn starlight(&self) -> Option<&starlight::Starlight> {
        self.starlight.as_ref()
    }

    pub(crate) fn model_config(&self) -> &NsbModelConfig {
        &self.config
    }

    /// The configured airglow model at one place.
    pub(crate) fn airglow_at(&self, observer: Observer) -> airglow::Airglow {
        let site = self.config.site_profile();
        let profile = site.resolve(observer);
        airglow::Airglow::with_shared_continuum(observer, Arc::clone(&self.airglow_continuum))
            .with_atmosphere(profile.atmosphere)
            .with_geometry(self.config.airglow_geometry().clone())
            .with_scale(profile.airglow.scale)
            .with_calibration(site.airglow_profile.clone())
    }

    /// Starlight that reaches the observer from a direction.
    pub(crate) fn evaluate_starlight(
        &self,
        observer: Observer,
        orientation: &Orientation,
        sight: Sight,
    ) -> Result<starlight::StarlightOutputs> {
        let model = self.starlight_model()?;
        let source = model.compute(sight.target)?;
        Ok(match self.starlight_place(observer)? {
            None => source,
            Some(place) => model.at_ground(source, &place, orientation, sight.direction),
        })
    }

    /// The integrated part of [`Self::evaluate_starlight`], for a known map value.
    pub(crate) fn integrated_starlight(
        &self,
        source: PhotonsPerSquareCentimeterNanosecondSteradian,
        place: &starlight::StarlightPlace,
        orientation: &Orientation,
        direction: HorizontalTarget,
    ) -> Result<PhotonsPerSquareCentimeterNanosecondSteradian> {
        let model = self.starlight_model()?;
        Ok(model.integrated_at_ground(source, place, orientation, direction))
    }

    /// Map value above the atmosphere. It does not depend on place or time.
    pub(crate) fn starlight_source(&self, target: Target) -> Result<starlight::StarlightOutputs> {
        self.starlight_model()?.compute(target)
    }

    fn starlight_model(&self) -> Result<&starlight::Starlight> {
        self.starlight.as_ref().ok_or_else(|| {
            NsbError::Unsupported(
                concat!(
                    "starlight component requested but no starlight product is configured; ",
                    "provide a validated map with StarlightProduct::validated_external(...), ",
                    "use StarlightProduct::bundled_production_gaia_dr3(), or ",
                    "explicitly opt into StarlightProduct::with_experimental_map(...)"
                )
                .to_string(),
            )
        })
    }

    /// Moonlight in one direction, for the Moon of that instant.
    pub(crate) fn evaluate_moonlight(
        &self,
        observer: Observer,
        direction: HorizontalTarget,
        sky: &moonlight::MoonlightSky,
    ) -> Result<moonlight::MoonOutputs> {
        match self.config.moonlight_model() {
            MoonlightModel::KrisciunasSchaefer1991 => {
                moonlight::KrisciunasSchaefer1991::published_reference().compute(direction, sky)
            }
            MoonlightModel::Jones2013Spectral => {
                moonlight::Jones2013Spectral::for_site_profile(observer, self.config.site_profile())
                    .compute(direction, sky)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::NsbError;
    use siderust::catalogs::observatories;
    use siderust::coordinates::centers::Geodetic;
    use siderust::coordinates::frames::ECEF;

    fn paranal() -> Geodetic<ECEF> {
        observatories::EL_PARANAL.geodetic()
    }

    #[test]
    fn describe_components_rejects_starlight_without_configured_product() {
        let evaluator = NsbEvaluator::with_config(
            crate::evaluator::types::test_support::without_starlight_product(
                NsbModelConfig::generic_clear_sky(),
            ),
        )
        .unwrap();

        assert!(matches!(
            evaluator.describe_components(paranal(), ComponentMask::STARLIGHT),
            Err(NsbError::Unsupported(message))
                if message == "starlight component requested but no starlight product is configured"
        ));
    }

    #[test]
    fn evaluate_rejects_starlight_without_configured_product() {
        use chrono::{DateTime, Utc};
        use tempoch::{Time, UTC};

        let evaluator = NsbEvaluator::with_config(
            crate::evaluator::types::test_support::without_starlight_product(
                NsbModelConfig::generic_clear_sky(),
            ),
        )
        .unwrap();
        let time = Time::<UTC>::from_chrono(
            DateTime::parse_from_rfc3339("2023-09-04T01:48:00Z")
                .unwrap()
                .with_timezone(&Utc),
        );
        let target = Target::new(266.41683 * crate::DEG, -29.00781 * crate::DEG);
        let err = evaluator
            .evaluate(
                &PointQuery::new(paranal(), time, target).with_components(ComponentMask::STARLIGHT),
            )
            .unwrap_err();
        assert!(matches!(err, NsbError::Unsupported(_)));
    }

    #[test]
    fn spectral_evaluation_rejects_missing_product() {
        use crate::transport::single::starlight::StarlightGeometry;
        use crate::units::qtty::{Degrees, Nanometers};
        use siderust::coordinates::spherical::direction::Horizontal;
        let evaluator = NsbEvaluator::with_config(
            crate::evaluator::types::test_support::without_starlight_product(
                NsbModelConfig::generic_clear_sky(),
            ),
        )
        .unwrap();
        let error = evaluator
            .evaluate_spectral_starlight(
                StarlightGeometry {
                    observer: paranal(),
                    tt: tempoch::JulianDate::new(2459680.8),
                    ut1: tempoch::JulianDate::new(2459680.7992),
                },
                Horizontal::new(Degrees::new(60.), Degrees::new(0.)),
                [360., 390.].map(Nanometers::new),
                crate::SpectralStarlightMode::Identity,
            )
            .unwrap_err();
        assert!(matches!(error, NsbError::Unsupported(_)));
    }

    #[test]
    fn config_returns_borrow_not_owned_clone() {
        let evaluator = NsbEvaluator::new().unwrap();
        let borrowed: &NsbModelConfig = evaluator.config();
        assert_eq!(
            borrowed.airglow_selection(),
            airglow::AirglowSelection::Automatic
        );
    }

    #[test]
    fn oxygen_f107_domain_reuses_loaded_continuum_across_evaluations() {
        use tempoch::{Time, UTC};
        let mut evaluator = NsbEvaluator::with_config(
            NsbModelConfig::generic_clear_sky()
                .with_solar_radio_flux(crate::SolarFluxUnits::new(130.0)),
        )
        .unwrap();
        // A synthetic asset interval distinguishes the retained evaluator context
        // from any freshly loaded built-in asset. No production test hooks/cache.
        let source = include_str!("../../data/airglow_palace_v1.dat").replace(
            "solar_flux_evidence_range_sfu 67 166",
            "solar_flux_evidence_range_sfu 80 180",
        );
        evaluator.airglow_continuum = Arc::new(source.parse().unwrap());
        let time = Time::<UTC>::from_chrono("2023-09-04T01:48:00Z".parse().unwrap());
        let query = PointQuery::new(
            paranal(),
            time,
            Target::new(266.41683 * crate::DEG, -29.00781 * crate::DEG),
        )
        .with_components(ComponentMask::AIRGLOW);
        let reference = evaluator.evaluate(&query).unwrap();
        for _ in 0..32 {
            let result = evaluator.evaluate(&query).unwrap();
            assert_eq!(
                result.integrated.value().to_bits(),
                reference.integrated.value().to_bits()
            );
            let domain = result.components[0]
                .metadata
                .oxygen_f107_domain
                .as_ref()
                .unwrap();
            assert_eq!((domain.training_range_low_sfu, domain.training_range_high_sfu), (80.0, 180.0),
                "metadata must reuse the evaluator's parsed continuum, never reload the built-in asset");
        }
    }
}
