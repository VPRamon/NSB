// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Night-sky background seen by a telescope camera.
//!
//! `nsb` predicts how bright the sky is. This crate turns that radiance into
//! the rate of photons that each pixel of a camera receives and detects:
//!
//! ```text
//! rate(pixel) = ∫ dΩ A(pixel, direction) ∫ dλ ε(λ) L(λ, direction)
//! ```
//!
//! - `L` is the spectral radiance at the ground, from
//!   [`nsb::NsbEvaluator::integrate_band_components`].
//! - `A` is the effective area of the pixel towards each direction, from an
//!   [`Optics`] implementation. [`IdealOptics`] is a perfect telescope.
//! - `ε` is the efficiency of the whole chain, given by a [`Bandpass`].
//!
//! # Scope of this version
//!
//! The four components of `nsb` are supported. The star map has no colour, so
//! starlight is an error until the sky model accepts an assumed one with
//! [`nsb::NsbModelConfig::with_starlight_spectrum`]. The map also spreads each
//! star over about half a degree, so pixels near a bright star are not realistic.
//!
//! The crate has numerical tests only. No real telescope is included and the
//! results have not been compared with camera data.
//!
//! # Example
//!
//! ```
//! use nsb::units::{area::SquareMeters, length::{Meters, Nanometers}};
//! use nsb::{HorizontalTarget, NsbEvaluator, NsbModelConfig, PointQuery, StarlightSpectrum, DEG};
//! use nsb_instrument::{Bandpass, Camera, IdealOptics, InstrumentEvaluator};
//!
//! let camera = Camera::hexagonal(Meters::new(28.0), 1, Meters::new(0.05))?;
//! let optics = IdealOptics::new(SquareMeters::new(370.0))?;
//! let bandpass = Bandpass::new([(300.0, 0.05), (400.0, 0.3), (550.0, 0.1), (650.0, 0.0)]
//!     .map(|(wavelength, efficiency)| (Nanometers::new(wavelength), efficiency)))?;
//! let config =
//!     NsbModelConfig::generic_clear_sky().with_starlight_spectrum(StarlightSpectrum::SolarShape);
//! let sky = NsbEvaluator::with_config(config)?;
//! let instrument = InstrumentEvaluator::new(sky, camera, optics, bandpass)?;
//!
//! let time = tempoch::Time::<tempoch::UTC>::from_chrono("2023-09-15T05:00:00Z".parse()?);
//! let site = siderust::catalogs::observatories::EL_PARANAL.geodetic();
//! let query = PointQuery::new(site, time, HorizontalTarget::new(70.0 * DEG, 180.0 * DEG));
//! let signal = instrument.evaluate(&query)?;
//! assert_eq!(signal.pixels.len(), 7);
//! assert!(signal.pixels[0].detected < signal.pixels[0].incident);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod bandpass;
mod camera;
mod evaluator;
mod field;
mod optics;

pub use bandpass::{Bandpass, ClippedBandpass};
pub use camera::{Camera, Pixel, PixelShape};
pub use evaluator::{CameraSignal, InstrumentEvaluator, PixelComponent, PixelSignal, Sampling};
pub use optics::{IdealOptics, Optics, Ray};

/// Errors of the instrument layer.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum InstrumentError {
    /// A camera, optics, bandpass or sampling value is not usable.
    #[error("invalid instrument: {0}")]
    Invalid(String),
    /// The field of view reaches the horizon, where the sky model stops.
    #[error("the field of view reaches the horizon (lowest altitude {0:.2}°)")]
    BelowHorizon(f64),
    /// The sky model rejected the query, for example an unsupported component.
    #[error(transparent)]
    Sky(#[from] nsb::NsbError),
}

/// Result of the instrument layer.
pub type Result<T> = std::result::Result<T, InstrumentError>;

fn invalid<T>(message: impl Into<String>) -> Result<T> {
    Err(InstrumentError::Invalid(message.into()))
}

/// Sky direction at a tangent-plane position from [`Camera::outline`].
/// Uses the same horizontal basis and projection as the signal evaluator.
pub fn sky_direction(axis: nsb::HorizontalTarget, position: [f64; 2]) -> nsb::HorizontalTarget {
    let pointing = [axis.alt(), axis.az()].map(|angle| angle.value().to_radians());
    let [alt, az] = field::horizontal(pointing, position);
    nsb::HorizontalTarget::new(alt.to_degrees() * nsb::DEG, az.to_degrees() * nsb::DEG)
}
