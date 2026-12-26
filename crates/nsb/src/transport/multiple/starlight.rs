// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Native-bin transport through a separately refined equal-area boundary grid.
//! Parent pixels remain constant radiance cells. Subdivision integrates their
//! transport kernels; it does not infer unmeasured subpixel stellar structure.
use super::*;
use crate::components::starlight::StarlightProvenance;
use crate::transport::single::starlight::{
    HealpixSettings, StarlightGeometry, StarlightSky, WavelengthSettings, WithinBinSpectrum,
};
use crate::units::radiometry::PhotonsPerSquareCentimeterNanosecondSteradian as BandRadiance;
use siderust::coordinates::frames::Galactic;
use siderust::healpix::{HealpixGrid, HealpixIndex, HealpixOrdering, Nside};

// A complete bin includes at least six monochromatic evaluations and three
// boundary resolutions. It has a distinct bounded plan from a single wavelength.
mod projection;

const BAND_WORK_LIMIT: usize = 4_000_000_000;
// The opt-in Fourier plan counts complex-transform scalar arithmetic explicitly;
// this is a separate contract, not a relaxation of the streamed pairwise guard.
const PROJECTED_BAND_WORK_LIMIT: usize = 32_000_000_000;

/// Experimental complete native-bin multiple scattering and retained provenance.
#[derive(Debug, Clone)]
pub struct StarlightMultipleScattering {
    /// Complete original native bin, with no extrapolation.
    pub band: [Nanometers; 2],
    /// Exact view's unattenuated containing-parent-pixel integral.
    pub toa: BandRadiance,
    /// Integrated unscattered radiance.
    pub direct: BandRadiance,
    /// Integrated exactly once-scattered radiance.
    pub single: BandRadiance,
    /// Integrated second and subsequent scattering orders.
    pub higher_orders: BandRadiance,
    /// Single plus higher orders.
    pub total_scattered: BandRadiance,
    /// Direct plus all computed scattered orders.
    pub total: BandRadiance,
    /// Physical/source uncertainty is unavailable.
    pub uncertainty: Option<BandRadiance>,
    /// Original checksum-bearing source identity; no admission change.
    pub source: SkyCoverage,
    /// Original dataset provenance.
    pub provenance: StarlightProvenance,
    /// Original Galactic HEALPix grid and ordering.
    pub grid: HealpixGrid,
    /// Actual observer and explicit TT/UT1 epochs.
    pub geometry: StarlightGeometry,
    /// Explicit within-bin density assumption.
    pub assumption: WithinBinSpectrum,
    /// Requested independent wavelength refinement.
    pub wavelength_settings: WavelengthSettings,
    /// Requested independent boundary-cell refinement.
    pub boundary_settings: HealpixSettings,
    /// Accepted wavelength quadrature order.
    pub wavelength_order: usize,
    /// Direct/single/higher changes from the last wavelength doubling.
    pub wavelength_change: [BandRadiance; 3],
    /// Accepted per-wavelength solutions with atmosphere, phase, view and settings.
    pub samples: Vec<MultipleScattering>,
    /// Accepted boundary NSIDE at each wavelength.
    pub boundary_nside: Vec<u32>,
    /// Latest boundary changes in single/higher spectral radiance, per wavelength.
    pub boundary_change: Vec<[Radiance; 2]>,
    /// Entire worst-case spectral, boundary and diffuse plan, charged up front.
    pub planned_work: usize,
}

fn grid(nside: u32) -> Result<HealpixGrid> {
    HealpixGrid::new(
        Nside::new(nside).map_err(|e| invalid(&e.to_string()))?,
        HealpixOrdering::Ring,
    )
    .map_err(|e| invalid(&e.to_string()))
}

