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
//! L_ground(v) = L_toa(v) · T(v) + ∫ L_toa(s) K(v, s) dΩ(s)
//! ```
//!
//! `T` is the direct transmission `exp(−τ X)` towards the line of sight `v`, and `K` the
//! light that the air scatters once from the direction `s` into it. The integral covers the
//! sky above the horizon of the observer at that instant. Both are averaged over
//! 300–650 nm with the photon spectrum of the Sun, because the map does not say how each
//! pixel's light is distributed in wavelength. The optical depth `τ` adds Rayleigh
//! scattering at the local pressure and the aerosols of the site profile, and `X` is the
//! Young (1994) airmass. Radiance is zero at and below the geometric horizon.
//!
//! The scattered term sees the map as spherical harmonics up to degree 12. In 102 directions
//! from two sites that is within 0.22 % (rms) and 0.8 % (largest) of the sum over every
//! pixel. It can miss several per cent within a few degrees of a very bright star.
//!
//! **Limitations.** Real starlight is not solar in shape: blackbodies between
//! 4500 K and 10000 K move `T + S` by +2 % to −6 % at the zenith and +3 % to −11 %
//! at 60° from it, where `S` is the scattered light of a uniform unit sky. Aerosols do not
//! absorb, the ground is black, and molecular absorption and scattering above the first
//! order are left out. These are known model limits, not calibrated
//! uncertainties.
//!
//! # Sub-bands
//!
//! With [`StarlightSpectrum::SolarShape`] the same assumed spectrum also divides
//! the light among sub-bands.
//!
//! # Quadrature
//!
//! `T` and `S` are smooth in wavelength and the solar spectrum is not. The factors
//! are therefore replaced by the polynomial through their values at 16 wavelengths,
//! and that polynomial is integrated against the whole spectrum. The sub-bands of
//! any partition add up to the integrated value. The polynomial of `T` stays within
//! 5·10⁻⁶ of the largest `T` in the band. Near the horizon that can exceed the
//! vanishing ultraviolet part, so negative factors are set to zero.
//!
//! Spectral maps do not use this model. They go through
//! [`crate::NsbEvaluator::evaluate_spectral_starlight`].

use super::harmonics::{polar_parts, term, turns, Complex, Harmonics, DEGREE, ORDERS, TERMS};
use super::output::StarlightOutputs;
use super::recent::Recent;
use super::whole_sky::{Horizon, WholeSky};
use crate::components::moonlight::{bundled_solar_spectrum, mie_phase_grid};
use crate::error::{NsbError, Result};
use crate::evaluator::HorizontalTarget;
use crate::site::{atmosphere::rayleigh_optical_depth_local_pressure, AtmosphericConditions};
use crate::transport::gauss_unit_interval;
use crate::units::angular::{Degrees, Radians};
use crate::units::dimensionless::Transmittances;
use crate::units::radiometry::{
    PhotonsPerSquareCentimeterNanosecondSteradian as BandPhotonRadiance, S10s,
};
use siderust::atmosphere::{airmass, mie_optical_depth, rayleigh_phase, Young1994};
use siderust::qtty::{Nanometers, Radian};
use std::f64::consts::{FRAC_PI_2, PI};
use std::sync::{Arc, OnceLock};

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

/// How the light of an integrated Starlight map is divided among wavelengths.
///
/// Only sub-bands need it: [`crate::NsbEvaluator::integrate_band`] and
/// [`crate::NsbEvaluator::integrate_band_components`]. Integrated maps hold one
/// 300–650 nm value per pixel and no colour. Additional assumptions may be
/// added; match with a wildcard.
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
pub enum StarlightSpectrum {
    /// The spectrum is not known, so sub-bands of starlight are an error.
    #[default]
    Unknown,

    /// Every pixel has the photon spectrum of the Sun.
    ///
    /// The error of this assumption partly cancels over the full band but not in
    /// a narrow one. Light with the colour of a 4500 K blackbody would have 37 %
    /// less than assumed at 300–350 nm and 28 % more at 600–650 nm. At 10000 K it
    /// would have 229 % more and 44 % less.
    SolarShape,
}

impl StarlightSpectrum {
    /// Stable machine-readable identifier.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::SolarShape => "solar-shape",
        }
    }
}

