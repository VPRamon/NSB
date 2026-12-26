// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Experimental plane-parallel scalar multiple scattering, opt-in only.
//!
//! Horizontal vectors look toward sky sources; photon propagation is opposite.
//! The top boundary has only supplied celestial illumination. The black ground
//! supplies no upward light. Both hemispheres participate in internal transport.
//! Siderust owns all extinction/scattering coefficients; Optica owns the phases.
//! No surface reflection, emission, polarization, refraction or spherical Earth.
//!
//! This monochromatic product-ordinate solver is for smoothly varying skies.
//! Point samples of discontinuous HEALPix pixels do not establish conservative
//! HEALPix convergence or scientific admission of a Starlight product.

use super::single::{self, AerosolPhase, IncidentSky, SkyCoverage};
use crate::units::qtty::{Degrees, Nanometers, Radian, Radians};
use crate::units::radiometry::PhotonsPerSquareCentimeterNanosecondSteradianNanometer as Radiance;
use crate::{NsbError, Result};
use rayon::prelude::*;
use siderust::atmosphere::LayeredAtmosphere;
use siderust::coordinates::spherical::direction::Horizontal;
use siderust::optica::phase::{PhaseFunction, RayleighPhaseFunction};
use std::f64::consts::TAU;

mod angular;
/// Native-bin HEALPix illumination with independently refined boundary cells.
pub mod starlight;

const WORK_LIMIT: usize = 250_000_000;
const MEMORY_LIMIT: usize = 16 * 1024 * 1024;
/// Memory for the directions that share a solve, besides the workspace of its field.
const VIEW_MEMORY_LIMIT: usize = 64 * 1024 * 1024;
/// Products of an advance of the directions from which other threads are worth waking.
const PARALLEL_WORK: usize = 500_000;
/// Cost of a phase evaluation, in products.
const PHASE_WORK: usize = 50;
/// Angular and vertical refinement of the base, angular, vertical and joint grids.
const GRIDS: [(usize, usize); 4] = [(1, 1), (2, 1), (1, 2), (2, 2)];

/// Bounded four-resolution configuration for smooth-sky spectral transport.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MultipleScatteringSettings {
    /// Gauss nodes per positive zenith-cosine hemisphere.
    pub mu_nodes: usize,
    /// Equally spaced azimuth nodes.
    pub azimuth_nodes: usize,
    /// Equal-height cells within each upstream homogeneous layer.
    pub cells_per_layer: usize,
    /// Maximum number of physical scattering events accumulated.
    pub max_orders: usize,
    /// Relative angular-grid refinement threshold.
    pub angular_tolerance: f64,
    /// Relative vertical-grid refinement threshold.
    pub vertical_tolerance: f64,
    /// Relative rigorously bounded scattering-order tail threshold.
    pub order_tolerance: f64,
    /// Absolute convergence threshold in spectral photon radiance.
    pub absolute_tolerance: Radiance,
}
impl Default for MultipleScatteringSettings {
    fn default() -> Self {
        Self {
            mu_nodes: 4,
            azimuth_nodes: 8,
            cells_per_layer: 8,
            max_orders: 48,
            angular_tolerance: 2e-3,
            vertical_tolerance: 2e-3,
            order_tolerance: 1e-5,
            absolute_tolerance: Radiance::new(1e-12),
        }
    }
}

/// Resolution change and scattering-order tail diagnostics are not physical
/// accuracy or observational uncertainty claims.
#[derive(Debug, Clone, PartialEq)]
pub struct MultipleScatteringConvergence {
    /// Final positive-cosine and azimuth orders, respectively.
    pub angular_nodes: [usize; 2],
    /// Final numerical subcells per Siderust optical layer.
    pub cells_per_layer: usize,
    /// Scattering orders included in the accepted result.
    pub orders: usize,
    /// Largest single/higher-order angular-only change.
    pub angular_change: Radiance,
    /// Largest single/higher-order vertical-only change.
    pub vertical_change: Radiance,
    /// Discrete angular operator Neumann-tail bound in radiance units.
    pub order_tail_bound: Radiance,
    /// Upper bound on the discrete scattering operator norm.
    pub contraction_bound: f64,
    /// Signed (outgoing plus absorbed minus incident) hemispheric photon flux,
    /// divided by incident flux. Includes finite-cell/angular/order errors;
    /// zero for a dark sky. This is not physical uncertainty or an error bound.
    pub flux_balance_relative: f64,
    /// Four diffuse-grid runs in conservative computational work units.
    /// Native-bin adapters additionally charge their boundary and spectral plan.
    pub planned_work: usize,
}
/// Immutable source-separated monochromatic ground-observer transport result.
#[derive(Debug, Clone)]
pub struct MultipleScattering {
    /// Exactly unscattered transmitted top-boundary radiance.
    pub direct: Radiance,
    /// Ground contribution from exactly one scattering event.
    pub single: Radiance,
    /// Sum of second and subsequent scattering-order contributions.
    pub higher_orders: Radiance,
    /// Sum of first and higher scattering orders.
    pub total_scattered: Radiance,
    /// Direct radiance plus all computed scattered radiance.
    pub total: Radiance,
    /// Physical/model/source uncertainty is not available.
    pub uncertainty: Option<Radiance>,
    /// Original top-of-atmosphere source identity and coverage.
    pub source: SkyCoverage,
    /// Original layered optical medium, as supplied by Siderust.
    pub atmosphere: LayeredAtmosphere,
    /// Original Optica aerosol scattering phase law.
    pub aerosol_phase: AerosolPhase,
    /// Requested vacuum wavelength.
    pub wavelength: Nanometers,
    /// Original observer viewing direction in local Horizontal coordinates.
    pub view: Horizontal,
    /// Validated numerical settings.
    pub settings: MultipleScatteringSettings,
    /// Numerical discretization and scattering-order diagnostics.
    pub convergence: MultipleScatteringConvergence,
}
impl MultipleScattering {
    /// Experimental model identity, not an empirical accuracy or admission claim.
    pub const MODEL: &'static str = "nsb-plane-parallel-scalar-multiple-sos-v0-experimental";
}

