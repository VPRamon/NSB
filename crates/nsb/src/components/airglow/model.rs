// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
use super::calibration::{load_builtin_standard, AirglowContinuum, TemplateWeights};
use super::extinction::scattering_path;
use super::geometry::{AirglowGeometryModel, VanRhijnConfig};
use super::output::AirglowOutputs;
use super::oxygen::{validated_zenith_distance, Oxygen};
use super::selection::{AirglowEvaluationOutcome, AirglowPhysicalZeroReason};
use super::temporal::palace_climatology_coordinates;
use super::units::{is_valid_solar_flux, SolarFluxUnits, RAYLEIGH};
use crate::error::{NsbError, Result};
use crate::site::air_column::AirColumn;
use crate::spectra::{PhotonSpectrum, Samples, BAND};
use crate::units::angular::Degrees;
use crate::units::length::Nanometers;
use crate::units::radiometry::PhotonsPerSquareCentimeterNanosecondSteradian as BandPhotonRadiance;
use crate::units::ScaleFactors;
use chrono::NaiveDateTime;
use siderust::coordinates::centers::Geodetic;
use siderust::coordinates::frames::ECEF;
use std::sync::Arc;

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

/// What shines in a model: a continuum and, in some of them, the oxygen lines.
#[derive(Debug, Clone)]
pub(crate) struct AirglowEmission {
    pub(crate) continuum: AirglowContinuum,
    pub(super) oxygen: Option<Oxygen>,
}

impl AirglowEmission {
    /// Read the bundled data of a model. It is an error where they are not valid.
    pub(crate) fn of(model: AirglowModel) -> Result<Self> {
        Ok(Self {
            continuum: load_builtin_standard()?,
            oxygen: match model {
                AirglowModel::ParanalPalaceV1 => None,
                AirglowModel::ParanalPalaceOxygenV1 => Some(Oxygen::bundled()?),
            },
        })
    }
}

/// What airglow depends on besides the place and the direction.
#[derive(Debug, Clone, Copy)]
pub(crate) struct AirglowMoment {
    /// UTC calendar label; see [`crate::time_range::civil_time`].
    pub(crate) civil: NaiveDateTime,
    pub(crate) solar_radio_flux: SolarFluxUnits,
    /// Whether the Sun is low enough; see [`super::temporal::is_airglow_night`].
    pub(crate) night: bool,
}

impl AirglowMoment {
    /// Whether there is airglow toward an altitude inside the limits of a model.
    pub(crate) fn outcome(&self, altitude: Degrees) -> AirglowEvaluationOutcome {
        if altitude <= Degrees::new(0.0) {
            AirglowEvaluationOutcome::zero(AirglowPhysicalZeroReason::TargetBelowHorizon)
        } else if !self.night {
            AirglowEvaluationOutcome::zero(AirglowPhysicalZeroReason::OutsideAstronomicalNight)
        } else {
            AirglowEvaluationOutcome::EVALUATED
        }
    }
}

#[derive(Debug, Clone)]
/// Empirical airglow continuum evaluator for an arbitrary Earth location.
///
/// Geographic support is independent of scientific calibration maturity. The
/// bundled continuum is Paranal-derived and is used as a generic/planning proxy
/// unless a future, explicit validated calibration path selects otherwise.
pub(crate) struct Airglow {
    location: Geodetic<ECEF>,
    emission: Arc<AirglowEmission>,
    air: Arc<AirColumn>,
    geometry: AirglowGeometryModel,
    scale: ScaleFactors,
    profile: Option<Arc<crate::site::AirglowCalibrationProfile>>,
}

/// The sky of one instant toward one zenith distance.
struct View {
    zenith: Degrees,
    /// Month and hour of the night in the climatology.
    cell: (u32, usize),
    solar_sfu: f64,
    /// Radiance at the ground for a vertical emission of 1 R nm⁻¹ at every nanometre.
    response: Samples,
}