struct HealpixBoundary<'a, 'map> {
    sky: &'a StarlightSky<'map>,
    nside: u32,
}
impl IncidentBoundary for HealpixBoundary<'_, '_> {
    fn visit(&self, visitor: &mut dyn FnMut(Direction) -> Result<()>) -> Result<()> {
        let sky = self.sky;
        let fine = grid(self.nside)?;
        let bin = sky
            .map
            .bin_edges_nm()
            .iter()
            .position(|e| f64::from(*e) == sky.band[0].value())
            .ok_or_else(|| invalid("missing native bin"))?;
        let width = (sky.band[1] - sky.band[0]).value();
        for i in 0..fine.npix() {
            let gal = fine
                .pixel_center::<Galactic>(HealpixIndex::new(i))
                .map_err(|e| invalid(&e.to_string()))?;
            let local: [f64; 3] = std::array::from_fn(|j| {
                sky.basis[j]
                    .iter()
                    .zip(gal.as_array())
                    .map(|(a, b)| a * b)
                    .sum()
            });
            if local[2] > 0.0 {
                let parent = sky
                    .map
                    .grid()
                    .direction_to_pixel(gal)
                    .map_err(|e| invalid(&e.to_string()))?;
                let incoming = sky.map.spectral_bin_at_index(parent, bin)?.value() / width;
                visitor(Direction {
                    mu: local[2],
                    vector: local,
                    weight: fine.pixel_area_sr(),
                    incoming,
                })?;
            }
        }
        Ok(())
    }
}

fn initial(sky: &StarlightSky<'_>, s: HealpixSettings) -> Result<u32> {
    if !sky.map.nside().is_power_of_two()
        || !s.subdivision.is_power_of_two()
        || s.subdivision > 64
        || !(2..=4).contains(&s.refinements)
        || !s.relative_tolerance.is_finite()
        || !(0.0..=1e-4).contains(&s.relative_tolerance)
        || s.relative_tolerance == 0.0
        || !s.absolute_tolerance.is_finite()
        || !(0.0..=1e-12).contains(&s.absolute_tolerance.value())
    {
        return Err(invalid(
            "unsupported multiple-scattering HEALPix boundary plan",
        ));
    }
    sky.map
        .nside()
        .checked_mul(s.subdivision)
        .ok_or_else(|| invalid("HEALPix boundary size overflow"))
}

/// Complete-bin FlatPhotonDensity transport, with separately refined native
/// HEALPix boundary kernels, diffuse angles, vertical cells, orders and wavelength.
///
/// Each hierarchical child carries its parent's mean radiance and exact solid angle.
/// Thus subdivision conserves each parent integral on the full sphere. The local
/// horizon clips this cell quadrature by center; its numerical error is included
/// in the independently tested boundary changes. The internal diffuse field uses
/// full-sphere ordinates, not the original HEALPix boundary or point sources.
///
/// # Errors
/// Rejects invalid settings, non-power-of-two native NSIDE, excessive work/memory,
/// incomplete wavelength/phase coverage and any unresolved convergence criterion.
/// Successive boundary changes are diagnostics, not certified error bounds.
pub fn starlight_multiple_scattering(
    atmosphere: &LayeredAtmosphere,
    phase: &AerosolPhase,
    sky: &StarlightSky<'_>,
    view: Horizontal,
    solver: MultipleScatteringSettings,
    angular: HealpixSettings,
    wavelength: WavelengthSettings,
) -> Result<StarlightMultipleScattering> {
    let plan = NativePlan {
        solver,
        angular,
        wavelength,
        projection: None,
    };
    only(integrate_native(atmosphere, phase, sky, &[view], plan)?).map(|r| r.0)
}

/// Independently refined positive boundary-kernel projection and Fourier solver.
#[derive(Debug, Clone, Copy)]
pub struct ProjectedSettings {
    /// Existing independent diffuse/vertical/order controls.
    pub solver: MultipleScatteringSettings,
    /// Original HEALPix boundary refinement controls.
    pub boundary: HealpixSettings,
    /// Original complete-bin wavelength controls.
    pub wavelength: WavelengthSettings,
    /// Base positive-cosine intervals; nodes cluster at horizon and zenith.
    pub kernel_mu: usize,
    /// Base periodic azimuth interpolation nodes, power of two.
    pub kernel_azimuth: usize,
}
/// Accepted opt-in transport with separately tested kernel interpolation.
#[derive(Debug, Clone)]
pub struct ProjectedStarlightMultipleScattering {
    /// Existing component-separated native-bin result and provenance.
    pub transport: StarlightMultipleScattering,
    /// Accepted kernel intervals/nodes (mu, azimuth).
    pub kernel_grid: [usize; 2],
    /// Per-wavelength mu-only and azimuth-only changes of single/higher radiance.
    pub kernel_changes: Vec<[[Radiance; 2]; 2]>,
    /// Conservative concurrently live requested numerical-buffer bound in bytes,
    /// including the directions that were solved together.
    pub workspace_bytes: usize,
}