#[derive(Clone, Copy)]
struct Cell {
    depth: f64,
    extinction: f64,
    rayleigh: f64,
    aerosol: f64,
}
#[derive(Clone, Copy)]
struct Direction {
    mu: f64,
    vector: [f64; 3],
    weight: f64,
    incoming: f64,
}
// Evaluation-local boundary traversal. A visitor permits fallible, constant-space
// source projection without storing the refined sky. Traversal order is part of
// reproducibility: each solve visits cells in increasing HEALPix RING index.
trait IncidentBoundary {
    fn visit(&self, visitor: &mut dyn FnMut(Direction) -> Result<()>) -> Result<()>;
    fn project(&self, _context: BoundaryProjection<'_>) -> Result<Option<(f64, f64, f64)>> {
        Ok(None)
    }
}
struct BoundaryProjection<'a> {
    cells: &'a [Cell],
    dirs: &'a [Direction],
    w: Nanometers,
    phase: &'a AerosolPhase,
    sources: &'a mut [f64],
    views: &'a mut [View],
}

#[derive(Clone, Copy, Default)]
struct Solution {
    first: f64,
    higher: f64,
    orders: usize,
    bound: f64,
    contraction: f64,
    flux_balance: f64,
}

/// One requested direction during a solve. The field inside the atmosphere does not
/// depend on it, so a single field serves every direction.
struct View {
    /// Position in the list of requested directions.
    index: usize,
    /// Local unit vector towards the sky.
    vector: [f64; 3],
    /// Phase between the observer and each internal direction, times its weight.
    ray: Vec<f64>,
    aer: Vec<f64>,
    /// Largest ground radiance of a field with unit norm, which scales the order tail.
    gain: f64,
    /// Source of the current order towards the observer in each cell.
    sources: Vec<f64>,
    first: f64,
    higher: f64,
    outcome: Option<Result<Solution>>,
}
impl View {
    fn new(index: usize, direction: Horizontal, cells: usize) -> Self {
        Self {
            index,
            vector: toward(direction),
            ray: Vec::new(),
            aer: Vec::new(),
            gain: 0.0,
            sources: vec![0.0; cells],
            first: 0.0,
            higher: 0.0,
            outcome: None,
        }
    }

    /// Samples the phase towards the observer. Returns its Rayleigh and aerosol norms.
    fn sample_phase(
        &mut self,
        w: Nanometers,
        phase: &AerosolPhase,
        dirs: &[Direction],
    ) -> Result<[f64; 2]> {
        self.ray.reserve_exact(dirs.len());
        self.aer.reserve_exact(dirs.len());
        for d in dirs {
            let p = phase_pair(w, phase, self.vector, d.vector)?;
            self.ray.push(p[0] * d.weight);
            self.aer.push(p[1] * d.weight);
        }
        Ok([self.ray.iter().sum(), self.aer.iter().sum()])
    }

    /// Scatters a field towards the observer in every cell.
    fn scatter(&mut self, cells: &[Cell], field: &[f64]) {
        let fields = field.chunks_exact(self.ray.len());
        for ((source, cell), field) in self.sources.iter_mut().zip(cells).zip(fields) {
            let mut ray = 0.0;
            let mut aer = 0.0;
            for ((r, a), x) in self.ray.iter().zip(&self.aer).zip(field) {
                ray += r * x;
                aer += a * x;
            }
            *source = cell.rayleigh * ray + cell.aerosol * aer;
        }
    }

