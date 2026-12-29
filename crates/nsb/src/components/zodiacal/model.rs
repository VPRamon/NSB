// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
use crate::error::Result;
use crate::evaluator::Target;
use crate::site::{AtmosphericConditions, SiteProfileConfig};
use crate::spectra::solar;
use crate::units::length::Nanometer;
use crate::units::SolarSpectralIrradianceUnit;
use siderust::coordinates::centers::Geodetic;
use siderust::coordinates::frames::ECEF;
use siderust::optica::spectrum::SampledSpectrum;
use tempoch::{Time, UTC};

use super::extinction::ZodiacalExtinction;
use super::geometry;
use super::output::ZodiacalOutputs;
use super::spectrum as zl_spectrum;

/// Supported Zodiacal-light scientific source models.
///
/// This selects the celestial source parameterization independently from
/// atmospheric propagation. Additional independently validated models may be
/// added in future releases; downstream matches should include a wildcard arm.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ZodiacalModel {
    /// Leinert et al. (1998) empirical directional brightness model.
    Leinert1998,
}

impl ZodiacalModel {
    /// Stable machine-readable scientific model identity.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Leinert1998 => "leinert-1998",
        }
    }
}

#[derive(Debug, Clone)]
pub(super) enum ZodiacalBrightnessModel {
    Leinert1998,
}

#[derive(Debug, Clone)]
pub(crate) struct ZodiacalLight {
    brightness_model: ZodiacalBrightnessModel,
    solar_spectrum: SampledSpectrum<Nanometer, SolarSpectralIrradianceUnit>,
    extinction: ZodiacalExtinction,
    site: SiteProfileConfig,
}

impl ZodiacalLight {
    pub(crate) fn leinert1998(site: SiteProfileConfig) -> Result<Self> {
        Ok(Self {
            brightness_model: ZodiacalBrightnessModel::Leinert1998,
            solar_spectrum: solar::load()?,
            extinction: ZodiacalExtinction::Noll2012Approx,
            site,
        })
    }

    pub(crate) fn with_extinction(mut self, extinction: ZodiacalExtinction) -> Self {
        self.extinction = extinction;
        self
    }

    pub(crate) fn compute(
        &self,
        time: Time<UTC>,
        location: Geodetic<ECEF>,
        target: Target,
    ) -> Result<ZodiacalOutputs> {
        self.compute_observed(time, location, target)
    }

    pub(crate) fn compute_observed(
        &self,
        time: Time<UTC>,
        location: Geodetic<ECEF>,
        target: Target,
    ) -> Result<ZodiacalOutputs> {
        let geom = geometry::compute_observed(time, location, target)?;
        self.evaluate_observed(&geom, location)
    }

    pub(crate) fn compute_band(
        &self,
        time: Time<UTC>,
        location: Geodetic<ECEF>,
        target: Target,
        lower: crate::units::length::Nanometers,
        upper: crate::units::length::Nanometers,
    ) -> Result<crate::units::radiometry::PhotonsPerSquareCentimeterNanosecondSteradian> {
        let geom = geometry::compute_observed(time, location, target)?;
        if is_below_horizon(&geom) {
            return Ok(
                crate::units::radiometry::PhotonsPerSquareCentimeterNanosecondSteradian::new(0.0),
            );
        }
        zl_spectrum::compute_band(
            &geom,
            &self.solar_spectrum,
            self.extinction,
            self.site.atmosphere_at(location),
            lower,
            upper,
        )
    }

    pub(crate) fn compute_with_sun(
        &self,
        time: Time<UTC>,
        location: Geodetic<ECEF>,
        target: Target,
        sun: geometry::SunPosition,
    ) -> Result<ZodiacalOutputs> {
        let geom = geometry::compute_observed_with_sun(time, location, target, sun)?;
        self.evaluate_observed(&geom, location)
    }

    fn evaluate_observed(
        &self,
        geom: &geometry::ZodiacalGeometry,
        location: Geodetic<ECEF>,
    ) -> Result<ZodiacalOutputs> {
        if is_below_horizon(geom) {
            return Ok(zero_outputs());
        }
        self.evaluate_geometry(geom, self.extinction, self.site.atmosphere_at(location))
    }

    fn evaluate_geometry(
        &self,
        geom: &geometry::ZodiacalGeometry,
        extinction: ZodiacalExtinction,
        atmosphere: AtmosphericConditions,
    ) -> Result<ZodiacalOutputs> {
        match &self.brightness_model {
            ZodiacalBrightnessModel::Leinert1998 => {
                zl_spectrum::compute_outputs(geom, &self.solar_spectrum, extinction, atmosphere)
            }
        }
    }
}

fn is_below_horizon(geom: &geometry::ZodiacalGeometry) -> bool {
    geom.zenith
        .map(|zenith| (crate::units::angular::Degrees::new(90.0) - zenith).value() <= 0.0)
        .unwrap_or(false)
}

fn zero_outputs() -> ZodiacalOutputs {
    use crate::units::radiometry::{
        PhotonsPerSquareCentimeterNanosecondSteradian as BandPhotonRadiance, S10s as S10,
    };
    ZodiacalOutputs {
        integrated: BandPhotonRadiance::new(0.0),
        b_flux_s10: S10::new(0.0),
        v_flux_s10: S10::new(0.0),
    }
}

#[cfg(test)]
pub(super) mod test_support {
    use super::*;

    pub(in crate::components::zodiacal) fn compute_exoatmospheric(
        model: &ZodiacalLight,
        time: Time<UTC>,
        target: Target,
    ) -> Result<ZodiacalOutputs> {
        let geom = geometry::test_support::compute_exoatmospheric(time, target)?;
        model.evaluate_geometry(
            &geom,
            ZodiacalExtinction::None,
            AtmosphericConditions::paranal_average(),
        )
    }
}
