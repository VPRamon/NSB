// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Twilight: sunlight scattered by the atmosphere while the Sun is below the horizon.
//!
//! Empirical model of the sky seen from the ground, for a Sun at least 11° below the
//! horizon:
//!
//! ```text
//! L(λ) = F(λ) ρ(λ) · 10^[a(λ) (h + 12°)] · (P / 743 hPa) · 10^[(X − 1)(b + c·max(cos φ, 0))]
//! ```
//!
//! - `F` is the spectrum of the Sun, and `ρ` the brightness of the zenith for each unit of
//!   it when the Sun is 12° below the horizon. It is the sky that Patat et al. (2006)
//!   measured at Paranal in U, B, V and R, without the dark sky of Patat (2003).
//! - `a` tells how fast it fades with the altitude `h` of the Sun, as Yoachim et al. (2016)
//!   fitted to the same measurements.
//! - `P` is the pressure of the site. Patat et al. (2006, Sect. 4) found twilight
//!   proportional to it between Paranal and a site at 600 m, with the Sun down to −11°.
//! - `X` is the airmass of the direction and `φ` its azimuth from the Sun. `b` and `c` come
//!   from the all-sky images of Yoachim et al. (2016). They drop `c` below 1.1 airmasses.
//!   Here it stays, so the sky has no step there, which would be of 8 % at most.
//!
//! `ρ` and `a` are interpolated between the four filters and constant beyond them. The
//! measurements include extinction and multiple scattering. Below 350 nm, where the model has
//! no ozone, it gives too much light: about a tenth of the total comes from there.
//!
//! References:
//! - Bessell, Castelli & Plez (1998), A&A 333, 231.
//! - Patat (2003), A&A 400, 1183.
//! - Patat, Ugolnikov & Postylyakov (2006), A&A 455, 385.
//! - Yoachim et al. (2016), Proc. SPIE 9910, 99101A.

use crate::components::airglow::ValidatedZenithDomain;
use crate::error::{NsbError, Result};
use crate::evaluator::HorizontalTarget;
use crate::spectra::{solar, wavelength, BandLight, PhotonSpectrum, Samples};
use crate::units::angular::Degrees;
use crate::units::dimensionless::Ratio;
use crate::units::length::{Nanometer, Nanometers};
use crate::units::radiometry::PhotonsPerSquareCentimeterNanosecondSteradian as BandPhotonRadiance;
use crate::units::solid_angle::{SquareArcseconds, Steradian};
use crate::units::PerSteradian;
use siderust::atmosphere::{airmass, Young1994};
use siderust::optica::grid::OutOfRange;
use siderust::optica::spectrum::{Interpolation, SampledSpectrum};
use siderust::qtty::{Hectopascals, Radian};
use std::f64::consts::LN_10;
use std::sync::LazyLock;

#[cfg(test)]
mod tests;

/// Relative error (1σ). The zenith of the model and of the images of Yoachim et al. (2016,
/// Table 3) differ by 0.26 to 0.29 mag in twilight. They give no value for other directions.
pub(crate) const RELATIVE_UNCERTAINTY: f64 = 0.3;

/// The model holds while the Sun is not higher than this.
pub(crate) const HIGHEST_SUN: Degrees = Degrees::new(-11.0);
/// How far from [`HIGHEST_SUN`] a search can put the edge of a night.
const SUN_ROUNDING: Degrees = Degrees::new(1.0e-4);
/// The model holds up to 2.5 airmasses. At this limit there are 2.44.
const ZENITH_DOMAIN: ValidatedZenithDomain =
    ValidatedZenithDomain::new(Degrees::new(0.0), Degrees::new(66.0));

/// Altitude of the Sun for the brightness of the zenith.
const REFERENCE_SUN: Degrees = Degrees::new(-12.0);
/// Pressure at Paranal (Patat et al. 2006, Sect. 4).
const PARANAL_PRESSURE: Hectopascals = Hectopascals::new(743.0);
/// Powers of ten per airmass, in every direction (Yoachim et al. 2016, Table 1).
const PER_AIRMASS: f64 = 0.30;
/// The same, towards the azimuth of the Sun.
const PER_AIRMASS_TO_SUN: f64 = 0.32;

/// The sky of the zenith of Paranal in one filter.
struct Filter {
    /// Effective wavelength (Bessell et al. 1998, Table A2).
    wavelength: Nanometers,
    /// Magnitude of the Sun (Bessell et al. 1998, Table A3). It is that of the spectrum of
    /// Colina et al. (1996), the one that NSB uses.
    sun: f64,
    /// Magnitude per square arcsecond with the Sun `90° + h` from the zenith:
    /// `t[0] + t[1] x + t[2] x²`, for `x = −h − 5°` (Patat et al. 2006, Table 1).
    twilight: [f64; 3],
    /// Magnitude per square arcsecond at night (Patat 2003, Table 4).
    dark: f64,
    /// Powers of ten per radian of altitude of the Sun (Yoachim et al. 2016, Table 4).
    decay: f64,
}