    /// Ground radiance of the current sources.
    fn ground(&self, cells: &[Cell]) -> Result<f64> {
        let mut ground = 0.0;
        for (cell, &source) in cells.iter().zip(&self.sources).rev() {
            let source = nonnegative(source, "ground-view source")?;
            let distance = if cell.extinction > 0.0 {
                cell.depth / cell.extinction / self.vector[2]
            } else {
                0.0
            };
            ground = nonnegative(
                step(ground, source, *cell, distance),
                "ground diffuse radiance",
            )?;
        }
        Ok(ground)
    }

    /// Advances every direction without an outcome. `work` is the cost of each one, in
    /// products. A short advance costs less in this thread than waking the others.
    fn advance(
        views: &mut [Self],
        work: usize,
        update: impl Fn(&mut Self) -> Result<Option<Solution>> + Sync,
    ) {
        let run = |view: &mut Self| {
            if view.outcome.is_none() {
                view.outcome = update(view).transpose();
            }
        };
        if views.len().saturating_mul(work) < PARALLEL_WORK {
            views.iter_mut().for_each(run);
        } else {
            views.par_iter_mut().for_each(run);
        }
    }
}

/// Local unit vector towards a direction of the sky.
fn toward(direction: Horizontal) -> [f64; 3] {
    let mu = direction.alt().to::<Radian>().sin();
    let az = direction.az().to::<Radian>().value();
    let transverse = (1.0 - mu * mu).sqrt();
    [transverse * az.cos(), transverse * az.sin(), mu]
}