impl Airglow {
    /// Airglow above a place, through its air.
    ///
    /// The air affects propagation only. It preserves the scientific profile and the
    /// calibration maturity.
    pub(crate) fn new(
        location: Geodetic<ECEF>,
        emission: Arc<AirglowEmission>,
        air: Arc<AirColumn>,
    ) -> Self {
        let geometry = AirglowGeometryModel::VanRhijn(VanRhijnConfig::from_continuum_height(
            emission.continuum.representative_emission_height_km(),
        ));
        Self {
            location,
            emission,
            air,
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

    /// Evaluate airglow at one altitude. [`AirglowMoment::outcome`] says why a zero is zero.
    pub fn compute(&self, now: AirglowMoment, altitude: Degrees) -> Result<AirglowOutputs> {
        let Some(view) = self.view(now, altitude, BAND)? else {
            return Ok(AirglowOutputs::zero());
        };
        let [mean, sigma] = self.emission.continuum.weights(view.cell, view.solar_sfu)?;
        let continuum = self.continuum_light(&view, mean)?.light();
        let [lines, line_sigma] = self.lines(&view, BAND)?;
        let sigma = self.continuum_light(&view, sigma)?.integrated() + line_sigma;
        // A calibration fits the scale of the continuum. It adds the error of the fit.
        let scale_error = self.profile.as_ref().map_or(0.0, |profile| {
            profile.variance().sqrt() / profile.scale().value()
        });
        let integrated = continuum.integrated + lines;
        let relative_uncertainty = sigma
            .value()
            .hypot(continuum.integrated.value() * scale_error)
            / integrated.value();
        Ok(AirglowOutputs {
            integrated,
            b_flux_s10: continuum.b_flux_s10,
            v_flux_s10: continuum.v_flux_s10,
            relative_uncertainty: Some(relative_uncertainty).filter(|value| value.is_finite()),
        })
    }

    /// The part of [`Self::compute`] between two wavelengths.
    pub(crate) fn compute_band(
        &self,
        now: AirglowMoment,
        altitude: Degrees,
        band: [Nanometers; 2],
    ) -> Result<BandPhotonRadiance> {
        let Some(view) = self.view(now, altitude, band)? else {
            return Ok(BandPhotonRadiance::new(0.0));
        };
        let [mean, _] = self.emission.continuum.weights(view.cell, view.solar_sfu)?;
        let [lines, _] = self.lines(&view, band)?;
        Ok(self.continuum_light(&view, mean)?.between(band) + lines)
    }

    /// What does not depend on the emission, where there is some.
    ///
    /// The inputs, and the limits of what was selected, are checked first: neither the day
    /// nor the ground hides an error.
    fn view(
        &self,
        now: AirglowMoment,
        altitude: Degrees,
        band: [Nanometers; 2],
    ) -> Result<Option<View>> {
        let solar_sfu = now.solar_radio_flux.value();
        if let Some(profile) = &self.profile {
            let band = band.map(|end| end.value());
            profile.validate_query(self.location, now.civil.date(), altitude, solar_sfu, band)?;
        }
        let zenith = self.validated_zenith(now, altitude)?;
        let geometry = self.geometry.geometry_factor(self.location, zenith)?;
        if now.outcome(altitude) != AirglowEvaluationOutcome::EVALUATED {
            return Ok(None);
        }
        let scale = RAYLEIGH * geometry.value() * self.scale.value();
        let transmission = self.air.depths.transmission(scattering_path(zenith));
        Ok(Some(View {
            zenith,
            cell: palace_climatology_coordinates(now.civil, self.location),
            solar_sfu,
            response: transmission.map(|transmission| scale * transmission),
        }))
    }

    fn validated_zenith(&self, now: AirglowMoment, altitude: Degrees) -> Result<Degrees> {
        if !altitude.is_finite() {
            return Err(NsbError::OutOfRange(
                "airglow target altitude must be finite".into(),
            ));
        }
        if !is_valid_solar_flux(now.solar_radio_flux) {
            return Err(NsbError::OutOfRange(
                "airglow solar radio flux (F10.7) must be finite and positive".into(),
            ));
        }
        if !self.scale.is_finite() || self.scale < ScaleFactors::new(0.0) {
            return Err(NsbError::OutOfRange(
                "airglow scale must be finite and non-negative".into(),
            ));
        }
        if self.emission.oxygen.is_some() {
            return validated_zenith_distance(altitude);
        }
        let zenith = Degrees::new(90.0) - altitude;
        Ok(zenith.clamp(Degrees::new(0.0), Degrees::new(90.0)))
    }

    fn continuum_light(&self, view: &View, weights: TemplateWeights) -> Result<PhotonSpectrum> {
        let emission = self.emission.continuum.emission(weights);
        PhotonSpectrum::new(
            "the airglow continuum",
            std::array::from_fn(|i| emission[i] * view.response[i]),
        )
    }

    /// Mean and sigma of the oxygen lines, when the model has them.
    fn lines(&self, view: &View, band: [Nanometers; 2]) -> Result<[BandPhotonRadiance; 2]> {
        let Some(oxygen) = &self.emission.oxygen else {
            return Ok([BandPhotonRadiance::new(0.0); 2]);
        };
        let air = self.air.conditions;
        let lines = oxygen.integrate(view.cell, view.zenith, air, view.solar_sfu, band)?;
        Ok(lines.map(BandPhotonRadiance::new))
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::super::temporal::is_airglow_night;
    use super::*;
    use crate::components::sun::SunPosition;
    use crate::evaluator::Orientation;
    use crate::site::{AtmosphericConditions, SiteProfileConfig};
    use crate::time_range::civil_time;
    use tempoch::{Time, JD, TT, UTC};

    pub(crate) fn is_night_at(time: Time<UTC>, location: Geodetic<ECEF>) -> bool {
        let jd = time.to::<TT>().to::<JD>();
        is_airglow_night(SunPosition::at(jd).seen_from(&Orientation::at(location, jd)))
    }

    impl Airglow {
        /// Airglow at an altitude, with the Sun of that instant.
        pub(crate) fn at_altitude(
            &self,
            time: Time<UTC>,
            altitude: Degrees,
            solar_radio_flux: SolarFluxUnits,
        ) -> Result<AirglowOutputs> {
            let now = AirglowMoment {
                civil: civil_time(time)?,
                solar_radio_flux,
                night: is_night_at(time, self.location),
            };
            self.compute(now, altitude)
        }

        pub(crate) fn with_atmosphere(mut self, atmosphere: AtmosphericConditions) -> Self {
            self.air = AirColumn::shared(atmosphere).unwrap();
            self
        }
    }

    pub(crate) fn standard_clear_sky(location: Geodetic<ECEF>) -> Result<Airglow> {
        Ok(with_continuum(location, load_builtin_standard()?))
    }

    pub(crate) fn for_site_profile(
        location: Geodetic<ECEF>,
        site_profile: &SiteProfileConfig,
    ) -> Result<Airglow> {
        let profile = site_profile.resolve(location);
        Ok(standard_clear_sky(location)?
            .with_atmosphere(profile.atmosphere)
            .with_scale(profile.airglow.scale))
    }

    pub(crate) fn with_continuum(location: Geodetic<ECEF>, continuum: AirglowContinuum) -> Airglow {
        let oxygen = None;
        with_emission(location, AirglowEmission { continuum, oxygen })
    }

    pub(crate) fn with_emission(location: Geodetic<ECEF>, emission: AirglowEmission) -> Airglow {
        let air = AirColumn::shared(AtmosphericConditions::generic_clear_sky(location)).unwrap();
        Airglow::new(location, Arc::new(emission), air)
    }

    pub(crate) fn geometry(model: &Airglow) -> &AirglowGeometryModel {
        &model.geometry
    }
}
