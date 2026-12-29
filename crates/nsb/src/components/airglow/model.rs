// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
use super::calibration::AirglowContinuum;
use super::continuum::{
    evaluate_continuum, integrate_attenuated_continuum_band, validate_airglow_inputs,
    AirglowEvaluationContext,
};
use super::geometry::{AirglowGeometryModel, VanRhijnConfig};
use super::output::AirglowOutputs;
use super::units::SolarFluxUnits;
use crate::error::Result;
use crate::site::AtmosphericConditions;
use crate::units::angular::Degrees;
use crate::units::radiometry::PhotonsPerSquareCentimeterNanosecondSteradian as BandPhotonRadiance;
use crate::units::ScaleFactors;
use siderust::coordinates::centers::Geodetic;
use siderust::coordinates::frames::ECEF;
use std::sync::Arc;
use tempoch::{Time, UTC};

/// Supported scientific Airglow models.
///
/// This selects the scientific parameterization used to estimate Airglow. It is
/// independent of emitting-volume geometry and site calibration/maturity.
/// Additional scientifically supported models may be added in future releases;
/// downstream matches should include a wildcard arm.
///
/// Model *selection* (automatic versus explicit) is owned by
/// [`super::AirglowSelection`], not by this enum alone.
#[cfg_attr(
    feature = "python",
    pyo3::pyclass(
        eq,
        frozen,
        rename_all = "SCREAMING_SNAKE_CASE",
        module = "nsb",
        from_py_object
    )
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum AirglowModel {
    /// PALACE v1.0 Paranal unresolved-continuum planning model.
    ///
    /// This preserves PALACE's continuum templates and climatology, but excludes
    /// its emission-line model. Explicit selection remains fully supported for
    /// historical reproducibility. It is not a globally calibrated climatology
    /// or a CTAO site calibration. Automatic selection uses
    /// [`Self::ParanalPalaceOxygenV1`] instead.
    ParanalPalaceV1,
    /// Continuum plus PALACE Og/Or oxygen lines, vacuum 300–650 nm.
    ///
    /// This is the temporary Automatic planning fallback until a global
    /// climatological model is admitted. The default change is a
    /// release-policy reference-model choice; maturity remains experimental and
    /// does not constitute independent absolute observational admission.
    /// Zenith distance is limited to ≤60° (Oxygen domain).
    ParanalPalaceOxygenV1,
}

impl AirglowModel {
    /// Stable machine-readable scientific model identifier.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ParanalPalaceV1 => "paranal-palace-v1",
            Self::ParanalPalaceOxygenV1 => "paranal-palace-oxygen-v1",
        }
    }
}

/// What airglow depends on besides the place and the direction.
#[derive(Debug, Clone, Copy)]
pub(crate) struct AirglowMoment {
    pub(crate) time: Time<UTC>,
    pub(crate) solar_radio_flux: SolarFluxUnits,
    /// Whether the Sun is low enough; see [`super::temporal::is_airglow_night`].
    pub(crate) night: bool,
}

#[derive(Debug, Clone)]
/// Empirical airglow continuum evaluator for an arbitrary Earth location.
///
/// Geographic support is independent of scientific calibration maturity. The
/// bundled continuum is Paranal-derived and is used as a generic/planning proxy
/// unless a future, explicit validated calibration path selects otherwise.
pub(crate) struct Airglow {
    location: Geodetic<ECEF>,
    continuum: Arc<AirglowContinuum>,
    atmosphere: AtmosphericConditions,
    geometry: AirglowGeometryModel,
    scale: ScaleFactors,
    profile: Option<Arc<crate::site::AirglowCalibrationProfile>>,
}

impl Airglow {
    pub(crate) fn with_shared_continuum(
        location: Geodetic<ECEF>,
        continuum: Arc<AirglowContinuum>,
    ) -> Self {
        let geometry = AirglowGeometryModel::VanRhijn(VanRhijnConfig::from_continuum_height(
            continuum.representative_emission_height_km(),
        ));
        Self {
            location,
            continuum,
            atmosphere: AtmosphericConditions::generic_clear_sky(location),
            geometry,
            scale: ScaleFactors::new(1.0),
            profile: None,
        }
    }

    pub(crate) fn with_calibration(
        mut self,
        profile: Option<Arc<crate::site::AirglowCalibrationProfile>>,
    ) -> Self {
        self.profile = profile;
        self
    }

    fn validate_calibration(
        &self,
        now: AirglowMoment,
        altitude: Degrees,
        band: [f64; 2],
    ) -> Result<()> {
        if let Some(profile) = &self.profile {
            let flux = now.solar_radio_flux.value();
            profile.validate_query(self.location, now.time, altitude, flux, band)?;
        }
        Ok(())
    }

    /// Select atmospheric pressure/Rayleigh/Mie assumptions for Noll scattering.
    ///
    /// Atmospheric choices affect propagation only and preserve the scientific
    /// profile and calibration maturity.
    pub fn with_atmosphere(mut self, atmosphere: AtmosphericConditions) -> Self {
        self.atmosphere = atmosphere;
        self
    }