const FILTERS: [Filter; 4] = [
    Filter {
        wavelength: Nanometers::new(366.0),
        sun: -25.973,
        twilight: [11.78, 1.376, -0.039],
        dark: 22.28,
        decay: 22.37,
    },
    Filter {
        wavelength: Nanometers::new(438.0),
        sun: -26.101,
        twilight: [11.84, 1.411, -0.041],
        dark: 22.64,
        decay: 22.60,
    },
    Filter {
        wavelength: Nanometers::new(545.0),
        sun: -26.75,
        twilight: [11.84, 1.518, -0.057],
        dark: 21.61,
        decay: 22.31,
    },
    Filter {
        wavelength: Nanometers::new(641.0),
        sun: -27.120,
        twilight: [11.40, 1.567, -0.064],
        dark: 20.87,
        decay: 24.35,
    },
];

impl Filter {
    /// Radiance of the twilight alone for each unit of irradiance of the Sun, with the
    /// Sun at [`REFERENCE_SUN`].
    fn reflection(&self) -> PerSteradian {
        let x = -REFERENCE_SUN.value() - 5.0;
        let [constant, linear, quadratic] = self.twilight;
        let relative = |magnitude: f64| 10.0_f64.powf(-0.4 * (magnitude - self.sun));
        let sky = constant + x * (linear + x * quadratic);
        let per_square_arcsecond = relative(sky) - relative(self.dark);
        PerSteradian::new(
            per_square_arcsecond / SquareArcseconds::new(1.0).to::<Steradian>().value(),
        )
    }
}

/// The zenith of Paranal with the Sun at [`REFERENCE_SUN`].
struct Zenith {
    /// photons cm⁻² ns⁻¹ sr⁻¹ nm⁻¹
    radiance: Samples,
    /// Change of its natural logarithm per radian of altitude of the Sun.
    decay: Samples,
}

static PARANAL: LazyLock<Zenith> = LazyLock::new(|| {
    let between_filters = |value: fn(&Filter) -> f64| {
        let wavelengths = FILTERS.iter().map(|filter| filter.wavelength.value());
        let curve = SampledSpectrum::<Nanometer, Ratio>::from_raw(
            wavelengths.collect(),
            FILTERS.iter().map(value).collect(),
            Interpolation::Linear,
            OutOfRange::ClampToEndpoints,
            None,
        )
        .expect("the filters are in order of wavelength");
        move |sample| curve.interp_at(wavelength(sample)).value()
    };
    let log_reflection = between_filters(|filter| filter.reflection().value().ln());
    let decay = between_filters(|filter| filter.decay * LN_10);
    let sun = solar::photons();
    Zenith {
        radiance: std::array::from_fn(|i| sun[i] * log_reflection(i).exp()),
        decay: std::array::from_fn(decay),
    }
});

/// Twilight over one place at one instant.
pub(crate) struct TwilightSky {
    sun: HorizontalTarget,
    zenith: PhotonSpectrum,
}

impl TwilightSky {
    /// Twilight of a place with this pressure, where the Sun is in this direction.
    ///
    /// # Errors
    /// Fails when the Sun is too high for the model. The sky is not dark then.
    pub(crate) fn new(sun: HorizontalTarget, pressure: Hectopascals) -> Result<Self> {
        if sun.alt() > HIGHEST_SUN + SUN_ROUNDING {
            return Err(NsbError::OutOfRange(format!(
                "twilight needs the Sun at least {}° below the horizon, and its altitude is {:.3}°",
                -HIGHEST_SUN.value(),
                sun.alt().value()
            )));
        }
        let air = pressure / PARANAL_PRESSURE;
        let since_reference = (sun.alt() - REFERENCE_SUN).to::<Radian>().value();
        let Zenith { radiance, decay } = &*PARANAL;
        let zenith =
            std::array::from_fn(|i| radiance[i] * air * (decay[i] * since_reference).exp());
        Ok(Self {
            sun,
            zenith: PhotonSpectrum::new("twilight", zenith)?,
        })
    }

    /// Radiance of a direction for each unit of that of the zenith.
    ///
    /// # Errors
    /// Fails when the direction is too low for the model.
    fn relative(&self, direction: HorizontalTarget) -> Result<f64> {
        let zenith_distance = ZENITH_DOMAIN
            .admit(Degrees::new(90.0) - direction.alt())
            .ok_or_else(|| {
                NsbError::OutOfRange(format!(
                    "twilight needs a target at least {}° above the horizon, and its altitude is {:.3}°",
                    90.0 - ZENITH_DOMAIN.max.value(),
                    direction.alt().value()
                ))
            })?;
        let to_sun = (direction.az() - self.sun.az()).cos().max(0.0);
        let airmasses = airmass::<Young1994>(zenith_distance.to::<Radian>()).value() - 1.0;
        Ok(10.0_f64.powf(airmasses * (PER_AIRMASS + PER_AIRMASS_TO_SUN * to_sun)))
    }

    /// Radiance of a direction between two wavelengths.
    pub(crate) fn between(
        &self,
        direction: HorizontalTarget,
        band: [Nanometers; 2],
    ) -> Result<BandPhotonRadiance> {
        Ok(self.zenith.between(band) * self.relative(direction)?)
    }

    /// Light of a direction over the whole band.
    pub(crate) fn light(&self, direction: HorizontalTarget) -> Result<BandLight> {
        let (zenith, relative) = (self.zenith.light(), self.relative(direction)?);
        Ok(BandLight {
            integrated: zenith.integrated * relative,
            b_flux_s10: zenith.b_flux_s10 * relative,
            v_flux_s10: zenith.v_flux_s10 * relative,
        })
    }
}
