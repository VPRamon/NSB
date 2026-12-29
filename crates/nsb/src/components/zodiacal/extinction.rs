// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Atmospheric extinction strategy for zodiacal-light propagation.
//!
//! Zodiacal light originates above the atmosphere. Before reaching a
//! ground-based telescope it is attenuated by Rayleigh scattering and
//! aerosol (Mie) extinction. This module defines the [`ZodiacalExtinction`]
//! strategy enum and the default `Noll2012Approx` approximation.
//!
//! # Direct transmission: `DirectRayleighMie`
//!
//! The line of sight loses the light that the air and the aerosol scatter, with the
//! atmosphere of the site profile
//! ([`TransportModel::direct_rayleigh_mie`](crate::transport::TransportModel::direct_rayleigh_mie)).
//! The sky around the view also scatters light into it. That part is not added, so the
//! result is too low.
//!
//! # Default model: `Noll2012Approx`
//!
//! The default approximation follows Noll et al. (2012), using piecewise-linear
//! fits to the extinction coefficients as a function of the base-10 logarithm
//! of the 500 nm zodiacal surface brightness in units of
//! 10⁻⁸ W m⁻² sr⁻¹ µm⁻¹ (Noll Eqs. 19–20). The resulting transmission is
//!
//! ```text
//! T(λ, z) = exp(−τ_eff)
//! ```
//!
//! where `τ_eff = (f_ext_R τ_R(λ) + f_ext_M τ_M(λ)) · X(z)` and `X(z)` is the
//! airmass at zenith distance `z` computed with the Young (1994) formula.
//!
//! **Limitations.** The approximation is not site-calibrated. It uses a
//! fixed Paranal-like molecular column (744 hPa local pressure) and the
//! Noll Eq. 4 aerosol law. The brightness factors always use the source at
//! 500 nm, independently of the wavelength being transported. Negative
//! effective factors represent net in-scattering and may give T > 1.
//! Fits primarily cover night (solar zenith >=108°), target zenith <=50°
//! (up to 70° for high brightness); other geometries are extrapolations.
//!
//! No option includes the absorption by ozone.
//!
//! # Advanced extensibility
//!
//! The enum is non-exhaustive so additional propagation strategies that preserve
//! the selector's current public traits can be added compatibly. The site profile
//! owns the atmosphere; a variant only says how to use it.
//!
//! # Reference
//! Noll et al. (2012), *A&A* 543, A92.

use crate::error::Result;
use crate::site::air_column::{AirColumn, VerticalDepths};
use crate::site::AtmosphericConditions;
use crate::spectra::{Samples, SAMPLES};
use crate::transport::DirectPathGeometry;
use crate::units::angular::{Degrees, Radian};
use crate::units::dimensionless::OpticalDepths;
use crate::units::radiometry::{S10s, WattsPerSquareMeterSteradianNanometer};
use crate::units::{Quantity, WattPerSquareMeterSteradianMicrometer, S10_TO_W_M2_SR_UM};
use siderust::atmosphere::{airmass, Young1994};
use siderust::qtty::Nanometers;
use std::sync::OnceLock;

/// Atmospheric extinction strategy for zodiacal-light propagation.
///
/// Additional site-calibrated strategies may be added; match with a wildcard.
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum ZodiacalExtinction {
    /// No atmospheric attenuation in ground-observer evaluation.
    ///
    /// Horizon visibility still applies; this does not switch evaluation to an
    /// exoatmospheric geometry mode. Use this when attenuation is handled externally.
    None,

    /// Noll et al. (2012) piecewise-linear Rayleigh + Mie approximation.
    ///
    /// This is the default generic approximation and is not calibrated to any
    /// specific observing site or atmospheric profile.
    #[default]
    Noll2012Approx,

    /// Direct transmission through the air and the aerosol of the site profile.
    ///
    /// The light scattered into the view is not added, so the result is too low.
    /// A site profile is not a calibration of the zodiacal light.
    DirectRayleighMie,
}

