// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Atmospheric propagation of band-integrated starlight.
//!
//! Integrated starlight maps give one 300–650 nm radiance per pixel, measured
//! above the atmosphere. This module turns it into the radiance that reaches a
//! ground observer.
//!
//! # Default model: `SolarShapeFirstOrder`
//!
//! ```text
//! L_ground(pixel, z) = L_toa(pixel) · T(z) + mean(L_toa) · S(z)
//! ```
//!
//! `T` is the direct transmission `exp(−τ X(z))` and `S` the first-order
//! scattering of a uniform unit sky into the line of sight. Both are averaged
//! over 300–650 nm with the photon spectrum of the bundled solar reference, a
//! 5772 K Planck curve, because the map does not say how each pixel's light is
//! distributed in wavelength. The optical depth `τ` adds Rayleigh scattering at
//! the local pressure and the aerosols of the site profile, and `X` is the Young
//! (1994) airmass. Radiance is zero at and below the geometric horizon.
//!
//! **Limitations.** Real starlight is not solar in shape: blackbodies between
//! 4500 K and 10000 K move `T + S` by +2 % to −5 % at the zenith and +4 % to −9 %
//! at 60° from it. The scattered term uses the map mean instead of the actual
//! sky, so it misses the extra light near the Milky Way. Aerosols do not absorb,
//! the ground is black, and molecular absorption and scattering above the first
//! order are left out. These are known model limits, not calibrated
//! uncertainties.
//!
//! Spectral maps do not use this model. They go through
//! [`crate::NsbEvaluator::evaluate_spectral_starlight`].

use super::output::StarlightOutputs;
use crate::components::moonlight::{bundled_solar_spectrum, mie_phase_grid};
use crate::error::Result;
use crate::site::{atmosphere::rayleigh_optical_depth_local_pressure, AtmosphericConditions};
use crate::transport::gauss_unit_interval;
use crate::units::angular::{Degrees, Radians};
use crate::units::dimensionless::Transmittances;
use crate::units::radiometry::PhotonsPerSquareCentimeterNanosecondSteradian as BandPhotonRadiance;
use siderust::atmosphere::{airmass, mie_optical_depth, rayleigh_phase, Young1994};
use siderust::qtty::Nanometers;
use std::f64::consts::{FRAC_PI_2, PI};
use std::sync::{Arc, RwLock};

/// Atmospheric propagation of band-integrated starlight.
///
/// Additional strategies may be added; match with a wildcard.
#[cfg_attr(
    feature = "python",
    pyo3::pyclass(
        eq,
        frozen,
        rename_all = "SCREAMING_SNAKE_CASE",
        module = "nsb",
        from_py_object
    )
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum StarlightExtinction {
    /// Top-of-atmosphere map values, without attenuation or horizon.
    ///
    /// This reproduces model version `nsb-model-v1`. Use it when the caller
    /// applies the atmosphere.
    None,

    /// Direct transmission plus first-order scattering, with the photon
    /// spectrum of the Sun as the assumed spectral shape.
    #[default]
    SolarShapeFirstOrder,
}

impl StarlightExtinction {
    /// Stable machine-readable identifier.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::SolarShapeFirstOrder => "solar-shape-first-order",
        }
    }
}

/// What the atmosphere does to starlight seen at one altitude.
///
/// The radiance at the ground is `direct · L + scattered`, where `L` is the
/// map value in that direction. Sky images can use it to avoid one full
/// evaluation per pixel; see [`crate::NsbEvaluator::starlight_propagation`].
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct StarlightPropagation {
    /// Band-mean direct transmission.
    pub direct: Transmittances,
    /// Radiance scattered into the line of sight from the rest of the sky.
    pub scattered: BandPhotonRadiance,
}

impl StarlightPropagation {
    pub(crate) fn above_atmosphere() -> Self {
        Self {
            direct: Transmittances::new(1.0),
            scattered: BandPhotonRadiance::new(0.0),
        }
    }
}

const BAND_NM: [f64; 2] = [300.0, 650.0];
const B_NM: f64 = 445.0;
const V_NM: f64 = 551.0;
/// Gauss–Legendre nodes across the band.
const BAND_NODES: usize = 16;
/// Chebyshev coefficients of `S` in the logarithm of the airmass.
const SCATTER_COEFFICIENTS: usize = 24;
/// Gauss–Legendre nodes on each side of the viewing zenith distance, and in azimuth.
const ZENITH_NODES: usize = 24;
const AZIMUTH_NODES: usize = 32;

/// Direct and scattered fractions for one direction.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Factors {
    pub(crate) direct: f64,
    pub(crate) scattered: f64,
}

/// Vertical optical depths and weight of one wavelength within a channel.
#[derive(Debug, Clone, Copy)]
struct Line {
    wavelength: Nanometers,
    weight: f64,
    rayleigh: f64,
    aerosol: f64,
}