fn invalid(s: &str) -> NsbError {
    NsbError::OutOfRange(s.into())
}
fn nonnegative(x: f64, what: &str) -> Result<f64> {
    if x.is_finite() && x >= 0.0 {
        Ok(x)
    } else {
        Err(invalid(&format!("{what} is negative or nonfinite")))
    }
}
fn product(xs: &[usize]) -> Result<usize> {
    xs.iter().try_fold(1usize, |x, y| {
        x.checked_mul(*y)
            .ok_or_else(|| invalid("work size overflow"))
    })
}
// Conservative requested heap-buffer bytes, excluding immutable source maps,
// returned metadata and allocator overhead. Streaming has no boundary-sized
// allocation. Six field planes cover weighted-norm construction, including
// replacement of its previous best weight before that allocation is dropped.
fn workspace_bytes(directions: usize, cells: usize) -> Result<usize> {
    [
        product(&[2, directions, directions, std::mem::size_of::<f64>()])?,
        product(&[6, directions, cells, std::mem::size_of::<f64>()])?,
        product(&[directions, std::mem::size_of::<Direction>()])?,
        product(&[2, directions, std::mem::size_of::<f64>()])?,
        product(&[cells, std::mem::size_of::<Cell>()])?,
        product(&[2, cells, std::mem::size_of::<f64>()])?,
        // Concurrent 64-node wavelength and 16-node cosine rules.
        product(&[80, std::mem::size_of::<(f64, f64)>()])?,
    ]
    .into_iter()
    .try_fold(0usize, |sum, bytes| {
        sum.checked_add(bytes)
            .ok_or_else(|| invalid("temporary workspace byte sum overflow"))
    })
}
/// Bytes that each direction adds to a solve on the finest grid.
fn view_bytes(layers: usize, s: MultipleScatteringSettings) -> Result<usize> {
    let rows = product(&[
        2,
        8,
        s.mu_nodes,
        s.azimuth_nodes,
        std::mem::size_of::<f64>(),
    ])?;
    let sources = product(&[2, layers, s.cells_per_layer, std::mem::size_of::<f64>()])?;
    Ok(rows + sources + std::mem::size_of::<View>())
}
fn preflight(layers: usize, s: MultipleScatteringSettings) -> Result<usize> {
    preflight_limit(layers, s, WORK_LIMIT)
}
fn projected_preflight(layers: usize, s: MultipleScatteringSettings) -> Result<usize> {
    preflight_limit(layers, s, 1_000_000_000)
}
fn preflight_limit(layers: usize, s: MultipleScatteringSettings, limit: usize) -> Result<usize> {
    if !(1..=16).contains(&layers)
        || !(2..=16).contains(&s.mu_nodes)
        || !(4..=64).contains(&s.azimuth_nodes)
        || !(2..=64).contains(&s.cells_per_layer)
        || !(2..=128).contains(&s.max_orders)
        || !s.angular_tolerance.is_finite()
        || !(0.0..=0.05).contains(&s.angular_tolerance)
        || s.angular_tolerance == 0.0
        || !s.vertical_tolerance.is_finite()
        || !(0.0..=0.05).contains(&s.vertical_tolerance)
        || s.vertical_tolerance == 0.0
        || !s.order_tolerance.is_finite()
        || !(0.0..=0.01).contains(&s.order_tolerance)
        || s.order_tolerance == 0.0
        || !s.absolute_tolerance.value().is_finite()
        || !(0.0..=1e-10).contains(&s.absolute_tolerance.value())
    {
        return Err(invalid("unsupported multiple-scattering configuration"));
    }
    let mut work = 0usize;
    for (a, z) in GRIDS {
        let n = product(&[2, s.mu_nodes, s.azimuth_nodes, a, a])?;
        let cells = product(&[layers, s.cells_per_layer, z])?;
        work = work
            .checked_add(angular::plan_work(
                n,
                cells,
                s.azimuth_nodes * a,
                s.max_orders,
            )?)
            .ok_or_else(|| invalid("full refinement work overflow"))?;
        if angular::workspace(n, cells, s.azimuth_nodes * a)? > MEMORY_LIMIT {
            return Err(invalid(
                "temporary multiple-scattering memory exceeds 16 MiB",
            ));
        }
    }
    if work > limit {
        return Err(invalid(&format!(
            "multiple-scattering work {work} exceeds limit {limit} units"
        )));
    }
    Ok(work)
}
fn column(atm: &LayeredAtmosphere, w: Nanometers, split: usize) -> Result<Vec<Cell>> {
    let edges = atm.edges();
    let mut cells = Vec::with_capacity((edges.len() - 1) * split);
    for edge in edges.windows(2) {
        let length = (edge[1] - edge[0]).value();
        if !length.is_finite() || length <= 0.0 {
            return Err(invalid("nonpositive upstream layer height"));
        }
        let o = atm
            .coefficients(w, edge[0])
            .map_err(|e| invalid(&format!("Siderust coefficients: {e}")))?;
        let tau = atm
            .vertical_optical_depth(w, edge[0], edge[1])
            .map_err(|e| invalid(&format!("Siderust optical depth: {e}")))?
            .extinction()
            .value();
        let ext = nonnegative(tau / length, "total extinction")?;
        let ray = nonnegative(o.rayleigh().sigma_s.value(), "Rayleigh coefficient")?;
        let aer = nonnegative(o.aerosol().sigma_s.value(), "aerosol coefficient")?;
        if ray + aer > ext * (1.0 + 1e-10) {
            return Err(invalid("upstream scattering exceeds total extinction"));
        }
        cells.extend(std::iter::repeat_n(
            Cell {
                depth: tau / split as f64,
                extinction: ext,
                rayleigh: ray,
                aerosol: aer,
            },
            split,
        ));
    }
    Ok(cells)
}
fn ordinates(
    sky: &impl IncidentSky,
    w: Nanometers,
    nmu: usize,
    nphi: usize,
    sample_boundary: bool,
) -> Result<Vec<Direction>> {
    let mut result = Vec::with_capacity(2 * nmu * nphi);
    for sign in [1.0, -1.0] {
        for (mu, weight) in single::quadrature::gauss(nmu)? {
            for p in 0..nphi {
                let az = TAU * p as f64 / nphi as f64;
                let incident = if sign > 0.0 && sample_boundary {
                    nonnegative(
                        sky.radiance(
                            w,
                            Horizontal::new(
                                Degrees::new(mu.asin().to_degrees()),
                                Degrees::new(az.to_degrees()),
                            ),
                        )?
                        .value(),
                        "incident angular radiance",
                    )?
                } else {
                    0.0
                };
                let r = (1.0 - mu * mu).sqrt();
                result.push(Direction {
                    mu: sign * mu,
                    vector: [r * az.cos(), r * az.sin(), sign * mu],
                    weight: weight * TAU / nphi as f64,
                    incoming: incident,
                });
            }
        }
    }
    Ok(result)
}
fn phase_pair(w: Nanometers, p: &AerosolPhase, a: [f64; 3], b: [f64; 3]) -> Result<[f64; 2]> {
    let cos = (a[0] * b[0] + a[1] * b[1] + a[2] * b[2]).clamp(-1.0, 1.0);
    let angle = Radians::new(cos.acos());
    Ok([
        nonnegative(
            RayleighPhaseFunction.phase(w, angle).value(),
            "Rayleigh phase",
        )?,
        nonnegative(p.density(w, angle)?, "aerosol phase")?,
    ])
}
fn step(incoming: f64, source: f64, cell: Cell, distance: f64) -> f64 {
    let optical = cell.extinction * distance;
    let integrated = if cell.extinction > 0.0 {
        source / cell.extinction * -(-optical).exp_m1()
    } else {
        source * distance
    };
    incoming * (-optical).exp() + integrated
}
// Exact absorption of a formal constant-source cell field, integrated over
// height. Source iteration itself uses midpoint fields, so flux closure is a
// separate discretization diagnostic and need not be identically zero.
fn absorbed_in_cell(incoming: f64, source: f64, cell: Cell, mu: f64) -> f64 {
    let absorption = (cell.extinction - cell.rayleigh - cell.aerosol).max(0.0);
    if absorption == 0.0 {
        return 0.0;
    }
    let delta = cell.depth / mu.abs();
    let source_weight = if delta < 1e-3 {
        delta * (0.5 + delta * (-1.0 / 6.0 + delta * (1.0 / 24.0 - delta / 120.0)))
    } else {
        1.0 + (-delta).exp_m1() / delta
    };
    let mean = incoming * (1.0 - source_weight) + source / cell.extinction * source_weight;
    absorption * (cell.depth / cell.extinction) * mean
}