/// What the atmosphere does to starlight seen in one direction.
///
/// The radiance at the ground is `direct · L + scattered`, where `L` is the
/// map value in that direction. [`GroundStarlight::towards`] returns it.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct StarlightPropagation {
    /// Band-mean direct transmission. For a sub-band, also multiplied by the
    /// fraction of the 300–650 nm source light that belongs to it.
    pub direct: Transmittances,
    /// Radiance scattered into the line of sight from the rest of the sky.
    pub scattered: BandPhotonRadiance,
}

/// How starlight reaches one place at one instant.
///
/// Images of the sky can ask it for each direction instead of doing one full evaluation
/// per pixel. [`crate::NsbEvaluator::starlight_propagation`] makes one for the whole band,
/// and [`crate::NsbEvaluator::starlight_band_propagation`] for a part of it.
#[derive(Debug, Clone)]
pub struct GroundStarlight(Air);

#[derive(Debug, Clone)]
enum Air {
    /// No atmosphere: this fraction of the map value.
    None(f64),
    /// The atmosphere, and the source of scattered light in the axes of the horizon.
    Above(Arc<Channel>, Box<Harmonics>),
}

impl GroundStarlight {
    pub(crate) fn above_atmosphere(fraction: f64) -> Self {
        Self(Air::None(fraction))
    }

    /// What reaches the ground from a direction above the horizon. Below it nothing does.
    ///
    /// # Errors
    /// Fails when the direction is not finite.
    pub fn towards(&self, direction: HorizontalTarget) -> Result<StarlightPropagation> {
        if !direction.alt().is_finite() || !direction.az().is_finite() {
            return Err(NsbError::OutOfRange("the direction must be finite".into()));
        }
        let (direct, scattered) = match &self.0 {
            Air::None(fraction) => (*fraction, 0.0),
            Air::Above(channel, sky) => {
                let view = channel.view(direction);
                (view.direct.max(0.0), view.scattered(sky))
            }
        };
        Ok(StarlightPropagation {
            direct: Transmittances::new(direct),
            scattered: BandPhotonRadiance::new(scattered),
        })
    }
}

const BAND_NM: [f64; 2] = [300.0, 650.0];
const B_NM: f64 = 445.0;
const V_NM: f64 = 551.0;
/// Gauss–Legendre nodes across the band.
const BAND_NODES: usize = 16;
/// Chebyshev coefficients of the scattered light in the logarithm of the airmass.
const SCATTER_COEFFICIENTS: usize = 24;
/// Gauss–Legendre nodes on each side of the viewing zenith distance, and in azimuth.
const ZENITH_NODES: usize = 24;
const AZIMUTH_NODES: usize = 32;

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
    /// Light that each harmonic of the sky sends into the line of sight, as Chebyshev
    /// coefficients in the logarithm of the airmass. See [`scale_odd_orders`].
    kernel: Vec<[f64; TERMS]>,
}

impl Channel {
    fn new(lines: Vec<Line>) -> Result<Self> {
        let zenith_rule = gauss_unit_interval(ZENITH_NODES)?;
        let azimuth_rule = gauss_unit_interval(AZIMUTH_NODES)?;
        let nodes = cheby::nodes_mapped::<SCATTER_COEFFICIENTS>(0.0, horizon_log_airmass());
        let values = nodes.map(|log_airmass| {
            let zenith = zenith_at_airmass(log_airmass.exp());
            let mut kernel =
                scattering_kernel(&lines, zenith, airmass_at, &zenith_rule, &azimuth_rule);
            scale_odd_orders(&mut kernel, zenith.sin().recip());
            kernel
        });
        let mut kernel = vec![[0.0; TERMS]; SCATTER_COEFFICIENTS];
        for term in 0..TERMS {
            let coefficients = cheby::fit_coeffs(&values.map(|value| value[term]));
            for (row, coefficient) in kernel.iter_mut().zip(coefficients) {
                row[term] = coefficient;
            }
        }
        Ok(Self { lines, kernel })
    }

