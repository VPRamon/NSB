// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Evaluator construction and the public point-evaluation facade.

use super::metadata::{
    airglow_metadata, moonlight_metadata, starlight_metadata, twilight_metadata, zodiacal_metadata,
};
use super::orientation::Orientation;
use super::sky::Sky;
use super::target::{validate_observer, HorizontalTarget};
use super::types::*;
use crate::components::starlight::StarlightSky;
use crate::components::zodiacal::ZodiacalLight;
use crate::components::{airglow, starlight};
use crate::error::{NsbError, Result};
use crate::site::air_column::AirColumn;
use crate::units::length::Nanometers;
use crate::units::radiometry::PhotonsPerSquareCentimeterNanosecondSteradian;
use std::sync::Arc;
use tempoch::{Time, JD, TT, UTC};

/// Reusable evaluator with parsed immutable component data.
///
/// Its clones are the same evaluator: they share the data and cost nothing to make.
#[cfg_attr(feature = "python", pyo3::pyclass(frozen, module = "nsb"))]
#[derive(Clone)]
pub struct NsbEvaluator {
    data: Arc<EvaluatorData>,
}

struct EvaluatorData {
    airglow_emission: Arc<airglow::AirglowEmission>,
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
        let airglow_emission = Arc::new(airglow::AirglowEmission::of(airglow_resolved.model)?);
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
            data: Arc::new(EvaluatorData {
                airglow_emission,
                airglow_resolved,
                starlight,
                config,
            }),
        })
    }

    /// Borrow the evaluator configuration.
    pub fn config(&self) -> &NsbModelConfig {
        &self.data.config
    }

    /// Describe selected components without performing a time-dependent
    /// radiance evaluation.
    pub fn describe_components(
        &self,
        observer: Observer,
        components: ComponentMask,
    ) -> Result<Vec<NsbComponentDescriptor>> {
        let mut descriptions = Vec::new();
        let mut describe =
            |name, metadata| descriptions.push(NsbComponentDescriptor { name, metadata });
        if components.contains(ComponentMask::ZODIACAL) {
            describe("zodiacal", zodiacal_metadata(self));
        }
        if components.contains(ComponentMask::STARLIGHT) {
            if self.starlight().is_none() {
                return Err(NsbError::Unsupported(
                    "starlight component requested but no starlight product is configured".into(),
                ));
            }
            describe("starlight", starlight_metadata(self));
        }
        if components.contains(ComponentMask::AIRGLOW) {
            describe("airglow", airglow_metadata(self, observer, None));
        }
        if components.contains(ComponentMask::MOON) {
            describe("moon", moonlight_metadata(self, observer));
        }
        if components.contains(ComponentMask::TWILIGHT) {
            describe("twilight", twilight_metadata(self, observer));
        }
        Ok(descriptions)
    }

    /// Evaluate selected components for one point query.
    ///
    /// For many directions at the same place and time, ask [`Self::sky`] once.
    pub fn evaluate(&self, query: &PointQuery) -> Result<NsbResult> {
        self.sky_of(query)?.evaluate(query.target)
    }

    /// The sky of a query, once its target is known to be valid.
    pub(crate) fn sky_of(&self, query: &PointQuery) -> Result<Sky> {
        super::validate_geometry(query.observer, query.target)?;
        self.sky(query.observer, query.time, query.components)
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
        self.check_integrated_starlight()?;
        let orientation = Orientation::at(observer, time.to::<TT>().to::<JD>());
        Ok(self.starlight_over(&orientation)?.propagation())
    }

    /// Starlight over an observer at one instant.
    pub(super) fn starlight_over(&self, orientation: &Orientation) -> Result<StarlightSky> {
        let model = self.starlight_model()?;
        let place = self.starlight_place(*orientation.observer())?;
        Ok(model.over(place.as_ref(), orientation))
    }

    /// The air that starlight crosses over a place, unless the map values are wanted.
    pub(crate) fn starlight_place(
        &self,
        observer: Observer,
    ) -> Result<Option<starlight::StarlightPlace>> {
        match self.config().starlight_extinction() {
            starlight::StarlightExtinction::None => Ok(None),
            starlight::StarlightExtinction::SolarShapeFirstOrder => {
                let atmosphere = self.config().site_profile().atmosphere_at(observer);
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
        self.check_starlight_sub_bands()?;
        let orientation = Orientation::at(observer, time.to::<TT>().to::<JD>());
        self.starlight_over(&orientation)?
            .band_propagation([lower, upper])
    }

    /// Check that the Starlight map holds one value for the whole band.
    fn check_integrated_starlight(&self) -> Result<()> {
        let model = self
            .starlight()
            .ok_or_else(|| NsbError::Unsupported("no starlight product is configured".into()))?;
        if model.map().is_spectral() {
            return Err(NsbError::Unsupported(
                "spectral starlight needs evaluate_spectral_starlight".into(),
            ));
        }
        Ok(())
    }

    /// Check that the sub-bands of Starlight have a declared spectral basis.
    pub(super) fn check_starlight_sub_bands(&self) -> Result<()> {
        self.check_integrated_starlight()?;
        match self.config().starlight_spectrum() {
            starlight::StarlightSpectrum::SolarShape => Ok(()),
            starlight::StarlightSpectrum::Unknown => Err(NsbError::Unsupported(
                "the starlight map has no spectrum; accept an assumed one with NsbModelConfig::with_starlight_spectrum".into(),
            )),
        }
    }

    /// Whether both are clones of one evaluator.
    pub(crate) fn is(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.data, &other.data)
    }

    pub(crate) fn zodiacal(&self) -> ZodiacalLight {
        ZodiacalLight {
            model: self.config().zodiacal_model(),
            extinction: self.config().zodiacal_extinction(),
        }
    }

    pub(crate) fn airglow_emission(&self) -> &airglow::AirglowEmission {
        &self.data.airglow_emission
    }

    pub(crate) fn airglow_resolved(&self) -> airglow::ResolvedAirglowSelection {
        self.data.airglow_resolved
    }

    pub(crate) fn starlight(&self) -> Option<&starlight::Starlight> {
        self.data.starlight.as_ref()
    }

    /// The air above a place, in the atmosphere of the site profile.
    pub(crate) fn air_column(&self, observer: Observer) -> Result<Arc<AirColumn>> {
        AirColumn::shared(self.config().site_profile().atmosphere_at(observer))
    }

    /// The configured airglow model at one place, through the air above it.
    pub(crate) fn airglow_at(&self, observer: Observer, air: &Arc<AirColumn>) -> airglow::Airglow {
        let site = self.config().site_profile();
        airglow::Airglow::new(
            observer,
            Arc::clone(&self.data.airglow_emission),
            Arc::clone(air),
        )
        .with_geometry(self.config().airglow_geometry().clone())
        .with_scale(site.airglow_scale())
        .with_calibration(site.airglow_profile.clone())
    }

    /// Starlight that reaches an observer from a direction with a known map value.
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
        self.starlight().ok_or_else(|| {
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
        let data = Arc::get_mut(&mut evaluator.data).expect("no clone was made");
        let emission = Arc::get_mut(&mut data.airglow_emission).expect("no sky was made");
        emission.continuum = source.parse().unwrap();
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
