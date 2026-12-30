// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Paths through the air at an angle, for tables of scattered light.
//!
//! From the zenith to the horizon, scattered light is a smooth function of the logarithm of
//! the airmass. Its tables are Chebyshev series in it. Zenith angles are in radians.

use crate::units::angular::Radians;
use siderust::atmosphere::{airmass, Young1994};
use std::f64::consts::FRAC_PI_2;

/// Airmass of Young (1994).
pub(crate) fn airmass_at(zenith: f64) -> f64 {
    airmass::<Young1994>(Radians::new(zenith)).value()
}

/// Zenith angles at which a table with `N` coefficients needs its values.
pub(crate) fn zenith_nodes<const N: usize>() -> [f64; N] {
    cheby::nodes_mapped::<N>(0.0, horizon_log_airmass()).map(|log| zenith_at_airmass(log.exp()))
}

/// The factor of each coefficient of a table at an airmass.
pub(crate) fn polynomials<const N: usize>(airmass: f64) -> [f64; N] {
    let position = (2.0 * airmass.ln() / horizon_log_airmass() - 1.0).clamp(-1.0, 1.0);
    let (mut now, mut next) = (1.0, position);
    std::array::from_fn(|_| {
        let value = now;
        (now, next) = (next, 2.0 * position * next - now);
        value
    })
}

/// `(1 − e^{−x}) / x`, the mean of `e^{−t}` over `0..x`.
pub(crate) fn mean_attenuation(x: f64) -> f64 {
    if x.abs() < 1e-9 {
        1.0
    } else {
        -(-x).exp_m1() / x
    }
}

fn horizon_log_airmass() -> f64 {
    airmass_at(FRAC_PI_2).ln()
}

/// Inverse of [`airmass_at`], which grows monotonically from the zenith.
fn zenith_at_airmass(target: f64) -> f64 {
    let (mut low, mut high) = (0.0, FRAC_PI_2);
    for _ in 0..60 {
        let middle = 0.5 * (low + high);
        if airmass_at(middle) < target {
            low = middle;
        } else {
            high = middle;
        }
    }
    0.5 * (low + high)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_table_has_its_values_at_the_nodes_and_follows_a_smooth_function() {
        let light = |zenith: f64| (-0.1 * airmass_at(zenith)).exp();
        let nodes = zenith_nodes::<16>();
        let table = cheby::fit_coeffs(&nodes.map(light));
        let value = |zenith: f64| -> f64 {
            let factors = polynomials::<16>(airmass_at(zenith));
            factors.iter().zip(table).map(|(p, c)| p * c).sum()
        };
        for zenith in nodes {
            assert!((value(zenith) - light(zenith)).abs() < 1.0e-13, "{zenith}");
        }
        for zenith in [0.0, 0.3, 1.0, 1.4, 1.55, FRAC_PI_2] {
            assert!((value(zenith) - light(zenith)).abs() < 1.0e-6, "{zenith}");
        }
    }

    #[test]
    fn the_mean_attenuation_is_continuous_at_zero() {
        assert_eq!(mean_attenuation(0.0), 1.0);
        for x in [1.1e-9, -1.1e-9, 1.0e-6, -1.0e-6] {
            assert!((mean_attenuation(x) - (1.0 - 0.5 * x)).abs() < 1.0e-12);
        }
        assert!((mean_attenuation(2.0) - 0.432_332_358_381_693_65).abs() < 1.0e-15);
    }
}