fn boundary_flux(cells: &[Cell], boundary: &[Direction]) -> Result<(f64, f64, f64)> {
    let mut incident = 0.0;
    let mut ground = 0.0;
    let mut absorbed = 0.0;
    for d in boundary.iter().filter(|d| d.mu > 0.0) {
        incident = nonnegative(
            incident + d.weight * d.mu * d.incoming,
            "incident photon flux",
        )?;
        let mut incoming = d.incoming;
        for cell in cells.iter().rev() {
            if cell.extinction > 0.0 {
                let albedo = ((cell.rayleigh + cell.aerosol) / cell.extinction).min(1.0);
                let fraction = -(-cell.depth / d.mu).exp_m1();
                absorbed = nonnegative(
                    absorbed + d.weight * d.mu * incoming * (1.0 - albedo) * fraction,
                    "absorbed direct flux",
                )?;
                incoming *= (-cell.depth / d.mu).exp();
            }
        }
        ground = nonnegative(ground + d.weight * d.mu * incoming, "direct ground flux")?;
    }
    Ok((incident, ground, absorbed))
}

/// Solves one grid once and reads it in every requested direction.
///
/// The outer error means that the field has no solution. Each direction has its own phase
/// audit and stopping order, so its result does not depend on the others.
fn solve(
    atm: &LayeredAtmosphere,
    phase: &AerosolPhase,
    sky: &impl IncidentSky,
    w: Nanometers,
    directions: &[Horizontal],
    s: MultipleScatteringSettings,
    resolution: (usize, usize, Option<&dyn IncidentBoundary>),
) -> Result<Vec<Result<Solution>>> {
    let (a, z, boundary) = resolution;
    let cells = column(atm, w, s.cells_per_layer * z)?;
    let dirs = ordinates(
        sky,
        w,
        s.mu_nodes * a,
        s.azimuth_nodes * a,
        boundary.is_none(),
    )?;
    let (n, m) = (dirs.len(), cells.len());
    let (mut incident_flux, mut direct_flux, mut absorbed_flux) = if boundary.is_none() {
        boundary_flux(&cells, &dirs)?
    } else {
        (0.0, 0.0, 0.0)
    };
    let mut diffuse_flux = 0.0;
    let has_ray = cells.iter().any(|c| c.rayleigh > 0.0);
    let has_aer = cells.iter().any(|c| c.aerosol > 0.0);
    let (operator, minima, maxima) = angular::Operator::new(&dirs, s.azimuth_nodes * a, w, phase)?;
    let mut max_norm = 0.0_f64;
    let mut min_norm = f64::INFINITY;
    for (enabled, c) in [(has_ray, 0), (has_aer, 1)] {
        if enabled {
            max_norm = max_norm.max(maxima[c]);
            min_norm = min_norm.min(minima[c]);
        }
    }
    let phase_tolerance = s.angular_tolerance.min(1e-3);
    if (has_ray || has_aer)
        && (min_norm < 1.0 - phase_tolerance || max_norm > 1.0 + phase_tolerance)
    {
        return Err(invalid(
            "full-sphere scattering phase quadrature is under-resolved",
        ));
    }
    let omega = cells.iter().fold(0.0f64, |acc, c| {
        if c.extinction > 0.0 {
            acc.max((c.rayleigh + c.aerosol) / c.extinction)
        } else {
            acc
        }
    });
    let tau: f64 = cells.iter().map(|c| c.depth).sum();
    let min_mu = dirs.iter().fold(1.0f64, |v, d| v.min(d.mu.abs()));
    let unweighted = omega * max_norm * -(-tau / min_mu).exp_m1();
    let (norm_weight, contraction) = if unweighted < 0.95 {
        (None, unweighted)
    } else {
        let (weight, q) = angular::weighted_norm(&operator, &cells, &dirs)?;
        (Some(weight), q)
    };
    let mut views: Vec<_> = directions
        .iter()
        .enumerate()
        .map(|(index, &direction)| View::new(index, direction, m))
        .collect();
    View::advance(&mut views, n * PHASE_WORK, |view| {
        let norms = view.sample_phase(w, phase, &dirs)?;
        let mut view_norm = 0.0_f64;
        for (active, norm) in [(has_ray, norms[0]), (has_aer, norms[1])] {
            if active {
                if (norm - 1.0).abs() > phase_tolerance {
                    return Err(invalid(
                        "ground-view scattering phase quadrature is under-resolved",
                    ));
                }
                view_norm = view_norm.max(norm);
            }
        }
        view.gain = if let Some(weight) = &norm_weight {
            view.scatter(&cells, weight);
            let gain = view.ground(&cells)?;
            view.sources.fill(0.0);
            gain
        } else {
            omega * view_norm * -(-tau / view.vector[2]).exp_m1()
        };
        Ok(None)
    });
    if views.iter().all(|view| view.outcome.is_some()) {
        return Ok(outcomes(views));
    }
    // Unscattered boundary field at finite-cell midpoints; upward order 0 = 0.
    let mut current = vec![0.0; m * n];
    for (i, d) in dirs.iter().enumerate() {
        if d.mu > 0.0 {
            let mut above = 0.0;
            for j in (0..m).rev() {
                current[j * n + i] = d.incoming * (-(above + cells[j].depth * 0.5) / d.mu).exp();
                above += cells[j].depth;
            }
        }
    }
    let mut next = vec![0.0; m * n];
    let mut sources = vec![0.0; m * n];
    if let Some(boundary) = boundary {
        if let Some(flux) = boundary.project(BoundaryProjection {
            cells: &cells,
            dirs: &dirs,
            w,
            phase,
            sources: &mut sources,
            views: &mut views,
        })? {
            incident_flux = flux.0;
            direct_flux = flux.1;
            absorbed_flux = flux.2;
        } else {
            let mut factors = vec![0.0; m];
            boundary.visit(&mut |d| {
                // Fuse direct-flux accounting with source projection so the streamed
                // HEALPix geometry and parent lookup are needed only once per solve.
                let flux = boundary_flux(&cells, std::slice::from_ref(&d))?;
                incident_flux = nonnegative(incident_flux + flux.0, "incident photon flux")?;
                direct_flux = nonnegative(direct_flux + flux.1, "direct ground flux")?;
                absorbed_flux = nonnegative(absorbed_flux + flux.2, "absorbed direct flux")?;
                let mut above = 0.0;
                for j in (0..m).rev() {
                    factors[j] =
                        d.incoming * d.weight * (-(above + 0.5 * cells[j].depth) / d.mu).exp();
                    above += cells[j].depth;
                }
                for (i, out) in dirs.iter().enumerate() {
                    let pair = phase_pair(w, phase, out.vector, d.vector)?;
                    for (j, cell) in cells.iter().enumerate() {
                        sources[j * n + i] +=
                            factors[j] * (cell.rayleigh * pair[0] + cell.aerosol * pair[1]);
                    }
                }
                for view in &mut views {
                    let pair = phase_pair(w, phase, view.vector, d.vector)?;
                    for (j, cell) in cells.iter().enumerate() {
                        view.sources[j] +=
                            factors[j] * (cell.rayleigh * pair[0] + cell.aerosol * pair[1]);
                    }
                }
                Ok(())
            })?;
        }
    }
    for order in 1..=s.max_orders {
        if order != 1 || boundary.is_none() {
            for (j, cell) in cells.iter().enumerate() {
                operator.apply(
                    &current[j * n..(j + 1) * n],
                    &mut sources[j * n..(j + 1) * n],
                    *cell,
                )?;
            }
        }
        for (i, dir) in dirs.iter().enumerate() {
            let mut incoming = 0.0;
            if dir.mu > 0.0 {
                for j in (0..m).rev() {
                    // Geometric cell length recovered from upstream tau/ext.
                    let distance = if cells[j].extinction > 0.0 {
                        cells[j].depth / cells[j].extinction / dir.mu
                    } else {
                        0.0
                    };
                    next[j * n + i] = nonnegative(
                        step(incoming, sources[j * n + i], cells[j], distance * 0.5),
                        "downward radiance",
                    )?;
                    absorbed_flux = nonnegative(
                        absorbed_flux
                            + dir.weight
                                * absorbed_in_cell(incoming, sources[j * n + i], cells[j], dir.mu),
                        "absorbed diffuse flux",
                    )?;
                    incoming = step(incoming, sources[j * n + i], cells[j], distance);
                }
            } else {
                for j in 0..m {
                    let distance = if cells[j].extinction > 0.0 {
                        cells[j].depth / cells[j].extinction / -dir.mu
                    } else {
                        0.0
                    };
                    next[j * n + i] = nonnegative(
                        step(incoming, sources[j * n + i], cells[j], distance * 0.5),
                        "upward radiance",
                    )?;
                    absorbed_flux = nonnegative(
                        absorbed_flux
                            + dir.weight
                                * absorbed_in_cell(incoming, sources[j * n + i], cells[j], dir.mu),
                        "absorbed diffuse flux",
                    )?;
                    incoming = step(incoming, sources[j * n + i], cells[j], distance);
                }
            }
            diffuse_flux = nonnegative(
                diffuse_flux + dir.weight * dir.mu.abs() * incoming,
                "outgoing diffuse flux",
            )?;
        }
        let sup = if let Some(weight) = &norm_weight {
            next.iter()
                .zip(weight)
                .map(|(x, w)| x / w)
                .fold(0.0_f64, f64::max)
        } else {
            next.iter().copied().fold(0.0f64, f64::max)
        };
        let flux_balance = if incident_flux > 0.0 {
            (direct_flux + diffuse_flux + absorbed_flux - incident_flux) / incident_flux
        } else {
            0.0
        };
        let from_field = order != 1 || boundary.is_none();
        View::advance(&mut views, n * m, |view| {
            if from_field {
                view.scatter(&cells, &current);
            }
            let ground = view.ground(&cells)?;
            if order == 1 {
                view.first = ground;
            } else {
                view.higher = nonnegative(view.higher + ground, "higher-order radiance")?;
            }
            // The positive discrete operator has norm at most contraction.
            // Every omitted order is bounded by the geometric Neumann tail.
            let tail = (view.gain / (1.0 - contraction)) * sup;
            if !tail.is_finite() {
                return Err(invalid("multiple-scattering residual overflow"));
            }
            let accepted = tail
                <= s.absolute_tolerance.value() + s.order_tolerance * (view.first + view.higher);
            Ok(accepted.then_some(Solution {
                first: view.first,
                higher: view.higher,
                orders: order,
                bound: tail,
                contraction,
                flux_balance,
            }))
        });
        if views.iter().all(|view| view.outcome.is_some()) {
            break;
        }
        std::mem::swap(&mut current, &mut next);
    }
    Ok(outcomes(views))
}
fn outcomes(views: Vec<View>) -> Vec<Result<Solution>> {
    views
        .into_iter()
        .map(|view| {
            view.outcome.unwrap_or_else(|| {
                Err(NsbError::Unsupported(
                    "multiple scattering did not converge within the order budget".into(),
                ))
            })
        })
        .collect()
}
fn agrees(a: f64, b: f64, rel: f64, absolute: f64) -> bool {
    (a - b).abs() <= absolute + rel * a.abs().max(b.abs())
}

