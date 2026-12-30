// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
use siderust::qtty;
use siderust::qtty::area::SquareMeter;
use siderust::qtty::length::Nanometer;
use siderust::qtty::power::Watt;
use siderust::qtty::{unit, Per, Quantity};

/// A generic multiplicative scale factor.
pub(crate) type ScaleFactors = siderust::qtty::dimensionless::Ratios;

/// Structural qtty unit for spectral solar irradiance, W m⁻² nm⁻¹.
///
/// This is deliberately expressed as qtty unit algebra rather than as an
/// unrelated placeholder unit, so dimensional correctness remains enforced by
/// the compiler without requiring a bespoke NSB unit marker.
pub(crate) type SolarSpectralIrradianceUnit = Per<Per<Watt, SquareMeter>, Nanometer>;

/// Spectral solar irradiance in W m⁻² nm⁻¹.
pub(crate) type SolarSpectralIrradiance = Quantity<SolarSpectralIrradianceUnit>;

/// Scattered radiance per unit of incident irradiance, in sr⁻¹.
///
/// Multiplying it by a [`SolarSpectralIrradiance`] gives a spectral radiance.
pub(crate) type PerSteradian =
    Quantity<Per<unit::WattPerSquareMeterSteradianNanometer, SolarSpectralIrradianceUnit>>;

/// Rayleigh, the unit of the brightness of airglow: 10¹⁰/4π photons m⁻² s⁻¹ sr⁻¹.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd, siderust::qtty::Unit)]
#[unit(
    crate = qtty,
    symbol = "R",
    dimension = siderust::qtty::radiometry::PhotonRadiance,
    ratio = 1.0e10 / (4.0 * std::f64::consts::PI)
)]
pub(crate) struct Rayleigh;

/// Photon radiance in rayleigh.
pub(crate) type Rayleighs = Quantity<Rayleigh>;

/// Spectral radiance unit: W m⁻² sr⁻¹ µm⁻¹.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd, siderust::qtty::Unit)]
#[unit(
    crate = qtty,
    symbol = "W·m⁻²·sr⁻¹·µm⁻¹",
    dimension = siderust::qtty::radiometry::SpectralRadiance,
    ratio = 1.0e6
)]
pub(crate) struct WattPerSquareMeterSteradianMicrometer;

/// Spectral radiance in W m⁻² sr⁻¹ µm⁻¹.
pub(crate) type WattsPerSquareMeterSteradianMicrometer =
    Quantity<WattPerSquareMeterSteradianMicrometer>;

/// Solar radio flux unit:
/// 1 SFU = 10⁻²² W m⁻² Hz⁻¹.
///
/// `qtty` currently has no spectral-flux-density dimension, so this is kept as
/// a dimensionless convention unit until the upstream dimensional catalogue can
/// represent W m⁻² Hz⁻¹.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd, siderust::qtty::Unit)]
#[unit(
    crate = qtty,
    symbol = "SFU",
    dimension = siderust::qtty::dimensionless::Dimensionless,
    ratio = 1.0
)]
pub struct SolarFluxUnit;

/// Solar radio flux in solar flux units.
pub type SolarFluxUnits = Quantity<SolarFluxUnit>;

/// Atmospheric extinction coefficient in magnitudes per airmass.
///
/// This is a dimensionless atmospheric convention. The name preserves the
/// domain meaning while allowing qtty-style construction and comparison.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd, siderust::qtty::Unit)]
#[unit(
    crate = qtty,
    symbol = "mag·airmass⁻¹",
    dimension = siderust::qtty::dimensionless::Dimensionless,
    ratio = 1.0
)]
pub(crate) struct MagnitudePerAirmass;

/// Atmospheric extinction coefficients in mag per airmass.
pub(crate) type MagnitudesPerAirmass = Quantity<MagnitudePerAirmass>;

/// Luminance convention used by Krisciunas & Schaefer: nanolamberts.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd, siderust::qtty::Unit)]
#[unit(
    crate = qtty,
    symbol = "nL",
    dimension = siderust::qtty::dimensionless::Dimensionless,
    ratio = 1.0
)]
pub(crate) struct Nanolambert;

/// Brightness in nanolamberts.
pub(crate) type Nanolamberts = Quantity<Nanolambert>;

/// Integrated photon flux over a pixel solid angle.
pub(crate) type PixelIntegratedPhotonFlux =
    Quantity<unit::Prod<unit::PhotonPerSquareCentimeterNanosecondSteradian, unit::Steradian>>;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::units::radiometry::PhotonsPerSquareCentimeterNanosecondSteradian;

    #[test]
    fn a_rayleigh_is_a_million_photons_from_the_whole_sphere() {
        // 1 R is 10⁶ photons cm⁻² s⁻¹ from a column that shines into 4π sr.
        let radiance: PhotonsPerSquareCentimeterNanosecondSteradian = Rayleighs::new(1.0).to();
        let sphere = 4.0 * std::f64::consts::PI;
        assert!((radiance.value() * sphere / 1.0e-3 - 1.0).abs() < 1.0e-14);
    }

    #[test]
    fn solar_spectral_irradiance_uses_qtty_dimension_algebra() {
        let irradiance = SolarSpectralIrradiance::new(2.5);
        assert_eq!(irradiance.value(), 2.5);
    }
}
