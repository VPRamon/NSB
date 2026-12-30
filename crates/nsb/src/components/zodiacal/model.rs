// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
use crate::components::sun::SunPosition;
use crate::error::Result;
use crate::evaluator::Sight;
use crate::site::air_column::AirColumn;
use crate::spectra::PhotonSpectrum;
use crate::units::angular::Degrees;

use super::extinction::ZodiacalExtinction;
use super::geometry::{self, ZodiacalGeometry};
use super::leinert::Leinert1998Grid;
use super::spectrum;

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

/// Zodiacal light of a source model through an atmospheric treatment.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ZodiacalLight {
    pub(crate) model: ZodiacalModel,
    pub(crate) extinction: ZodiacalExtinction,
}

impl ZodiacalLight {
    /// Light that reaches the observer from a direction. Below the horizon there is none.
    pub(crate) fn spectrum(
        self,
        sight: Sight,
        sun: SunPosition,
        air: &AirColumn,
    ) -> Result<PhotonSpectrum> {
        let geometry = geometry::compute_observed(sight, sun)?;
        if geometry.zenith >= Some(Degrees::new(90.0)) {
            return Ok(PhotonSpectrum::DARK);
        }
        self.spectrum_of(&geometry, air)
    }

    pub(super) fn spectrum_of(
        self,
        geometry: &ZodiacalGeometry,
        air: &AirColumn,
    ) -> Result<PhotonSpectrum> {
        let brightness = match self.model {
            ZodiacalModel::Leinert1998 => Leinert1998Grid::brightness(
                geometry.beta,
                geometry.delta_lambda,
                geometry.sun_distance,
            )?,
        };
        spectrum::at_ground(geometry, brightness, self.extinction, air)
    }
}