/// Factorized boundary transport, retaining native source means and all sampled
/// azimuthal phase modes. Kernel interpolation, HEALPix boundary, diffuse angle,
/// height, order and wavelength convergence are separately required.
///
/// Use [`projected_starlight_multiple_scattering_views`] for several directions.
///
/// # Errors
/// Fails closed on invalid grids, memory/work excess, phase under-resolution,
/// lack of contraction or any unresolved refinement criterion.
pub fn projected_starlight_multiple_scattering(
    atmosphere: &LayeredAtmosphere,
    phase: &AerosolPhase,
    sky: &StarlightSky<'_>,
    view: Horizontal,
    settings: ProjectedSettings,
) -> Result<ProjectedStarlightMultipleScattering> {
    only(projected_starlight_multiple_scattering_views(
        atmosphere,
        phase,
        sky,
        &[view],
        settings,
    )?)
}

/// Factorized boundary transport in many directions of the same sky and bin.
///
/// The field of each wavelength and boundary resolution is solved once and read in every
/// direction. Entry `i` is what [`projected_starlight_multiple_scattering`] returns for
/// `views[i]`, bit for bit except `workspace_bytes`, or its error. Each direction keeps its
/// own convergence criteria, boundary NSIDE and wavelength order.
///
/// The directions that share a field use at most 64 MiB. A longer list is solved in
/// groups, without any effect on the radiances.
///
/// # Errors
/// The call fails for what the directions share: settings outside the supported plan, an
/// atmosphere or phase that does not cover the bin, or a field without solution. An error
/// that concerns one direction stays in its entry.
pub fn projected_starlight_multiple_scattering_views(
    atmosphere: &LayeredAtmosphere,
    phase: &AerosolPhase,
    sky: &StarlightSky<'_>,
    views: &[Horizontal],
    settings: ProjectedSettings,
) -> Result<Vec<Result<ProjectedStarlightMultipleScattering>>> {
    let plan = NativePlan {
        solver: settings.solver,
        angular: settings.boundary,
        wavelength: settings.wavelength,
        projection: Some([settings.kernel_mu, settings.kernel_azimuth]),
    };
    let results = integrate_native(atmosphere, phase, sky, views, plan)?;
    Ok(results
        .into_iter()
        .map(|result| {
            let (transport, kernel_changes, workspace_bytes) = result?;
            Ok(ProjectedStarlightMultipleScattering {
                transport,
                kernel_grid: [2 * settings.kernel_mu, 2 * settings.kernel_azimuth],
                kernel_changes,
                workspace_bytes,
            })
        })
        .collect())
}

struct NativePlan {
    solver: MultipleScatteringSettings,
    angular: HealpixSettings,
    wavelength: WavelengthSettings,
    projection: Option<[usize; 2]>,
}
type NativeResult = (StarlightMultipleScattering, Vec<[[Radiance; 2]; 2]>, usize);

