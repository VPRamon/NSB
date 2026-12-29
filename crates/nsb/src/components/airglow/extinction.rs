// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Noll et al. (2012) effective Rayleigh/Mie scattering for airglow.
//!
//! This stage models atmospheric scattering of emitted airglow along the
//! observer line of sight. It is distinct from the selected emitting-volume
//! geometry correction applied elsewhere in the airglow stack.
//!
//! # Model (Cerro Paranal Advanced Sky Model / Noll+2012 §4.1)
//!
//! Effective airglow airmass for zenith distance `z`:
//!
//! ```text
//! X_ag = (1 - 0.972 sin²(z))^(-1/2)
//! ```
//!
//! Scattering multipliers (with `x = log10(X_ag)`):
//!
//! ```text
//! f_R = 1.669 x - 0.146
//! f_M = 1.732 x - 0.318
//! ```
//!
//! Wavelength-dependent transmission uses the Rayleigh and Mie vertical optical
//! depths `τ_R(λ)` and `τ_M(λ)` of the [`AirColumn`](crate::site::air_column::AirColumn)
//! above the site:
//!
//! ```text
//! τ_eff(λ, z) = f_R(z) τ_R(λ) + f_M(z) τ_M(λ)
//! T_scatter(λ, z) = exp(-X_ag(z) τ_eff(λ, z))
//! ```
//!
//! `f_R` and `f_M` may be negative near zenith (net scattering into the line of
//! sight); they are not clamped.
//!
//! # Scientific validity domain
//!
//! Noll fitted the effective extinction factors primarily for zenith distances
//! `z ≲ 60°`. NSB evaluates the same parametric form at larger angles for
//! numerical stability, but results beyond that fitted range should be treated
//! as extrapolations with weaker upstream validation.
//!
//! Molecular atmospheric absorption from the full Cerro Paranal ASM/SkyCalc
//! pipeline is not reproduced here.
//!
//! # Reference
//!
//! Noll, S., et al. (2012). "An atmospheric radiation model for Cerro Paranal".
//! *A&A* 543, A92. §4.1; Eqs. (23)–(25).

use crate::units::angular::{Degrees, Radian};

/// Noll effective-extinction fit is calibrated primarily through this zenith angle.
pub(crate) const NOLL_AIRGLOW_SCATTERING_FIT_MAX_ZENITH_DEG: f64 = 60.0;

/// Coefficient in the Noll effective airglow airmass (Eq. 23).
const AIRGLOW_AIRMASS_SIN2_COEFF: f64 = 0.972;

/// Rayleigh scattering multiplier: slope and intercept (Eq. 24).
const F_RAYLEIGH_SLOPE: f64 = 1.669;
const F_RAYLEIGH_INTERCEPT: f64 = -0.146;

/// Mie scattering multiplier: slope and intercept (Eq. 25).
const F_MIE_SLOPE: f64 = 1.732;
#[allow(clippy::approx_constant)] // Noll Eq. (25) intercept, not 1/π
const F_MIE_INTERCEPT: f64 = -0.318;

/// Effective airglow airmass `X_ag` for zenith distance `z` (Noll Eq. 23).
pub(crate) fn effective_airglow_airmass(zenith: Degrees) -> f64 {
    let sin_z = zenith.to::<Radian>().value().sin();
    let denom = 1.0 - AIRGLOW_AIRMASS_SIN2_COEFF * sin_z * sin_z;
    if denom <= 0.0 {
        return f64::INFINITY;
    }
    denom.powf(-0.5)
}

/// Noll Rayleigh and Mie scattering multipliers for an effective airmass.
pub(crate) fn noll_scattering_factors(effective_airmass: f64) -> [f64; 2] {
    let log_x = effective_airmass.log10();
    [
        F_RAYLEIGH_SLOPE * log_x + F_RAYLEIGH_INTERCEPT,
        F_MIE_SLOPE * log_x + F_MIE_INTERCEPT,
    ]
}