    /// Weighted sum of channels.
    fn sum<'a>(terms: impl Iterator<Item = (f64, &'a Self)>) -> Self {
        let mut sum = Self {
            lines: Vec::new(),
            kernel: vec![[0.0; TERMS]; SCATTER_COEFFICIENTS],
        };
        for (weight, channel) in terms {
            sum.lines.extend(channel.lines.iter().map(|&line| Line {
                weight: weight * line.weight,
                ..line
            }));
            for (sum, row) in sum.kernel.iter_mut().zip(&channel.kernel) {
                for (sum, value) in sum.iter_mut().zip(row) {
                    *sum += weight * value;
                }
            }
        }
        sum
    }

    /// Nothing gets through at and below the horizon.
    fn view(&self, direction: HorizontalTarget) -> View {
        let mut view = View {
            direct: 0.0,
            kernel: [0.0; TERMS],
            turns: turns(PI - direction.az().to::<Radian>().value()),
        };
        if direction.alt() <= Degrees::new(0.0) {
            return view;
        }
        let zenith = (FRAC_PI_2 - direction.alt().to::<Radian>().value()).max(0.0);
        let airmass = airmass_at(zenith);
        for line in &self.lines {
            view.direct += line.weight * (-line.depth() * airmass).exp();
        }
        let position = (2.0 * airmass.ln() / horizon_log_airmass() - 1.0).clamp(-1.0, 1.0);
        let (mut now, mut next) = (1.0, position);
        for row in &self.kernel {
            for (sum, coefficient) in view.kernel.iter_mut().zip(row) {
                *sum += now * coefficient;
            }
            (now, next) = (next, 2.0 * position * next - now);
        }
        scale_odd_orders(&mut view.kernel, zenith.sin());
        view
    }
}

/// Across the zenith, odd orders change sign and even ones do not. Divided by the sine of
/// the zenith angle, the odd ones are as smooth in the airmass as the even ones.
fn scale_odd_orders(kernel: &mut [f64; TERMS], factor: f64) {
    for l in 1..=DEGREE {
        for m in (1..=l).step_by(2) {
            kernel[term(l, m)] *= factor;
        }
    }
}

/// One line of sight through the air.
struct View {
    direct: f64,
    /// Light that each harmonic of the sky sends into the line of sight.
    kernel: [f64; TERMS],
    /// `exp(i m φ)` of its azimuth φ in the axes of the [`Horizon`].
    turns: [Complex; ORDERS],
}

impl View {
    /// Light from a sky in the axes of the [`Horizon`].
    fn scattered(&self, sky: &Harmonics) -> f64 {
        let mut sum = 0.0;
        for l in 0..=DEGREE {
            for (m, turn) in self.turns.iter().enumerate().take(l + 1) {
                let [real, imaginary] = sky.0[term(l, m)];
                // Orders below zero give the same as those above it.
                let orders = if m == 0 { 1.0 } else { 2.0 };
                sum += orders * self.kernel[term(l, m)] * (real * turn[0] - imaginary * turn[1]);
            }
        }
        sum.max(0.0)
    }
}

/// Factors of one atmosphere, for any direction above the horizon.
///
/// `T` is evaluated exactly. `K` is a smooth Chebyshev fit, because window
/// searches and sky images ask for it many thousands of times.
#[derive(Debug)]
pub(crate) struct PropagationTable {
    band: Arc<Channel>,
    b: Channel,
    v: Channel,
    /// One channel of unit weight per band node, for sub-bands. Built when first needed.
    nodes: OnceLock<Vec<Channel>>,
}

impl PropagationTable {
    /// Shared factors of an atmosphere, computed the first time it is seen.
    pub(crate) fn shared(atmosphere: AtmosphericConditions) -> Result<Arc<Self>> {
        static TABLES: Recent<AtmosphericConditions, PropagationTable> = Recent::new();
        TABLES.get(atmosphere, || Self::new(atmosphere))
    }

    fn new(atmosphere: AtmosphericConditions) -> Result<Self> {
        atmosphere.validate()?;
        let single = |wavelength| Channel::new(vec![Line::new(wavelength, 1.0, atmosphere)]);
        Ok(Self {
            band: Arc::new(Channel::new(band_lines(atmosphere)?)?),
            b: single(B_NM)?,
            v: single(V_NM)?,
            nodes: OnceLock::new(),
        })
    }

    /// Starlight of the whole band under this atmosphere.
    pub(super) fn whole_band(&self, sky: Harmonics) -> GroundStarlight {
        GroundStarlight(Air::Above(Arc::clone(&self.band), Box::new(sky)))
    }