/// Checked size of a complete-bin plan.
struct NativeBudget {
    first_nside: u32,
    /// Work of the four diffuse grids at one wavelength and boundary level.
    diffuse_work: usize,
    planned_work: usize,
    /// Workspace of a solve for one direction, and what each direction adds.
    workspace: usize,
    view_bytes: usize,
    /// Analytic phases do not depend on wavelength, so their kernels are kept.
    cache_phase: bool,
}
fn budget(
    atmosphere: &LayeredAtmosphere,
    phase: &AerosolPhase,
    sky: &StarlightSky<'_>,
    plan: &NativePlan,
) -> Result<NativeBudget> {
    let NativePlan {
        solver,
        angular,
        wavelength,
        projection,
    } = *plan;
    wavelength.validate()?;
    let n = wavelength.nodes;
    let refinements = wavelength.refinements;
    let first_nside = initial(sky, angular)?;
    let layers = atmosphere.edges().len().saturating_sub(1);
    let diffuse_work = if projection.is_some() {
        projected_preflight(layers, solver)?
    } else {
        preflight(layers, solver)?
    };
    let mut view_bytes = view_bytes(layers, solver)?;
    let mut workspace_bound = 0;
    let mut projection_temporary = 0usize;
    let mut retained_projection_bytes = 0usize;
    let mut scalar_work = 0usize;
    let mut geometry_work = 0usize;
    let cache_phase = projection.is_some()
        && matches!(
            phase,
            AerosolPhase::HenyeyGreenstein(_) | AerosolPhase::DoubleHenyeyGreenstein(_)
        );
    let mut phase_build_work = 0usize;
    let mut phase_cache_bytes = 0usize;
    if let Some([u, p]) = projection {
        validate_projection(u, p, solver)?;
        if cache_phase {
            for (grid, q) in [
                ([u, 2 * p], 4 * solver.mu_nodes + 1),
                ([2 * u, p], 4 * solver.mu_nodes + 1),
                ([2 * u, 2 * p], 6 * solver.mu_nodes + 1),
            ] {
                phase_build_work = phase_build_work
                    .checked_add(projection::phase_work(grid[0], grid[1], q)?)
                    .ok_or_else(|| invalid("phase cache work overflow"))?;
                phase_cache_bytes = phase_cache_bytes
                    .checked_add(projection::phase_bytes(grid[0], grid[1], q)?)
                    .ok_or_else(|| invalid("phase cache byte overflow"))?;
                view_bytes += product(&[
                    angular.refinements + 1,
                    grid[0] + 1,
                    std::mem::size_of::<[f64; 2]>(),
                ])?;
            }
        }
    }
    let mut nside = first_nside;
    for level in 0..=angular.refinements {
        let pixels = usize::try_from(grid(nside)?.npix()).map_err(|e| invalid(&e.to_string()))?;
        let mut work = if projection.is_some() {
            geometry_work = geometry_work
                .checked_add(product(&[pixels, 3, 64])?)
                .ok_or_else(|| invalid("projection geometry work overflow"))?;
            0
        } else {
            product(&[pixels, 4, 16])?
        };
        if let Some([u, p]) = projection {
            validate_projection(u, p, solver)?;
            let mass = product(&[
                (u + 1) * (2 * p) + (2 * u + 1) * p + (2 * u + 1) * (2 * p),
                8,
            ])?;
            retained_projection_bytes = retained_projection_bytes
                .checked_add(mass)
                .ok_or_else(|| invalid("projection memory overflow"))?;
        }
        for (a, z) in GRIDS {
            let dirs = product(&[2, solver.mu_nodes, solver.azimuth_nodes, a, a])?;
            let cells = product(&[layers, solver.cells_per_layer, z])?;
            let bytes = angular::workspace(dirs, cells, solver.azimuth_nodes * a)?;
            workspace_bound = workspace_bound.max(bytes);
            if let Some([u, p]) = projection {
                work = work
                    .checked_add(projection_work(
                        2 * u,
                        2 * p,
                        2 * solver.mu_nodes * a + 1,
                        cells,
                        cache_phase,
                    )?)
                    .ok_or_else(|| invalid("projection work overflow"))?;
            } else {
                work = work
                    .checked_add(product(&[2, pixels / 2, cells, dirs + 1])?)
                    .ok_or_else(|| invalid("boundary work overflow"))?;
            }
        }
        if let Some([u, p]) = projection {
            let cells = product(&[layers, solver.cells_per_layer, 2])?;
            let temporary = product(&[2 * u + 1, 2 * p, std::mem::size_of::<angular::Complex>()])?
                + product(&[cells, 2 * p + 2 * u + 1, 16])?
                + product(&[8, 2 * p, 16])?;
            projection_temporary = projection_temporary.max(temporary);
        }
        scalar_work = scalar_work
            .checked_add(work)
            .and_then(|v| v.checked_add(diffuse_work))
            .ok_or_else(|| invalid("spectral boundary work overflow"))?;
        if level < angular.refinements {
            nside = nside
                .checked_mul(2)
                .ok_or_else(|| invalid("boundary NSIDE overflow"))?;
        }
    }
    if let Some([u, p]) = projection {
        let cells = product(&[layers, solver.cells_per_layer, 2])?;
        let q = 4 * solver.mu_nodes + 1;
        for (mu, phi) in [(u, 2 * p), (2 * u, p)] {
            scalar_work = scalar_work
                .checked_add(projection_work(mu, phi, q, cells, cache_phase)?)
                .and_then(|x| {
                    x.checked_add(
                        angular::plan_work(
                            (q - 1) * solver.azimuth_nodes * 2,
                            cells,
                            solver.azimuth_nodes * 2,
                            solver.max_orders,
                        )
                        .ok()?,
                    )
                })
                .ok_or_else(|| invalid("projection diagnostic work overflow"))?;
        }
    }
    let calls = n * ((1 << (refinements + 1)) - 1);
    let wavelength_work: usize = (0..=refinements)
        .map(|i| {
            let o = n * (1 << i);
            64 * o * o.div_ceil(2)
        })
        .sum();
    let planned_work = scalar_work
        .checked_mul(calls)
        .and_then(|w| w.checked_add(geometry_work))
        .and_then(|w| w.checked_add(phase_build_work))
        .and_then(|w| w.checked_add(wavelength_work))
        .ok_or_else(|| invalid("complete-bin work overflow"))?;
    let work_limit = if projection.is_some() {
        PROJECTED_BAND_WORK_LIMIT
    } else {
        BAND_WORK_LIMIT
    };
    if planned_work > work_limit {
        return Err(invalid(
            &format!("complete-bin multiple-scattering plan requires {planned_work} work units, exceeds limit {work_limit}"),
        ));
    }
    workspace_bound = workspace_bound
        .checked_add(projection_temporary)
        .and_then(|x| x.checked_add(retained_projection_bytes))
        .and_then(|x| x.checked_add(phase_cache_bytes))
        .ok_or_else(|| invalid("projection workspace overflow"))?;
    if workspace_bound > MEMORY_LIMIT {
        return Err(invalid("projected transport workspace exceeds 16 MiB"));
    }
    Ok(NativeBudget {
        first_nside,
        diffuse_work,
        planned_work,
        workspace: workspace_bound,
        view_bytes,
        cache_phase,
    })
}