/// Multiples of the molecular and the aerosol depth that airglow crosses.
///
/// `X_ag` is the length of the path in Noll Eqs. (18) and (25); `f_R` and `f_M` are
/// effective optical-depth coefficients, not a substitute for it.
pub(crate) fn scattering_path(zenith: Degrees) -> [f64; 2] {
    let effective_airmass = effective_airglow_airmass(zenith);
    noll_scattering_factors(effective_airmass).map(|factor| effective_airmass * factor)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::site::air_column::attenuation;
    use crate::site::atmosphere::rayleigh_optical_depth_local_pressure;
    use crate::site::AtmosphericConditions;

    /// Independent Bodhaine sea-level kernel used only for regression tests.
    pub(crate) fn bodhaine_rayleigh_tau_sea_level(wavelength_um: f64) -> f64 {
        let l2 = wavelength_um * wavelength_um;
        let inv_l2 = 1.0 / l2;
        0.0021520 * (1.0455996 - 341.29061 * inv_l2 - 0.90230850 * l2)
            / (1.0 + 0.0027059889 * inv_l2 - 85.968563 * l2)
    }

    /// Wavelength-dependent Noll effective airglow scattering transmission.
    fn transmission(wavelength: f64, zenith: Degrees, atmosphere: AtmosphericConditions) -> f64 {
        let depths = atmosphere.vertical_depths(Nanometers::new(wavelength));
        attenuation(depths, scattering_path(zenith))
    }
    use siderust::atmosphere::profile::AtmosphereProfile;
    use siderust::atmosphere::rayleigh_optical_depth_bodhaine99;
    use siderust::qtty::{Hectopascals, Kilometers, Nanometers};

    const SEA_LEVEL_PRESSURE_HPA: f64 = 1013.25;

    fn paranal_atmosphere() -> AtmosphericConditions {
        AtmosphericConditions::from_profile_without_altitude(AtmosphereProfile::EL_PARANAL)
    }

    #[test]
    fn effective_airglow_airmass_at_zenith_is_unity() {
        let x = effective_airglow_airmass(Degrees::new(0.0));
        assert!((x - 1.0).abs() < 1e-12, "X_ag at zenith: {x}");
    }

    #[test]
    fn scattering_factors_are_negative_near_zenith() {
        let [f_r, f_m] = noll_scattering_factors(1.0);
        assert!(f_r < 0.0, "f_R at zenith should be negative: {f_r}");
        assert!(f_m < 0.0, "f_M at zenith should be negative: {f_m}");
    }

    #[test]
    fn rayleigh_local_pressure_is_not_double_reduced_by_altitude() {
        let atmosphere = paranal_atmosphere();
        let wavelength = Nanometers::new(550.0);
        let local = rayleigh_optical_depth_local_pressure(wavelength, atmosphere).value();
        let tau_sea = bodhaine_rayleigh_tau_sea_level(0.550);
        let expected_local = atmosphere.surface_pressure.value() / SEA_LEVEL_PRESSURE_HPA * tau_sea;
        assert!(
            (local - expected_local).abs() < 1e-12,
            "local-pressure Rayleigh depth: got {local}, expected {expected_local}"
        );

        let double_reduced = rayleigh_optical_depth_bodhaine99(
            wavelength,
            atmosphere.surface_pressure,
            Kilometers::new(2.635),
            atmosphere.rayleigh_scale_height,
        )
        .value();
        assert!(
            (double_reduced - local * (-2.635_f64 / 8.0).exp()).abs() < 1e-12,
            "Siderust with site altitude should apply the extra exp(-h/H) factor"
        );
        assert!(
            local > double_reduced,
            "local pressure must not be reduced twice by altitude"
        );
    }

    #[test]
    fn transmission_is_wavelength_dependent_at_fixed_zenith() {
        let atmosphere = paranal_atmosphere();
        let zenith = Degrees::new(45.0);
        let blue = transmission(350.0, zenith, atmosphere);
        let red = transmission(600.0, zenith, atmosphere);
        assert!(blue.is_finite() && red.is_finite());
        assert!(
            blue < red,
            "Rayleigh-dominated shorter wavelengths should attenuate more: blue={blue}, red={red}"
        );
    }

    #[test]
    fn noll_transmission_matches_independent_paranal_reference_at_45_degrees() {
        let atmosphere = paranal_atmosphere();
        let zenith = Degrees::new(45.0);
        let wavelength = Nanometers::new(550.0);

        // Independently derived from Noll Eqs. (23)–(25) and Bodhaine (1999) with
        // local Paranal pressure 744 hPa (no extra exp(-h/H) reduction).
        let expected_x_ag = 1.394_820_881_629_177;
        let expected_f_r = 0.095_201_277_198_442;
        let expected_f_m = -0.067_694_061_049_909;
        let expected_tau_r = 0.071_272_180_636_833;
        let expected_tau_m = 0.05;
        let expected_tau_eff = expected_f_r * expected_tau_r + expected_f_m * expected_tau_m;
        let expected_transmission = 0.995_268_142_865_769;

        let effective_airmass = effective_airglow_airmass(zenith);
        let [f_rayleigh, f_mie] = noll_scattering_factors(effective_airmass);
        assert!((effective_airmass - expected_x_ag).abs() < 1e-12);
        assert!((f_rayleigh - expected_f_r).abs() < 1e-12);
        assert!((f_mie - expected_f_m).abs() < 1e-12);

        let depths = atmosphere.vertical_depths(wavelength);
        let [tau_r, tau_m] = depths.map(|depth| depth.value());
        assert!((tau_r - expected_tau_r).abs() < 1e-12);
        assert!((tau_m - expected_tau_m).abs() < 1e-12);

        let tau_eff = f_rayleigh * tau_r + f_mie * tau_m;
        assert!((tau_eff - expected_tau_eff).abs() < 1e-15);

        let got = attenuation(depths, scattering_path(zenith));
        assert!(
            (got - expected_transmission).abs() < 1e-12,
            "transmission: got {got}, expected {expected_transmission}"
        );

        // Removing `X_ag` from the exponent would brighten the result materially.
        let without_x_ag = (-tau_eff).exp();
        assert!(
            (without_x_ag - got).abs() > 1e-4,
            "X_ag must remain in the Noll transmission exponent"
        );
    }

    #[test]
    fn different_atmospheres_change_transmission() {
        let zenith = Degrees::new(45.0);
        let low_pressure = AtmosphericConditions {
            surface_pressure: Hectopascals::new(600.0),
            ..paranal_atmosphere()
        };
        let high_pressure = AtmosphericConditions {
            surface_pressure: Hectopascals::new(900.0),
            ..paranal_atmosphere()
        };
        let low = transmission(500.0, zenith, low_pressure);
        let high = transmission(500.0, zenith, high_pressure);
        assert_ne!(low, high);
    }
}
