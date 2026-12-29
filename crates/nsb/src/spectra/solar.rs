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

use super::{wavelength, Samples};
use crate::error::{NsbError, Result};
use crate::units::length::Nanometer;
use crate::units::radiometry::spectral_radiance_to_photon_radiance_ns_nm;
use crate::units::{PerSteradian, SolarSpectralIrradiance, SolarSpectralIrradianceUnit};
use siderust::optica::grid::OutOfRange;
use siderust::optica::spectrum::{loaders::ascii::two_column, Interpolation};
use std::sync::OnceLock;

const RAW: &str = include_str!("../../data/solar_spectrum.dat");

/// Irradiance at every nanometre of the band, in W m⁻² nm⁻¹.
pub(crate) fn irradiance() -> &'static Samples {
    static SUN: OnceLock<Samples> = OnceLock::new();
    SUN.get_or_init(|| parse(RAW).expect("bundled solar spectrum"))
}

/// The same light in photons cm⁻² ns⁻¹ nm⁻¹.
///
/// Times the fraction scattered per steradian, it is a photon radiance.
pub(crate) fn photons() -> &'static Samples {
    static PHOTONS: OnceLock<Samples> = OnceLock::new();
    PHOTONS.get_or_init(|| {
        std::array::from_fn(|i| {
            let radiance = SolarSpectralIrradiance::new(irradiance()[i]) * PerSteradian::new(1.0);
            spectral_radiance_to_photon_radiance_ns_nm(radiance, wavelength(i)).value()
        })
    })
}

fn parse(raw: &str) -> Result<Samples> {
    let error = |message: String| NsbError::DataParse {
        file: "solar_spectrum.dat",
        message,
    };
    let table = two_column::<Nanometer, SolarSpectralIrradianceUnit>(
        raw,
        1.0,
        1.0,
        Interpolation::Linear,
        OutOfRange::ClampToEndpoints,
        None,
    )
    .map_err(|e| error(e.to_string()))?;
    let mut rows = table.xs_raw().iter().enumerate();
    match table.ys_raw().try_into() {
        Ok(samples) if rows.all(|(i, &x)| x == wavelength(i).value()) => Ok(samples),
        _ => Err(error(
            "needs one row for every nanometre of the band".into(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solar_spectrum_needs_every_nanometre_of_the_band() {
        let rows = |from: usize| {
            let row = |w| format!("{w},{}\n", 0.001 * w as f64);
            (from..from + 351).map(row).collect::<String>()
        };
        assert_eq!(parse(&rows(300)).unwrap()[350], 0.65);
        for bad in [
            rows(301),
            rows(300).replacen("300,", "300.5,", 1),
            rows(300) + "651,1\n",
        ] {
            assert!(matches!(parse(&bad), Err(NsbError::DataParse { .. })));
        }
    }

    #[test]
    fn photons_carry_the_irradiance() {
        for i in [0, 145, 350] {
            // h c in J m, for photons per m² and s.
            let energy = 6.626_070_15e-34 * 299_792_458.0 / (wavelength(i).value() * 1.0e-9);
            let expected = irradiance()[i] / energy * 1.0e-13;
            assert!((photons()[i] / expected - 1.0).abs() < 1.0e-13);
        }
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