/// Refinement of one direction: its latest values, or its final outcome.
enum Progress<T, R> {
    Refining(T),
    Done(Result<R>),
}
impl<T, R> Progress<T, R> {
    fn next<U>(self, values: Result<U>, step: impl FnOnce(T, U) -> Self) -> Self {
        match (self, values) {
            (Self::Refining(old), Ok(new)) => step(old, new),
            (Self::Refining(_), Err(error)) => Self::Done(Err(error)),
            (done, _) => done,
        }
    }
    fn finish(self, unresolved: impl FnOnce(T) -> NsbError) -> Result<R> {
        match self {
            Self::Refining(last) => Err(unresolved(last)),
            Self::Done(result) => result,
        }
    }
    fn is_done(&self) -> bool {
        matches!(self, Self::Done(_))
    }
}

/// Latest boundary resolution of one direction at one wavelength.
struct BoundaryLevel {
    result: MultipleScattering,
    change: [f64; 2],
    passed: bool,
}

/// Accepted result of one direction at one wavelength.
struct Sample {
    result: MultipleScattering,
    nside: u32,
    boundary_change: [Radiance; 2],
    kernel_change: [[Radiance; 2]; 2],
}

/// Direct, single and higher-order bin integrals of one direction.
#[derive(Default)]
struct BandIntegral {
    components: [f64; 3],
    samples: Vec<Sample>,
}