    /// Select the emitting-volume line-of-sight geometry model.
    ///
    /// This does not change atmospheric extinction/scattering or calibration
    /// maturity. Van Rhijn is the default; vertical profiles must be selected
    /// explicitly.
    pub fn with_geometry(mut self, geometry: AirglowGeometryModel) -> Self {
        self.geometry = geometry;
        self
    }

    /// Apply an explicit multiplicative continuum scale.
    ///
    /// A caller-provided scale is operational input, not calibration evidence,
    /// and therefore preserves the model's scientific maturity.
    pub fn with_scale(mut self, scale: ScaleFactors) -> Self {
        self.scale = scale;
        self
    }

    /// Evaluate airglow at one altitude.
    pub fn compute(&self, now: AirglowMoment, altitude: Degrees) -> Result<AirglowOutputs> {
        self.validate_calibration(now, altitude, [300., 650.])?;
        let context = self.context(now);
        let mut out = evaluate_continuum(&self.continuum, now.time, altitude, now.night, &context)?;
        if let Some(profile) = &self.profile {
            if let Some(relative) = out.relative_uncertainty {
                let total = out.integrated.value();
                let lines = if self.continuum.oxygen_enabled {
                    super::oxygen::integrate(
                        now.time,
                        self.location,
                        altitude,
                        self.atmosphere,
                        now.solar_radio_flux.value(),
                        300.,
                        650.,
                    )?
                    .0
                } else {
                    0.
                };
                let scale_error =
                    (total - lines).max(0.) * profile.variance().sqrt() / profile.scale().value();
                out.relative_uncertainty = Some((relative * total).hypot(scale_error) / total);
            }
        }
        Ok(out)
    }

    /// The part of [`Self::compute`] between two wavelengths in nm.
    ///
    /// Inputs are checked by day too: an invalid one is never a physical zero.
    pub(crate) fn compute_band(
        &self,
        now: AirglowMoment,
        altitude: Degrees,
        band: [f64; 2],
    ) -> Result<BandPhotonRadiance> {
        self.validate_calibration(now, altitude, band)?;
        let context = self.context(now);
        validate_airglow_inputs(altitude, &context, self.continuum.oxygen_enabled)?;
        if !now.night {
            return Ok(BandPhotonRadiance::new(0.0));
        }
        let [lower, upper] = band;
        Ok(integrate_attenuated_continuum_band(
            &self.continuum,
            now.time,
            altitude,
            &context,
            lower,
            upper,
        )?
        .integrated)
    }

    /// The integrated value of [`Self::compute`], without its other outputs.
    pub(crate) fn compute_integrated(
        &self,
        now: AirglowMoment,
        altitude: Degrees,
    ) -> Result<BandPhotonRadiance> {
        self.compute_band(now, altitude, [300., 650.])
    }

    fn context(&self, now: AirglowMoment) -> AirglowEvaluationContext {
        AirglowEvaluationContext {
            location: self.location,
            atmosphere: self.atmosphere,
            geometry: self.geometry.clone(),
            solar_radio_flux: now.solar_radio_flux,
            user_scale: self.scale,
        }
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::super::calibration::load_builtin_standard;
    use super::super::temporal::is_airglow_night;
    use super::*;
    use crate::components::sun::SunPosition;
    use crate::evaluator::{Orientation, Target};
    use crate::site::SiteProfileConfig;
    use tempoch::{JD, TT};

    pub(crate) fn is_night_at(time: Time<UTC>, location: Geodetic<ECEF>) -> bool {
        let jd = time.to::<TT>().to::<JD>();
        is_airglow_night(SunPosition::at(jd).seen_from(&Orientation::at(location, jd)))
    }

    impl Airglow {
        /// Airglow toward a star at one instant.
        pub(crate) fn toward(
            &self,
            time: Time<UTC>,
            target: Target,
            solar_radio_flux: SolarFluxUnits,
        ) -> Result<AirglowOutputs> {
            let orientation = Orientation::at(self.location, time.to::<TT>().to::<JD>());
            let now = AirglowMoment {
                time,
                solar_radio_flux,
                night: is_night_at(time, self.location),
            };
            self.compute(now, orientation.sight(target.into()).direction.alt())
        }
    }

    pub(crate) fn standard_clear_sky(location: Geodetic<ECEF>) -> Result<Airglow> {
        let continuum = Arc::new(load_builtin_standard()?);
        Ok(Airglow::with_shared_continuum(location, continuum)
            .with_atmosphere(AtmosphericConditions::generic_clear_sky(location)))
    }

    pub(crate) fn for_site_profile(
        location: Geodetic<ECEF>,
        site_profile: &SiteProfileConfig,
    ) -> Result<Airglow> {
        let profile = site_profile.resolve(location);
        let continuum = Arc::new(load_builtin_standard()?);
        Ok(Airglow::with_shared_continuum(location, continuum)
            .with_atmosphere(profile.atmosphere)
            .with_scale(profile.airglow.scale))
    }

    pub(crate) fn with_continuum(location: Geodetic<ECEF>, continuum: AirglowContinuum) -> Airglow {
        Airglow::with_shared_continuum(location, Arc::new(continuum))
    }

    pub(crate) fn geometry(model: &Airglow) -> &AirglowGeometryModel {
        &model.geometry
    }
}
