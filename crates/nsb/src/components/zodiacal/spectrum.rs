// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Zodiacal-light spectral computation.
//!
//! The spectrum at the ground is the product of:
//!
//! 1. The S10 brightness at 500 nm (from the Leinert grid, scaled to the distance
//!    between the Earth and the Sun, or a custom source).
//! 2. The solar spectrum: one S10 is a fixed fraction of it at every wavelength.
//! 3. A wavelength-dependent reddening factor (Leinert et al. 1998, Eq. 22), which is
//!    one at 500 nm.
//! 4. The transmission of an atmospheric extinction strategy.

use super::extinction::ZodiacalExtinction;
use super::geometry::ZodiacalGeometry;
use super::reddening::Reddening;
use crate::error::{NsbError, Result};
use crate::site::air_column::AirColumn;
use crate::spectra::{solar, PhotonSpectrum};
use crate::units::angular::Degrees;
use crate::units::radiometry::S10s as S10;
use crate::units::{PerSteradian, S10_TO_W_M2_SR_NM};

/// Radiance of one S10 as a fraction of the solar irradiance at the same wavelength.
///
/// One S10 is a star of magnitude 10 and solar colour per square degree:
/// `6.61e-12 F☉(λ) sr⁻¹` (Leinert et al. 1998, Sect. 2).
const S10_PER_SOLAR_IRRADIANCE: PerSteradian = PerSteradian::new(6.61e-12);

/// Zodiacal light at the ground, for a brightness at 500 nm above the atmosphere.
pub(super) fn at_ground(
    geom: &ZodiacalGeometry,
    s10_500: S10,
    extinction: ZodiacalExtinction,
    air: &AirColumn,
) -> Result<PhotonSpectrum> {
    if !s10_500.is_finite() || s10_500.value() < 0.0 {
        return Err(NsbError::OutOfRange(format!(
            "zodiacal 500 nm S10 brightness must be finite and non-negative, got {}",
            s10_500.value()
        )));
    }
    let zenith = geom.zenith.unwrap_or(Degrees::new(0.0));
    let transmission = extinction.transmission(S10_TO_W_M2_SR_NM * s10_500.value(), zenith, air)?;
    let reddening = Reddening::towards(geom.beta, geom.delta_lambda).in_band();
    let sunlight = (S10_PER_SOLAR_IRRADIANCE * s10_500.value()).value();
    let sun = solar::photons();
    PhotonSpectrum::new(
        "zodiacal light",
        std::array::from_fn(|i| sunlight * sun[i] * reddening[i] * transmission[i]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::site::AtmosphericConditions;
    use crate::units::angular::Radians;
    use crate::units::length::Nanometers;
    use crate::units::radiometry::spectral_radiance_to_photon_radiance_ns_nm;
    use crate::units::{Quantity, WattPerSquareMeterSteradianMicrometer};

    /// Leinert et al. (1998), Table 19: zodiacal light at 90° from the Sun in the
    /// ecliptic, where it is 202 S10 at 500 nm. The table prints two digits and used an
    /// earlier measurement of the Sun.
    #[test]
    fn published_radiance_at_ninety_degrees_is_reproduced() {
        let geometry = ZodiacalGeometry {
            beta: Radians::new(0.0),
            delta_lambda: Radians::new(std::f64::consts::FRAC_PI_2),
            sun_distance: siderust::qtty::AstronomicalUnits::new(1.0),
            zenith: None,
        };
        let air = AirColumn::shared(AtmosphericConditions::paranal_average()).unwrap();
        let spectrum =
            at_ground(&geometry, S10::new(202.0), ZodiacalExtinction::None, &air).unwrap();
        for (wavelength, published) in [(300, 5.3e-7), (400, 2.2e-6), (500, 2.6e-6)] {
            let published = Quantity::<WattPerSquareMeterSteradianMicrometer>::new(published);
            let expected = spectral_radiance_to_photon_radiance_ns_nm(
                published.to(),
                Nanometers::new(f64::from(wavelength)),
            );
            let ratio = spectrum.at(wavelength as usize - 300) / expected;
            assert!((0.95..1.0).contains(&ratio), "{wavelength}: {ratio}");
        }
    }
}