    /// Starlight between two wavelengths, relative to the source of the whole band.
    pub(super) fn sub_band(
        &self,
        sky: Harmonics,
        [lower, upper]: [Nanometers; 2],
    ) -> Result<GroundStarlight> {
        let nodes = match self.nodes.get() {
            Some(nodes) => nodes,
            None => {
                let single = |line: &Line| {
                    Channel::new(vec![Line {
                        weight: 1.0,
                        ..*line
                    }])
                };
                let computed = self.band.lines.iter().map(single).collect::<Result<_>>()?;
                self.nodes.get_or_init(|| computed)
            }
        };
        let channel = Channel::sum(node_weights(lower, upper)?.into_iter().zip(nodes));
        Ok(GroundStarlight(Air::Above(
            Arc::new(channel),
            Box::new(sky),
        )))
    }

    /// Light of a pixel of the integrated map and of the rest of the sky, in a direction.
    pub(super) fn apply_integrated(
        &self,
        pixel: BandPhotonRadiance,
        sky: &Harmonics,
        direction: HorizontalTarget,
    ) -> BandPhotonRadiance {
        let view = self.band.view(direction);
        pixel * view.direct.max(0.0) + BandPhotonRadiance::new(view.scattered(sky))
    }

    /// Ground outputs of a pixel seen in a direction.
    ///
    /// The uncertainties are those of the map and do not cover this model. Every pixel
    /// counts the same in the statistical error of the scattered light, which is small.
    /// The pixel is also a tiny part of that light, which they leave out.
    pub(super) fn apply(
        &self,
        pixel: StarlightOutputs,
        sky: &WholeSky,
        horizon: &Horizon,
        direction: HorizontalTarget,
    ) -> StarlightOutputs {
        let band = self.band.view(direction);
        let scattered = |view: &View, part: usize| view.scattered(&horizon.turn(&sky.parts[part]));
        let mut diffuse = sky.mean;
        diffuse.integrated = BandPhotonRadiance::new(scattered(&band, 0));
        let mut ground = pixel;
        ground.integrated = pixel.integrated * band.direct + diffuse.integrated;
        // Placeholders of maps without B/V diagnostics stay exactly zero.
        if pixel.s10_diagnostics_provided {
            let (b, v) = (self.b.view(direction), self.v.view(direction));
            ground.b_flux_s10 = pixel.b_flux_s10 * b.direct + S10s::new(scattered(&b, 1));
            ground.v_flux_s10 = pixel.v_flux_s10 * v.direct + S10s::new(scattered(&v, 2));
        }
        if let Some(sigma) = sky.mean.statistical_uncertainty {
            let source = sky.mean.integrated.value();
            let share = if source > 0.0 {
                diffuse.integrated.value() / source
            } else {
                0.0
            };
            diffuse.statistical_uncertainty = Some(sigma * share);
            if sky.mean.total_uncertainty.is_some() {
                let [systematic, shared] = [3, 4].map(|part| scattered(&band, part));
                let total = (sigma.value() * share).hypot(shared);
                diffuse = diffuse.with_uncertainties(
                    sigma * share,
                    BandPhotonRadiance::new(systematic),
                    BandPhotonRadiance::new(total),
                );
            }
        }
        ground.with_uncertainties_of_sum([(band.direct, pixel), (1.0, diffuse)])
    }
}

/// Fraction of the assumed source light between two wavelengths.
pub(crate) fn source_fraction(lower: Nanometers, upper: Nanometers) -> Result<f64> {
    let solar = SolarMoments::shared()?;
    let [from, to, whole] = [lower.value(), upper.value(), BAND_NM[1]].map(|end| solar.up_to(end));
    Ok((to[0] - from[0]) / whole[0])
}

fn band_lines(atmosphere: AtmosphericConditions) -> Result<Vec<Line>> {
    let [low, high] = BAND_NM;
    let weights = node_weights(Nanometers::new(low), Nanometers::new(high))?;
    let nodes = gauss_unit_interval(BAND_NODES)?.into_iter().zip(weights);
    Ok(nodes
        .map(|((x, _), weight)| Line::new(low + (high - low) * x, weight, atmosphere))
        .collect())
}