impl Line {
    fn new(wavelength: f64, weight: f64, atmosphere: AtmosphericConditions) -> Self {
        let wavelength = Nanometers::new(wavelength);
        Self {
            wavelength,
            weight,
            rayleigh: rayleigh_optical_depth_local_pressure(wavelength, atmosphere).value(),
            aerosol: mie_optical_depth(&atmosphere.mie_params, wavelength).value(),
        }
    }

    fn depth(&self) -> f64 {
        self.rayleigh + self.aerosol
    }
}

/// A set of wavelengths whose factors are reported as one weighted mean.
#[derive(Debug)]
struct Channel {
    lines: Vec<Line>,
    scattered: [f64; SCATTER_COEFFICIENTS],
}

impl Channel {
    fn new(lines: Vec<Line>) -> Result<Self> {
        let zenith_rule = gauss_unit_interval(ZENITH_NODES)?;
        let azimuth_rule = gauss_unit_interval(AZIMUTH_NODES)?;
        let scattered = cheby::fit_from_fn(
            |log_airmass| {
                let zenith = zenith_at_airmass(log_airmass.exp());
                scattered_fraction(&lines, zenith, airmass_at, &zenith_rule, &azimuth_rule)
            },
            0.0,
            horizon_log_airmass(),
        );
        Ok(Self { lines, scattered })
    }

    /// Zero at and below the horizon.
    fn factors_at(&self, altitude: Degrees) -> Factors {
        if altitude.value() > 0.0 {
            self.factors((FRAC_PI_2 - altitude.value().to_radians()).max(0.0))
        } else {
            Factors {
                direct: 0.0,
                scattered: 0.0,
            }
        }
    }

    fn factors(&self, zenith: f64) -> Factors {
        let airmass = airmass_at(zenith);
        let position = (2.0 * airmass.ln() / horizon_log_airmass() - 1.0).clamp(-1.0, 1.0);
        Factors {
            direct: self
                .lines
                .iter()
                .map(|line| line.weight * (-line.depth() * airmass).exp())
                .sum(),
            scattered: cheby::evaluate(&self.scattered, position).max(0.0),
        }
    }
}

/// Factors of one atmosphere, for any altitude above the horizon.
///
/// `T` is evaluated exactly. `S` is a smooth Chebyshev fit, because window
/// searches and sky images ask for it many thousands of times.
#[derive(Debug)]
pub(crate) struct PropagationTable {
    band: Channel,
    b: Channel,
    v: Channel,
}

impl PropagationTable {
    /// Shared factors of an atmosphere, computed the first time it is seen.
    pub(crate) fn shared(atmosphere: AtmosphericConditions) -> Result<Arc<Self>> {
        type Entry = (AtmosphericConditions, Arc<PropagationTable>);
        static RECENT: RwLock<Vec<Entry>> = RwLock::new(Vec::new());
        const CAPACITY: usize = 16;

        let find = |entries: &[Entry]| {
            entries
                .iter()
                .find(|(key, _)| *key == atmosphere)
                .map(|(_, value)| Arc::clone(value))
        };
        if let Some(known) = find(&RECENT.read().unwrap_or_else(|e| e.into_inner())) {
            return Ok(known);
        }
        let mut entries = RECENT.write().unwrap_or_else(|e| e.into_inner());
        // Another thread may have computed it while this one waited.
        if let Some(known) = find(&entries) {
            return Ok(known);
        }
        let computed = Arc::new(Self::new(atmosphere)?);
        if entries.len() == CAPACITY {
            entries.remove(0);
        }
        entries.push((atmosphere, Arc::clone(&computed)));
        Ok(computed)
    }

    fn new(atmosphere: AtmosphericConditions) -> Result<Self> {
        atmosphere.validate()?;
        let single = |wavelength| Channel::new(vec![Line::new(wavelength, 1.0, atmosphere)]);
        Ok(Self {
            band: Channel::new(band_lines(atmosphere)?)?,
            b: single(B_NM)?,
            v: single(V_NM)?,
        })
    }

    /// Integrated factors at `altitude`, given the map mean.
    pub(crate) fn integrated(
        &self,
        mean: BandPhotonRadiance,
        altitude: Degrees,
    ) -> StarlightPropagation {
        let band = self.band.factors_at(altitude);
        StarlightPropagation {
            direct: Transmittances::new(band.direct),
            scattered: mean * band.scattered,
        }
    }

