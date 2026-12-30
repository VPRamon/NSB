// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Spectra shared by the components.
//!
//! - [`solar`]: the light of the Sun, for zodiacal light, moonlight and starlight.
//! - [`PhotonSpectrum`]: the light of a component at every nanometre of the band.
//!
//! Spectra, calibrations and grids of one component stay in its module.

mod samples;
pub(crate) mod solar;

pub(crate) use samples::{
    between, wavelength, BandLight, PhotonSpectrum, Samples, B, BAND, SAMPLES, V,
};