/// One bin for the directions that fit in one workspace. They share every field.
struct NativeSolver<'a> {
    atmosphere: &'a LayeredAtmosphere,
    phase: &'a AerosolPhase,
    sky: &'a StarlightSky<'a>,
    views: &'a [Horizontal],
    plan: &'a NativePlan,
    budget: &'a NativeBudget,
    /// The two coarser kernel grids and the accepted one, for each boundary level.
    /// Empty when the boundary is streamed.
    projected: Vec<[projection::ProjectedBoundary; 3]>,
}
impl<'a> NativeSolver<'a> {
    fn new(
        atmosphere: &'a LayeredAtmosphere,
        phase: &'a AerosolPhase,
        sky: &'a StarlightSky<'a>,
        views: &'a [Horizontal],
        plan: &'a NativePlan,
        budget: &'a NativeBudget,
    ) -> Result<Self> {
        let mut projected = Vec::new();
        if let Some([u, p]) = plan.projection {
            let grids = [[u, 2 * p], [2 * u, p], [2 * u, 2 * p]];
            for level in 0..=plan.angular.refinements {
                let input = HealpixBoundary {
                    sky,
                    nside: budget.first_nside << level,
                };
                let [mu, azimuth, fine] =
                    grids.map(|[mu, phi]| projection::ProjectedBoundary::new(&input, mu, phi));
                projected.push([mu?, azimuth?, fine?]);
            }
            if budget.cache_phase {
                for k in 0..grids.len() {
                    let mut bank: Vec<_> =
                        projected.iter_mut().map(|level| &mut level[k]).collect();
                    projection::cache_phase(&mut bank, sky, phase, views, plan.solver, k == 2)?;
                }
            }
        }
        Ok(Self {
            atmosphere,
            phase,
            sky,
            views,
            plan,
            budget,
            projected,
        })
    }

    fn agrees(&self, a: [f64; 2], b: [f64; 2]) -> bool {
        let tolerance = self.plan.angular;
        a.into_iter().zip(b).all(|(a, b)| {
            agrees(
                a,
                b,
                tolerance.relative_tolerance,
                tolerance.absolute_tolerance.value(),
            )
        })
    }

    fn evaluate(&self, w: Nanometers, level: usize) -> Result<Vec<Result<MultipleScattering>>> {
        let streamed = HealpixBoundary {
            sky: self.sky,
            nside: self.budget.first_nside << level,
        };
        let boundary: &dyn IncidentBoundary = match self.projected.get(level) {
            Some(bank) => &bank[2],
            None => &streamed,
        };
        evaluate(
            self.atmosphere,
            self.phase,
            self.sky,
            w,
            self.views,
            (self.plan.solver, Some(boundary)),
            self.budget.diffuse_work,
        )
    }

    /// Refines the boundary at one wavelength. Two consecutive changes must pass.
    fn sample(&self, w: Nanometers) -> Result<Vec<Result<Sample>>> {
        let mut levels: Vec<_> = self
            .evaluate(w, 0)?
            .into_iter()
            .map(|result| match result {
                Ok(result) => Progress::Refining(BoundaryLevel {
                    result,
                    change: [f64::INFINITY; 2],
                    passed: false,
                }),
                Err(error) => Progress::Done(Err(error)),
            })
            .collect();
        let components = |r: &MultipleScattering| [r.single.value(), r.higher_orders.value()];
        for level in 1..=self.plan.angular.refinements {
            if levels.iter().all(Progress::is_done) {
                break;
            }
            let nside = self.budget.first_nside << level;
            let results = self.evaluate(w, level)?;
            levels = levels
                .into_iter()
                .zip(results)
                .map(|(level, result)| {
                    level.next(result, |old, result| {
                        let (a, b) = (components(&result), components(&old.result));
                        let change = [(a[0] - b[0]).abs(), (a[1] - b[1]).abs()];
                        let passed = self.agrees(a, b);
                        if passed && old.passed {
                            Progress::Done(Ok(Sample {
                                result,
                                nside,
                                boundary_change: change.map(Radiance::new),
                                kernel_change: [[Radiance::new(0.0); 2]; 2],
                            }))
                        } else {
                            Progress::Refining(BoundaryLevel {
                                result,
                                change,
                                passed,
                            })
                        }
                    })
                })
                .collect();
        }
        let nside = self.budget.first_nside << self.plan.angular.refinements;
        let mut samples: Vec<_> = levels
            .into_iter()
            .map(|level| {
                level.finish(|last| {
                    invalid(&format!("HEALPix boundary kernel/horizon refinement did not converge at NSIDE {nside}: changes {:?}", last.change))
                })
            })
            .collect();
        self.check_kernels(w, &mut samples)?;
        Ok(samples)
    }

