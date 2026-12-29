// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Measured spectrum of the Sun at 1 au, outside the atmosphere.
//!
//! Zodiacal light and moonlight are scattered sunlight and take their spectrum from
//! it. Starlight uses its shape inside each of its bands.
//!
//! `data/solar_spectrum.dat` holds the CALSPEC solar reference spectrum in steps of
//! 1 nm, as `wavelength_nm, irradiance_W_m2_nm`. Its header names the source and its
//! licence. Wavelengths are in vacuum.
//!
//! Reference: Colina, Bohlin & Castelli (1996), AJ 112, 307.

use crate::error::{NsbError, Result};
use crate::units::length::Nanometer;
use crate::units::SolarSpectralIrradianceUnit;
use siderust::optica::data::Provenance;
use siderust::optica::grid::OutOfRange;
use siderust::optica::spectrum::{loaders::ascii::two_column, Interpolation, SampledSpectrum};

const RAW: &str = include_str!("../../data/solar_spectrum.dat");

pub(crate) type SolarSpectrum = SampledSpectrum<Nanometer, SolarSpectralIrradianceUnit>;

/// Returns the solar reference spectrum as
/// `(wavelength [nm], irradiance [W m⁻² nm⁻¹])`.
pub(crate) fn load() -> Result<SolarSpectrum> {
    two_column::<Nanometer, SolarSpectralIrradianceUnit>(
        RAW,
        1.0,
        1.0,
        Interpolation::Linear,
        OutOfRange::ClampToEndpoints,
        Some(Provenance::bundled_file("NSB/data/solar_spectrum.dat")),
    )
    .map_err(|e| NsbError::DataParse {
        file: "solar_spectrum.dat",
        message: e.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solar_spectrum_loader_loads_nonempty() {
        let s = load().expect("load solar reference spectrum");
        assert!(!s.is_empty());
        assert!(s.xs_raw()[0] > 0.0);
    }

    #[test]
    fn solar_spectrum_checksum_matches() {
        use siderust::checksum::{sha256, to_hex};
        assert_eq!(
            to_hex(&sha256(RAW.as_bytes())),
            "eb1ee7f316e928bef1532876d240ba5eeb31edcb7bd468ecf91d27fcdd4a4b80",
        );
    }
}
