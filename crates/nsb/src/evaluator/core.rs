// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Evaluator construction and the public point-evaluation facade.

use super::metadata::{
    airglow_selection_metadata, moonlight_metadata, starlight_metadata, zodiacal_metadata,
};
use super::point;
use super::target::{horizontal_direction, validate_observer, HorizontalTarget};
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
            zodiacal::ZodiacalModel::Leinert1998 => {
                ZodiacalLight::leinert1998(config.site_profile().clone())?
            }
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
        let prepared = PreparedPointQuery {
            observer: query.observer,
            target: query.target,
            components: query.components,
        };
        point::evaluate(self, &prepared, query.time)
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
        self.ground_starlight(observer, time)
    }

    /// [`Self::starlight_propagation`] of a validated query.
    pub(crate) fn ground_starlight(
        &self,
        observer: Observer,
        time: Time<UTC>,
    ) -> Result<starlight::GroundStarlight> {
        let model = self.integrated_starlight_model()?;
        match self.config.starlight_extinction() {
            starlight::StarlightExtinction::None => {
                Ok(starlight::GroundStarlight::above_atmosphere(1.0))
            }
            starlight::StarlightExtinction::SolarShapeFirstOrder => {
                let atmosphere = self.config.site_profile().atmosphere_at(observer);
                model.propagation(atmosphere, observer, time)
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
        let model = self.starlight_with_sub_bands()?;
        match self.config.starlight_extinction() {
            starlight::StarlightExtinction::None => {
                Ok(starlight::GroundStarlight::above_atmosphere(
                    starlight::source_fraction(lower, upper)?,
                ))
            }
            starlight::StarlightExtinction::SolarShapeFirstOrder => {
                let atmosphere = self.config.site_profile().atmosphere_at(observer);
                model.band_propagation(atmosphere, observer, time, [lower, upper])
            }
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
        time: Time<UTC>,
        target: Target,
        lower: Nanometers,
        upper: Nanometers,
    ) -> Result<PhotonsPerSquareCentimeterNanosecondSteradian> {
        let air = self.starlight_band_propagation(observer, time, lower, upper)?;
        let air = air.towards(seen_from(observer, time, target))?;
        Ok(self.starlight_source(target)?.integrated * air.direct.value() + air.scattered)
    }

    /// Moonlight between two wavelengths.
    pub(crate) fn evaluate_moonlight_band(
        &self,
        observer: Observer,
        time: Time<UTC>,
        target: Target,
        lower: Nanometers,
        upper: Nanometers,
    ) -> Result<PhotonsPerSquareCentimeterNanosecondSteradian> {
        match self.config.moonlight_model() {
            MoonlightModel::Jones2013Spectral => {
                moonlight::Jones2013Spectral::for_site_profile(observer, self.config.site_profile())
                    .compute_band(time, target, lower, upper)
            }
            MoonlightModel::KrisciunasSchaefer1991 => {
                // Without light there is nothing to divide among wavelengths.
                let full = self.evaluate_moonlight(observer, time, target)?.integrated;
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

    pub(crate) fn evaluate_airglow_resolved(
        &self,
        observer: Observer,
        time: Time<UTC>,
        target: Target,
    ) -> Result<(
        airglow::AirglowOutputs,
        crate::solar_activity::ResolvedSolarActivity,
    )> {
        let solar = crate::solar_activity::resolve_f107(time, self.config.solar_activity())?;
        let profile = self.config.site_profile().resolve(observer);
        let outputs =
            airglow::Airglow::with_shared_continuum(observer, Arc::clone(&self.airglow_continuum))
                .with_atmosphere(profile.atmosphere)
                .with_geometry(self.config.airglow_geometry().clone())
                .with_solar_radio_flux(solar.value)
                .with_scale(profile.airglow.scale)
                .with_calibration(self.config.site_profile().airglow_profile.clone())
                .compute(time, target)?;
        Ok((outputs, solar))
    }

    /// Starlight that reaches the observer from a resolved target.
    pub(crate) fn evaluate_starlight(
        &self,
        observer: Observer,
        time: Time<UTC>,
        target: Target,
    ) -> Result<starlight::StarlightOutputs> {
        let source = self.starlight_source(target)?;
        match (self.config.starlight_extinction(), &self.starlight) {
            (starlight::StarlightExtinction::SolarShapeFirstOrder, Some(model)) => model.at_ground(
                source,
                self.config.site_profile().atmosphere_at(observer),
                observer,
                time,
                seen_from(observer, time, target),
            ),
            _ => Ok(source),
        }
    }

    /// The integrated part of [`Self::evaluate_starlight`], for a known map value.
    pub(crate) fn integrated_starlight(
        &self,
        source: PhotonsPerSquareCentimeterNanosecondSteradian,
        observer: Observer,
        time: Time<UTC>,
        target: Target,
    ) -> Result<PhotonsPerSquareCentimeterNanosecondSteradian> {
        let air = self.ground_starlight(observer, time)?;
        let air = air.towards(seen_from(observer, time, target))?;
        Ok(source * air.direct.value() + air.scattered)
    }

    /// Map value above the atmosphere. It does not depend on place or time.
    pub(crate) fn starlight_source(&self, target: Target) -> Result<starlight::StarlightOutputs> {
        let model = self.starlight.as_ref().ok_or_else(|| {
            NsbError::Unsupported(
                concat!(
                    "starlight component requested but no starlight product is configured; ",
                    "provide a validated map with StarlightProduct::validated_external(...), ",
                    "use StarlightProduct::bundled_production_gaia_dr3(), or ",
                    "explicitly opt into StarlightProduct::with_experimental_map(...)"
                )
                .to_string(),
            )
        })?;
        model.compute(target)
    }

    pub(crate) fn evaluate_moonlight_with_sky(
        &self,
        observer: Observer,
        time: Time<UTC>,
        target: Target,
        sky: &moonlight::MoonlightSky,
    ) -> Result<moonlight::MoonOutputs> {
        match self.config.moonlight_model() {
            MoonlightModel::KrisciunasSchaefer1991 => {
                moonlight::KrisciunasSchaefer1991::published_reference(observer)
                    .compute_with_sky(time, target, sky)
            }
            MoonlightModel::Jones2013Spectral => {
                moonlight::Jones2013Spectral::for_site_profile(observer, self.config.site_profile())
                    .compute_with_sky(time, target, sky)
            }
        }
    }

    pub(crate) fn evaluate_moonlight(
        &self,
        observer: Observer,
        time: Time<UTC>,
        target: Target,
    ) -> Result<moonlight::MoonOutputs> {
        match self.config.moonlight_model() {
            MoonlightModel::KrisciunasSchaefer1991 => {
                moonlight::KrisciunasSchaefer1991::published_reference(observer)
                    .compute(time, target)
            }
            MoonlightModel::Jones2013Spectral => {
                moonlight::Jones2013Spectral::for_site_profile(observer, self.config.site_profile())
                    .compute(time, target)
            }
        }
    }
}

/// Where an observer sees a target.
fn seen_from(observer: Observer, time: Time<UTC>, target: Target) -> HorizontalTarget {
    horizontal_direction(target, &observer, time.to::<TT>().to::<JD>())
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