/// Adds a result to what one direction has so far. Its first error is final.
fn merge<T, U>(state: &mut Result<T>, next: Result<U>, add: impl FnOnce(&mut T, U)) {
    if let Ok(total) = state {
        match next {
            Ok(next) => add(total, next),
            Err(error) => *state = Err(error),
        }
    }
}

/// The result of a list with one direction.
pub(crate) fn only<T>(results: Vec<Result<T>>) -> Result<T> {
    results
        .into_iter()
        .next()
        .unwrap_or_else(|| Err(invalid("no direction was solved")))
}

/// Genuine successive-orders full-sphere scattering for a smooth spectral sky.
///
/// Computes four independent grid resolutions and fails unless angular,
/// vertical and scattering-order criteria all hold. No correction factor and
/// no double atmospheric extinction are introduced.
///
/// Use [`multiple_scattering_views`] for several directions of the same sky.
///
/// # Errors
///
/// Invalid medium/source/domain, numerical nonconvergence, quadrature aliasing,
/// arithmetic overflow, or resource exhaustion return explicit errors.
pub fn multiple_scattering(
    atmosphere: &LayeredAtmosphere,
    phase: &AerosolPhase,
    sky: &impl IncidentSky,
    wavelength: Nanometers,
    view: Horizontal,
    settings: MultipleScatteringSettings,
) -> Result<MultipleScattering> {
    only(multiple_scattering_views(
        atmosphere,
        phase,
        sky,
        wavelength,
        &[view],
        settings,
    )?)
}