    /// Repeats the accepted boundary level with half the kernel nodes in each axis.
    fn check_kernels(&self, w: Nanometers, samples: &mut [Result<Sample>]) -> Result<()> {
        for (level, bank) in self.projected.iter().enumerate() {
            let nside = self.budget.first_nside << level;
            if !samples.iter().flatten().any(|s| s.nside == nside) {
                continue;
            }
            for (axis, boundary) in bank.iter().take(2).enumerate() {
                let coarse = solve(
                    self.atmosphere,
                    self.phase,
                    self.sky,
                    w,
                    self.views,
                    self.plan.solver,
                    (2, 2, Some(boundary)),
                )?;
                for (sample, coarse) in samples.iter_mut().zip(coarse) {
                    let Ok(accepted) = sample else { continue };
                    if accepted.nside != nside {
                        continue;
                    }
                    let fine = [
                        accepted.result.single.value(),
                        accepted.result.higher_orders.value(),
                    ];
                    let checked = coarse.and_then(|coarse| {
                        let coarse = [coarse.first, coarse.higher];
                        let change = [
                            Radiance::new((coarse[0] - fine[0]).abs()),
                            Radiance::new((coarse[1] - fine[1]).abs()),
                        ];
                        if self.agrees(coarse, fine) {
                            Ok(change)
                        } else {
                            Err(invalid(&format!(
                                "boundary kernel projection axis {axis} did not converge: {change:?}; fine first={} higher={} tolerance={}", fine[0], fine[1], self.plan.angular.relative_tolerance
                            )))
                        }
                    });
                    match checked {
                        Ok(change) => accepted.kernel_change[axis] = change,
                        Err(error) => *sample = Err(error),
                    }
                }
            }
        }
        Ok(())
    }

    /// Integrates the bin with one wavelength rule.
    fn integrate(&self, order: usize) -> Result<Vec<Result<BandIntegral>>> {
        let [start, end] = self.sky.band;
        let mut bands: Vec<_> = self
            .views
            .iter()
            .map(|_| Ok(BandIntegral::default()))
            .collect();
        for (node, weight) in single::quadrature::gauss(order)? {
            let samples = self.sample(start + (end - start) * node)?;
            for (band, sample) in bands.iter_mut().zip(samples) {
                merge(band, sample, |band, sample| {
                    for (sum, value) in band.components.iter_mut().zip([
                        sample.result.direct.value(),
                        sample.result.single.value(),
                        sample.result.higher_orders.value(),
                    ]) {
                        *sum += value * weight * (end - start).value();
                    }
                    band.samples.push(sample);
                });
            }
            if bands.iter().all(Result::is_err) {
                break;
            }
        }
        Ok(bands)
    }

    /// Doubles the wavelength rule until the direct, single and higher orders settle.
    fn refine(&self) -> Result<Vec<Result<NativeResult>>> {
        let wavelength = self.plan.wavelength;
        let mut bands: Vec<_> = self
            .integrate(wavelength.nodes)?
            .into_iter()
            .map(|band| match band {
                Ok(band) => Progress::Refining(band),
                Err(error) => Progress::Done(Err(error)),
            })
            .collect();
        for i in 1..=wavelength.refinements {
            if bands.iter().all(Progress::is_done) {
                break;
            }
            let order = wavelength.nodes << i;
            let refined = self.integrate(order)?;
            bands = bands
                .into_iter()
                .zip(refined)
                .zip(self.views)
                .map(|((band, refined), &view)| {
                    band.next(refined, |old, band| {
                        let change =
                            std::array::from_fn(|j| (band.components[j] - old.components[j]).abs());
                        if (0..3).all(|j| {
                            agrees(
                                band.components[j],
                                old.components[j],
                                wavelength.relative_tolerance,
                                wavelength.absolute_tolerance.value(),
                            )
                        }) {
                            Progress::Done(self.accept(view, order, change, band))
                        } else {
                            Progress::Refining(band)
                        }
                    })
                })
                .collect();
        }
        Ok(bands
            .into_iter()
            .map(|band| {
                band.finish(|_| {
                    invalid("multiple-scattering native-bin wavelength refinement did not converge")
                })
            })
            .collect())
    }

