// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
pub use crate::units::SolarFluxUnits;

/// 1 R = 10¹⁰ / (4π) photons m⁻² s⁻¹ sr⁻¹, in photons cm⁻² ns⁻¹ sr⁻¹.
pub(crate) const RAYLEIGH: f64 = 1.0e-3 / (4.0 * std::f64::consts::PI);

pub(crate) fn is_valid_solar_flux(flux: SolarFluxUnits) -> bool {
    flux.is_finite() && flux > SolarFluxUnits::new(0.0)
}