    /// Ground outputs of a pixel seen at `altitude`, given the map mean.
    ///
    /// Uncertainties are added linearly: the pixel and the mean come from the
    /// same map and share its systematics. They do not cover this model.
    pub(crate) fn apply(
        &self,
        pixel: StarlightOutputs,
        mean: StarlightOutputs,
        altitude: Degrees,
    ) -> StarlightOutputs {
        let factors = |channel: &Channel| channel.factors_at(altitude);
        let band = factors(&self.band);
        let mix = |pixel, mean| pixel * band.direct + mean * band.scattered;
        let mix_uncertainty = |pixel: Option<_>, mean: Option<_>| Some(mix(pixel?, mean?));
        // Placeholders of maps without B/V diagnostics stay exactly zero.
        let (b, v) = if pixel.s10_diagnostics_provided {
            (factors(&self.b), factors(&self.v))
        } else {
            (band, band)
        };
        StarlightOutputs {
            integrated: mix(pixel.integrated, mean.integrated),
            b_flux_s10: pixel.b_flux_s10 * b.direct + mean.b_flux_s10 * b.scattered,
            v_flux_s10: pixel.v_flux_s10 * v.direct + mean.v_flux_s10 * v.scattered,
            statistical_uncertainty: mix_uncertainty(
                pixel.statistical_uncertainty,
                mean.statistical_uncertainty,
            ),
            systematic_uncertainty: mix_uncertainty(
                pixel.systematic_uncertainty,
                mean.systematic_uncertainty,
            ),
            total_uncertainty: mix_uncertainty(pixel.total_uncertainty, mean.total_uncertainty),
            s10_diagnostics_provided: pixel.s10_diagnostics_provided,
        }
    }
}

/// Band nodes weighted with the photon spectrum of the Sun.
fn band_lines(atmosphere: AtmosphericConditions) -> Result<Vec<Line>> {
    let [low, high] = BAND_NM;
    let sun = bundled_solar_spectrum();
    let photons = |wavelength: f64| {
        let (xs, ys) = (sun.xs_raw(), sun.ys_raw());
        let upper = xs
            .partition_point(|&x| x <= wavelength)
            .clamp(1, xs.len() - 1);
        let t = (wavelength - xs[upper - 1]) / (xs[upper] - xs[upper - 1]);
        (ys[upper - 1] + t * (ys[upper] - ys[upper - 1])) * wavelength
    };
    let mut lines: Vec<Line> = gauss_unit_interval(BAND_NODES)?
        .into_iter()
        .map(|(x, weight)| {
            let wavelength = low + (high - low) * x;
            Line::new(wavelength, weight * photons(wavelength), atmosphere)
        })
        .collect();
    let total: f64 = lines.iter().map(|line| line.weight).sum();
    lines.iter_mut().for_each(|line| line.weight /= total);
    Ok(lines)
}

fn airmass_at(zenith: f64) -> f64 {
    airmass::<Young1994>(Radians::new(zenith)).value()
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

/// First-order radiance towards `view` under a uniform sky of unit radiance.
///
/// Integrates over the zenith distance and azimuth of the incoming light. Cubic
/// substitutions gather the nodes around the line of sight, where the aerosol
/// phase function peaks.
fn scattered_fraction(
    lines: &[Line],
    view: f64,
    airmass: fn(f64) -> f64,
    zenith_rule: &[(f64, f64)],
    azimuth_rule: &[(f64, f64)],
) -> f64 {
    let phase_grid = mie_phase_grid();
    let view_airmass = airmass(view);
    let (view_sin, view_cos) = view.sin_cos();
    let mut total = 0.0;
    for span in [-view, FRAC_PI_2 - view] {
        for &(s, zenith_weight) in zenith_rule {
            let source = view + span * s.powi(3);
            let (source_sin, source_cos) = source.sin_cos();
            let ring = zenith_weight * 3.0 * s * s * span.abs() * source_sin;
            let source_airmass = airmass(source);
            // Path integral of the attenuated source along the line of sight.
            let paths: Vec<f64> = lines
                .iter()
                .map(|line| {
                    let depth = line.depth();
                    line.weight
                        * view_airmass
                        * (-depth * view_airmass).exp()
                        * mean_attenuation(depth * (source_airmass - view_airmass))
                })
                .collect();
            for &(p, azimuth_weight) in azimuth_rule {
                let azimuth = PI * p.powi(3);
                // Both halves of the circle contribute equally.
                let solid_angle = ring * azimuth_weight * 6.0 * PI * p * p;
                let cosine = view_cos * source_cos + view_sin * source_sin * azimuth.cos();
                let angle = Radians::new(cosine.clamp(-1.0, 1.0).acos());
                let rayleigh = rayleigh_phase(angle).value();
                let scattering: f64 = lines
                    .iter()
                    .zip(&paths)
                    .map(|(line, path)| {
                        let aerosol = phase_grid.lookup(angle.to(), line.wavelength) / (4.0 * PI);
                        path * (line.rayleigh * rayleigh + line.aerosol * aerosol)
                    })
                    .sum();
                total += solid_angle * scattering;
            }
        }
    }
    total
}

/// `(1 − e^{−x}) / x`, the mean of `e^{−t}` over `0..x`.
fn mean_attenuation(x: f64) -> f64 {
    if x.abs() < 1e-9 {
        1.0
    } else {
        -(-x).exp_m1() / x
    }
}

#[cfg(test)]
mod tests;