/// Multiple scattering in many directions of the same sky, atmosphere and wavelength.
///
/// The light inside the atmosphere does not depend on the viewing direction, so it is
/// solved once and read in every direction. Entry `i` is what [`multiple_scattering`]
/// returns for `views[i]`, bit for bit, or its error: each direction keeps its own phase
/// audit, stopping order and convergence criteria.
///
/// The directions that share a field use at most 64 MiB. A longer list is solved in
/// groups, without any effect on the results.
///
/// # Errors
///
/// The call fails for what the directions share: settings outside the supported plan, or
/// a field without solution. An error that concerns one direction stays in its entry.
pub fn multiple_scattering_views(
    atmosphere: &LayeredAtmosphere,
    phase: &AerosolPhase,
    sky: &impl IncidentSky,
    wavelength: Nanometers,
    views: &[Horizontal],
    settings: MultipleScatteringSettings,
) -> Result<Vec<Result<MultipleScattering>>> {
    let layers = atmosphere.edges().len().saturating_sub(1);
    let planned_work = preflight(layers, settings)?;
    let mut results = Vec::with_capacity(views.len());
    for group in views.chunks((VIEW_MEMORY_LIMIT / view_bytes(layers, settings)?).max(1)) {
        results.extend(evaluate(
            atmosphere,
            phase,
            sky,
            wavelength,
            group,
            (settings, None),
            planned_work,
        )?);
    }
    Ok(results)
}