/// Weight of each band node for the light between two wavelengths. The weights of the
/// whole band add up to one.
///
/// A weight is the integral of the photon spectrum of the Sun times the Lagrange
/// polynomial of the node. For Gauss–Legendre nodes `tⱼ` with weights `gⱼ`, that
/// polynomial is `gⱼ Σₖ (k + ½) Pₖ(tⱼ) Pₖ(t)`.
fn node_weights(lower: Nanometers, upper: Nanometers) -> Result<Vec<f64>> {
    let solar = SolarMoments::shared()?;
    let [from, to, whole] = [lower.value(), upper.value(), BAND_NM[1]].map(|end| solar.up_to(end));
    Ok(gauss_unit_interval(BAND_NODES)?
        .into_iter()
        .map(|(x, weight)| {
            let node = legendre(2.0 * x - 1.0);
            let sum: f64 = (0..BAND_NODES)
                .map(|k| (2 * k + 1) as f64 * node[k] * (to[k] - from[k]))
                .sum();
            weight * sum / whole[0]
        })
        .collect())
}

/// Integrals of the solar photon spectrum times each Legendre polynomial.
struct SolarMoments {
    /// From the start of the band to each wavelength of the solar table.
    at_samples: Vec<[f64; BAND_NODES]>,
    cell_rule: Vec<(f64, f64)>,
}

impl SolarMoments {
    fn shared() -> Result<&'static Self> {
        static SHARED: OnceLock<SolarMoments> = OnceLock::new();
        if let Some(shared) = SHARED.get() {
            return Ok(shared);
        }
        let mut moments = Self {
            at_samples: vec![[0.0; BAND_NODES]],
            cell_rule: gauss_unit_interval(3)?,
        };
        for &sample in &bundled_solar_spectrum().xs_raw()[1..] {
            moments.at_samples.push(moments.up_to(sample));
        }
        Ok(SHARED.get_or_init(|| moments))
    }

    /// From the start of the band to `end`, with straight lines between the samples.
    fn up_to(&self, end: f64) -> [f64; BAND_NODES] {
        let sun = bundled_solar_spectrum();
        let (xs, ys) = (sun.xs_raw(), sun.ys_raw());
        let cell = xs.partition_point(|&x| x < end).max(1) - 1;
        let (start, width) = (xs[cell], end - xs[cell]);
        let slope = (ys[cell + 1] - ys[cell]) / (xs[cell + 1] - start);
        let mut moments = self.at_samples[cell];
        for &(s, weight) in &self.cell_rule {
            let step = width * s;
            let photons = width * weight * (ys[cell] + slope * step) * (start + step);
            for (moment, p) in moments
                .iter_mut()
                .zip(legendre(band_position(start + step)))
            {
                *moment += photons * p;
            }
        }
        moments
    }
}

/// Wavelength in nm as a position between −1 and 1 across the band.
fn band_position(wavelength: f64) -> f64 {
    let [low, high] = BAND_NM;
    2.0 * (wavelength - low) / (high - low) - 1.0
}

/// Legendre polynomials of degree `0..BAND_NODES`.
fn legendre(t: f64) -> [f64; BAND_NODES] {
    let mut p = [1.0; BAND_NODES];
    p[1] = t;
    for k in 1..BAND_NODES - 1 {
        let n = k as f64;
        p[k + 1] = ((2.0 * n + 1.0) * t * p[k] - n * p[k - 1]) / (n + 1.0);
    }
    p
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

/// First-order radiance towards `view` for each harmonic of the sky, at azimuth zero.
///
/// Integrates over the zenith distance and azimuth of the incoming light. Cubic
/// substitutions gather the nodes around the line of sight, where the aerosol
/// phase function peaks.
fn scattering_kernel(
    lines: &[Line],
    view: f64,
    airmass: fn(f64) -> f64,
    zenith_rule: &[(f64, f64)],
    azimuth_rule: &[(f64, f64)],
) -> [f64; TERMS] {
    let phase_grid = mie_phase_grid();
    let view_airmass = airmass(view);
    let (view_sin, view_cos) = view.sin_cos();
    let mut kernel = [0.0; TERMS];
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
            let mut orders = [0.0; ORDERS];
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
                for (order, turn) in orders.iter_mut().zip(turns(azimuth)) {
                    *order += solid_angle * scattering * turn[0];
                }
            }
            let polar = polar_parts(source_cos);
            for l in 0..=DEGREE {
                for (m, order) in orders.iter().enumerate().take(l + 1) {
                    kernel[term(l, m)] += polar[term(l, m)] * order;
                }
            }
        }
    }
    kernel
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