impl ZodiacalExtinction {
    /// Stable machine-readable identifier.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Noll2012Approx => "noll-2012-approximation",
            Self::DirectRayleighMie => "direct-rayleigh-mie",
        }
    }

    /// Transmission of a source with radiance `reference_500` at 500 nm.
    pub(crate) fn transmission(
        self,
        reference_500: WattsPerSquareMeterSteradianNanometer,
        zenith: Degrees,
        air: &AirColumn,
    ) -> Result<Samples> {
        let airmass = || airmass::<Young1994>(zenith.to::<Radian>()).value();
        Ok(match self {
            Self::None => [1.0; SAMPLES],
            Self::Noll2012Approx => {
                let path = noll_factors(reference_500).map(|factor| factor * airmass());
                noll_depths().transmission(path)
            }
            Self::DirectRayleighMie => {
                DirectPathGeometry::new(zenith)?;
                air.depths.transmission([airmass(); 2])
            }
        })
    }
}

/// Radiance unit of the Noll et al. (2012) brightness fits.
const NOLL_BRIGHTNESS_UNIT: Quantity<WattPerSquareMeterSteradianMicrometer> = Quantity::new(1.0e-8);

/// Brightest source on the faint branch of the Rayleigh fit, in dex of
/// `NOLL_BRIGHTNESS_UNIT`.
const NOLL_RAYLEIGH_BRANCH_DEX: f64 = 2.244;

/// Brightest source on the faint branch of the Mie fit.
const NOLL_MIE_BRANCH_DEX: f64 = 2.255;

/// Source brightness at 500 nm where each Noll fit changes branch: Rayleigh,
/// then Mie.
///
/// The published branches do not meet, so the transmission jumps there.
/// Searches in time must cut at these values.
pub(crate) fn noll_branch_limits() -> [S10s; 2] {
    [NOLL_RAYLEIGH_BRANCH_DEX, NOLL_MIE_BRANCH_DEX]
        .map(|dex| S10s::new(NOLL_BRIGHTNESS_UNIT * 10.0_f64.powf(dex) / S10_TO_W_M2_SR_UM))
}

/// Effective extinction factors of the molecules and of the aerosol.
fn noll_factors(reference_500: WattsPerSquareMeterSteradianNanometer) -> [f64; 2] {
    // A caller-defined absent source stays zero. The logarithmic empirical
    // fit is undefined at zero; use a neutral multiplier for that boundary.
    if reference_500.value() == 0.0 {
        return [0.0; 2];
    }
    // Same-unit division cancels radiance before taking the logarithm.
    let normalized_brightness =
        reference_500.to::<WattPerSquareMeterSteradianMicrometer>() / NOLL_BRIGHTNESS_UNIT;
    let dex = normalized_brightness.log10();
    let fext_r = if dex <= NOLL_RAYLEIGH_BRANCH_DEX {
        1.407 * dex - 2.692
    } else {
        0.527 * dex - 0.715
    };
    let fext_m = if dex <= NOLL_MIE_BRANCH_DEX {
        1.309 * dex - 2.598
    } else {
        0.468 * dex - 0.702
    };
    [fext_r, fext_m]
}

/// The atmosphere of the Noll fits: molecules at 744 hPa and the aerosol law of Eq. 4.
fn noll_depths() -> &'static VerticalDepths {
    static DEPTHS: OnceLock<VerticalDepths> = OnceLock::new();
    DEPTHS.get_or_init(|| {
        let paranal = AtmosphericConditions::paranal_average();
        VerticalDepths::new(|wavelength| {
            let [molecules, _] = paranal.vertical_depths(wavelength);
            let magnitudes_per_airmass = if wavelength < Nanometers::new(400.0) {
                0.05
            } else {
                0.013 * (wavelength / Nanometers::new(1000.0)).powf(-1.38)
            };
            // Noll Eq. 1: positive optical depth τ = 0.4 ln(10) k.
            let aerosol = 0.4 * std::f64::consts::LN_10 * magnitudes_per_airmass;
            [molecules, OpticalDepths::new(aerosol)]
        })
        .expect("the depths of the Noll atmosphere are positive")
    })
}