/// Solves the four grids for a group of directions, and accepts each direction by itself.
fn evaluate(
    atmosphere: &LayeredAtmosphere,
    phase: &AerosolPhase,
    sky: &impl IncidentSky,
    wavelength: Nanometers,
    views: &[Horizontal],
    configuration: (MultipleScatteringSettings, Option<&dyn IncidentBoundary>),
    planned_work: usize,
) -> Result<Vec<Result<MultipleScattering>>> {
    let (settings, boundary) = configuration;
    let mut found: Vec<_> = views
        .iter()
        .map(|&view| {
            let direct = single::direct_illumination(atmosphere, phase, sky, wavelength, view)?;
            Ok((direct, [Solution::default(); GRIDS.len()]))
        })
        .collect();
    for (k, (a, z)) in GRIDS.into_iter().enumerate() {
        if found.iter().all(Result::is_err) {
            break;
        }
        let solutions = solve(
            atmosphere,
            phase,
            sky,
            wavelength,
            views,
            settings,
            (a, z, boundary),
        )?;
        for (found, solution) in found.iter_mut().zip(solutions) {
            merge(found, solution, |(_, grids), solution| grids[k] = solution);
        }
    }
    let accept = |view, ((direct, source), grids): ((f64, SkyCoverage), _)| {
        let (joint, [angular_change, vertical_change]) = converged(grids, settings)?;
        let scattered = nonnegative(joint.first + joint.higher, "total scattering")?;
        let total = nonnegative(direct + scattered, "total ground radiance")?;
        Ok(MultipleScattering {
            direct: Radiance::new(direct),
            single: Radiance::new(joint.first),
            higher_orders: Radiance::new(joint.higher),
            total_scattered: Radiance::new(scattered),
            total: Radiance::new(total),
            uncertainty: None,
            source,
            atmosphere: atmosphere.clone(),
            aerosol_phase: phase.clone(),
            wavelength,
            view,
            settings,
            convergence: MultipleScatteringConvergence {
                angular_nodes: [settings.mu_nodes * 2, settings.azimuth_nodes * 2],
                cells_per_layer: settings.cells_per_layer * 2,
                orders: joint.orders,
                angular_change: Radiance::new(angular_change),
                vertical_change: Radiance::new(vertical_change),
                order_tail_bound: Radiance::new(joint.bound),
                contraction_bound: joint.contraction,
                flux_balance_relative: joint.flux_balance,
                planned_work,
            },
        })
    };
    Ok(views
        .iter()
        .zip(found)
        .map(|(&view, found)| accept(view, found?))
        .collect())
}

/// The joint grid and its angular and vertical changes, if all the grids agree.
fn converged(
    [base, angular, vertical, joint]: [Solution; GRIDS.len()],
    settings: MultipleScatteringSettings,
) -> Result<(Solution, [f64; 2])> {
    let absolute = settings.absolute_tolerance.value();
    for (a, b, rel) in [
        (base.first, angular.first, settings.angular_tolerance),
        (base.higher, angular.higher, settings.angular_tolerance),
        (vertical.first, joint.first, settings.angular_tolerance),
        (vertical.higher, joint.higher, settings.angular_tolerance),
        (base.first, vertical.first, settings.vertical_tolerance),
        (base.higher, vertical.higher, settings.vertical_tolerance),
        (angular.first, joint.first, settings.vertical_tolerance),
        (angular.higher, joint.higher, settings.vertical_tolerance),
    ] {
        if !agrees(a, b, rel, absolute) {
            return Err(NsbError::Unsupported(
                format!("multiple scattering angular or vertical grid did not converge: {a} versus {b}, relative threshold {rel}"),
            ));
        }
    }
    let change = |a: Solution| {
        (joint.first - a.first)
            .abs()
            .max((joint.higher - a.higher).abs())
    };
    Ok((joint, [change(vertical), change(angular)]))
}

#[cfg(test)]
mod tests;