    fn accept(
        &self,
        view: Horizontal,
        wavelength_order: usize,
        change: [f64; 3],
        band: BandIntegral,
    ) -> Result<NativeResult> {
        let sky = self.sky;
        let [direct, single, higher] = band.components;
        let scattered = nonnegative(single + higher, "integrated scattered radiance")?;
        let count = band.samples.len();
        let mut samples = Vec::with_capacity(count);
        let mut boundary_nside = Vec::with_capacity(count);
        let mut boundary_change = Vec::with_capacity(count);
        let mut kernel_changes = Vec::with_capacity(count);
        for sample in band.samples {
            samples.push(sample.result);
            boundary_nside.push(sample.nside);
            boundary_change.push(sample.boundary_change);
            kernel_changes.push(sample.kernel_change);
        }
        Ok((
            StarlightMultipleScattering {
                band: sky.band,
                toa: sky.toa(view)?,
                direct: BandRadiance::new(direct),
                single: BandRadiance::new(single),
                higher_orders: BandRadiance::new(higher),
                total_scattered: BandRadiance::new(scattered),
                total: BandRadiance::new(nonnegative(direct + scattered, "integrated total")?),
                uncertainty: None,
                source: sky.coverage(),
                provenance: sky.map.provenance().clone(),
                grid: sky.map.grid(),
                geometry: sky.geometry,
                assumption: sky.assumption,
                wavelength_settings: self.plan.wavelength,
                boundary_settings: self.plan.angular,
                wavelength_order,
                wavelength_change: change.map(BandRadiance::new),
                samples,
                boundary_nside,
                boundary_change,
                planned_work: self.budget.planned_work,
            },
            kernel_changes,
            self.budget.workspace + (self.views.len() - 1) * self.budget.view_bytes,
        ))
    }
}

fn integrate_native(
    atmosphere: &LayeredAtmosphere,
    phase: &AerosolPhase,
    sky: &StarlightSky<'_>,
    views: &[Horizontal],
    plan: NativePlan,
) -> Result<Vec<Result<NativeResult>>> {
    let budget = budget(atmosphere, phase, sky, &plan)?;
    let domain = atmosphere.wavelength_domain();
    if sky.band[0] < domain[0] || sky.band[1] > domain[1] {
        return Err(invalid("atmosphere must cover the complete native bin"));
    }
    for w in sky.band {
        phase.density(w, Radians::new(0.0))?;
    }
    // Only the directions that can be observed take part in a field.
    let direct: Vec<_> = views
        .iter()
        .map(|&view| {
            single::direct_illumination(atmosphere, phase, sky, sky.band[0], view).map(|_| view)
        })
        .collect();
    let observed: Vec<_> = direct.iter().flatten().copied().collect();
    let mut solved = Vec::with_capacity(observed.len());
    for group in observed.chunks((VIEW_MEMORY_LIMIT / budget.view_bytes).max(1)) {
        let solver = NativeSolver::new(atmosphere, phase, sky, group, &plan, &budget)?;
        solved.extend(solver.refine()?);
    }
    let mut solved = solved.into_iter();
    Ok(direct
        .into_iter()
        .filter_map(|view| match view {
            Ok(_) => solved.next(),
            Err(error) => Some(Err(error)),
        })
        .collect())
}

#[cfg(test)]
mod tests;

fn validate_projection(u: usize, p: usize, solver: MultipleScatteringSettings) -> Result<()> {
    if !(8..=256).contains(&u)
        || !u.is_power_of_two()
        || !(16..=512).contains(&p)
        || !p.is_power_of_two()
        || !p.is_multiple_of(2 * solver.azimuth_nodes)
    {
        return Err(invalid("unsupported factorized boundary kernel grid"));
    }
    Ok(())
}
fn projection_work(u: usize, p: usize, q: usize, cells: usize, cached: bool) -> Result<usize> {
    let fft = angular::transform_work(p)?;
    let build = product(&[u + 1, fft])?;
    let kernel = product(&[
        q,
        u + 1,
        (if cached { 2 * p } else { 2 * p + 2 * fft }) + 8 * cells * p,
    ])?;
    let sweep = product(&[q, cells, fft + 8 * p])?;
    build
        .checked_add(kernel)
        .and_then(|x| x.checked_add(sweep))
        .ok_or_else(|| invalid("projected boundary work overflow"))
}
