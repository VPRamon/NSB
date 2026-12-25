// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Efficiency of the instrument against wavelength.

use crate::{invalid, Result};
use nsb::units::length::Nanometers;

/// Wavelengths covered by the sky model.
pub(crate) const MODEL_NM: [f64; 2] = [300.0, 650.0];

/// Fraction of photons detected at each wavelength.
///
/// Linear between points and zero outside them. It must include every loss that
/// is not in the effective area: mirror reflectivity, windows, light guides and
/// photodetector efficiency.
#[derive(Debug, Clone, PartialEq)]
pub struct Bandpass {
    points: Vec<(f64, f64)>,
}

/// A bandpass cut to the wavelengths of the sky model.
#[derive(Debug, Clone, PartialEq)]
pub struct ClippedBandpass {
    /// What is left between 300 and 650 nm.
    pub bandpass: Bandpass,
    /// Share of `∫ ε dλ` that was cut away, from 0 to 1.
    ///
    /// It is not the share of lost signal, which depends on the sky spectrum.
    pub lost_fraction: f64,
}

impl Bandpass {
    /// Create a bandpass from at least two points in increasing wavelength.
    ///
    /// # Errors
    /// Fails with fewer than two points, when a value is not finite, when an
    /// efficiency is outside 0–1, or when the wavelengths are not positive and
    /// strictly increasing.
    pub fn new(points: impl IntoIterator<Item = (Nanometers, f64)>) -> Result<Self> {
        let points: Vec<_> = points.into_iter().map(|(w, e)| (w.value(), e)).collect();
        if points.len() < 2 {
            return invalid("a bandpass needs at least two points");
        }
        if !points.iter().all(|(w, _)| w.is_finite() && *w > 0.0) {
            return invalid("bandpass wavelengths must be positive and finite");
        }
        if !points.windows(2).all(|pair| pair[0].0 < pair[1].0) {
            return invalid("bandpass wavelengths must be strictly increasing");
        }
        if !points.iter().all(|(_, e)| (0.0..=1.0).contains(e)) {
            return invalid("bandpass efficiencies must be between 0 and 1");
        }
        Ok(Self { points })
    }

    /// Same efficiency at every wavelength between two limits.
    ///
    /// # Errors
    /// As [`Self::new`].
    pub fn flat(lower: Nanometers, upper: Nanometers, efficiency: f64) -> Result<Self> {
        Self::new([(lower, efficiency), (upper, efficiency)])
    }

    /// First and last wavelength.
    pub fn limits(&self) -> [Nanometers; 2] {
        [self.points[0].0, self.points[self.points.len() - 1].0].map(Nanometers::new)
    }

    /// Efficiency at a wavelength; zero outside the limits.
    pub fn efficiency(&self, wavelength: Nanometers) -> f64 {
        let w = wavelength.value();
        let after = self.points.partition_point(|&(x, _)| x < w);
        match (
            after.checked_sub(1).map(|i| self.points[i]),
            self.points.get(after),
        ) {
            (_, Some(&(x, e))) if x == w => e,
            (Some((x0, e0)), Some(&(x1, e1))) => e0 + (e1 - e0) * (w - x0) / (x1 - x0),
            _ => 0.0,
        }
    }

    /// Cut the bandpass to 300–650 nm and report how much is lost.
    ///
    /// The evaluator refuses a wider bandpass, because the sky is unknown there.
    /// Cutting it is a decision of the caller.
    ///
    /// # Errors
    /// Fails when nothing is left between 300 and 650 nm.
    pub fn clipped_to_model(&self) -> Result<ClippedBandpass> {
        let [first, last] = self.limits().map(|w| w.value());
        let (low, high) = (first.max(MODEL_NM[0]), last.min(MODEL_NM[1]));
        if low >= high {
            return invalid("the bandpass does not overlap 300–650 nm");
        }
        let at = |w: f64| (w, self.efficiency(Nanometers::new(w)));
        let inside = self
            .points
            .iter()
            .copied()
            .filter(|(w, _)| (low < *w) && (*w < high));
        let bandpass = Self {
            points: std::iter::once(at(low))
                .chain(inside)
                .chain([at(high)])
                .collect(),
        };
        let total = self.integral();
        let lost = if total > 0.0 {
            1.0 - bandpass.integral() / total
        } else {
            0.0
        };
        Ok(ClippedBandpass {
            bandpass,
            lost_fraction: lost.max(0.0),
        })
    }

    pub(crate) fn inside_model(&self) -> bool {
        let [first, last] = self.limits().map(|w| w.value());
        MODEL_NM[0] <= first && last <= MODEL_NM[1]
    }

    /// Bins no wider than `width`, with a mean efficiency for each.
    ///
    /// Every bandpass point is a bin edge, so the efficiency is linear inside a
    /// bin and its mean is the value at the centre.
    pub(crate) fn bins(&self, width: f64) -> Vec<Bin> {
        self.points
            .windows(2)
            .flat_map(|pair| {
                let [(x0, e0), (x1, e1)] = [pair[0], pair[1]];
                let count = ((x1 - x0) / width).ceil().max(1.0);
                let edge = move |i: f64| {
                    if i == count {
                        x1
                    } else {
                        x0 + (x1 - x0) * i / count
                    }
                };
                (0..count as usize).map(move |i| {
                    let i = i as f64;
                    Bin {
                        lower: Nanometers::new(edge(i)),
                        upper: Nanometers::new(edge(i + 1.0)),
                        efficiency: e0 + (e1 - e0) * (i + 0.5) / count,
                    }
                })
            })
            .collect()
    }

    fn integral(&self) -> f64 {
        let trapezoid = |p: &[(f64, f64)]| (p[1].0 - p[0].0) * (p[0].1 + p[1].1) / 2.0;
        self.points.windows(2).map(trapezoid).sum()
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Bin {
    pub(crate) lower: Nanometers,
    pub(crate) upper: Nanometers,
    pub(crate) efficiency: f64,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bandpass(points: &[(f64, f64)]) -> Result<Bandpass> {
        Bandpass::new(points.iter().map(|&(w, e)| (Nanometers::new(w), e)))
    }

    #[test]
    fn unusable_curves_are_rejected() {
        for points in [
            &[(400.0, 0.5)][..],
            &[(400.0, 0.5), (400.0, 0.5)],
            &[(500.0, 0.5), (400.0, 0.5)],
            &[(400.0, 0.5), (500.0, 1.1)],
            &[(400.0, -0.1), (500.0, 0.5)],
            &[(400.0, f64::NAN), (500.0, 0.5)],
            &[(f64::NAN, 0.5), (500.0, 0.5)],
            &[(0.0, 0.5), (500.0, 0.5)],
        ] {
            assert!(bandpass(points).is_err(), "{points:?}");
        }
    }

    #[test]
    fn efficiency_is_linear_inside_and_zero_outside() {
        let curve = bandpass(&[(400.0, 0.2), (500.0, 0.6), (520.0, 0.0)]).unwrap();
        for (w, expected) in [
            (399.9, 0.0),
            (400.0, 0.2),
            (450.0, 0.4),
            (500.0, 0.6),
            (510.0, 0.3),
            (520.0, 0.0),
            (530.0, 0.0),
        ] {
            assert!((curve.efficiency(Nanometers::new(w)) - expected).abs() < 1e-12);
        }
    }

    #[test]
    fn clipping_reports_the_lost_share() {
        // A triangle over 200–400 nm keeps the half above its peak.
        let curve = bandpass(&[(200.0, 0.0), (300.0, 0.8), (400.0, 0.0)]).unwrap();
        assert!(!curve.inside_model());
        let cut = curve.clipped_to_model().unwrap();
        assert!((cut.lost_fraction - 0.5).abs() < 1e-12);
        assert!(cut.bandpass.inside_model());
        assert_eq!(
            cut.bandpass,
            bandpass(&[(300.0, 0.8), (400.0, 0.0)]).unwrap()
        );

        let inside = bandpass(&[(350.0, 0.1), (600.0, 0.3)]).unwrap();
        let kept = inside.clipped_to_model().unwrap();
        assert_eq!((kept.bandpass, kept.lost_fraction), (inside, 0.0));
        assert!(bandpass(&[(700.0, 0.1), (800.0, 0.3)])
            .unwrap()
            .clipped_to_model()
            .is_err());
    }

    #[test]
    fn bins_are_contiguous_and_keep_the_integral() {
        let curve = bandpass(&[(310.0, 0.1), (333.3, 0.7), (401.0, 0.4), (640.0, 0.0)]).unwrap();
        let bins = curve.bins(7.0);
        assert_eq!(bins[0].lower.value(), 310.0);
        assert_eq!(bins[bins.len() - 1].upper.value(), 640.0);
        assert!(bins.windows(2).all(|pair| pair[0].upper == pair[1].lower));
        let widths = bins.iter().map(|b| (b.upper - b.lower).value());
        assert!(widths.clone().all(|w| w > 0.0 && w <= 7.0 + 1e-9));
        let sum: f64 = bins.iter().zip(widths).map(|(b, w)| b.efficiency * w).sum();
        assert!((sum - curve.integral()).abs() < 1e-12);
    }
}
