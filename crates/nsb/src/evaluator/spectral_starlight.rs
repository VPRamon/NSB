// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Explicit native-bin capability, separate from broadband evaluation/planning.
use super::NsbEvaluator;
use crate::components::starlight::StarlightMap;
use crate::transport::multiple::only;
use crate::transport::multiple::starlight::{
    projected_starlight_multiple_scattering_views, ProjectedSettings,
    ProjectedStarlightMultipleScattering,
};
use crate::transport::single::starlight::{
    direct_bin, starlight_healpix_single_scattering, HealpixSettings, StarlightGeometry,
    StarlightSky, StarlightTransport, WavelengthSettings, WithinBinSpectrum,
};
use crate::transport::single::AerosolPhase;
use crate::units::qtty::Nanometers;
use crate::units::radiometry::PhotonsPerSquareCentimeterNanosecondSteradian as BandRadiance;
use crate::{NsbError, Result};
use siderust::atmosphere::LayeredAtmosphere;
use siderust::coordinates::spherical::direction::Horizontal;
use std::sync::Arc;

/// Deliberate opt-in physical/numerical selection. No default transport mode.
/// All atmospheric modes use the same plane-parallel column extinction law.
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub enum SpectralStarlightMode<'a> {
    /// Exact native TOA integral; no within-bin spectrum or atmosphere needed.
    Identity,
    /// Unscattered ground contribution only; no angular work or phase required.
    Direct {
        /// Actual optical column; its first edge is the observer's column origin.
        atmosphere: &'a LayeredAtmosphere,
        /// Explicit reconstruction of information absent from stored integrals.
        assumption: WithinBinSpectrum,
        /// Complete-bin quadrature and convergence controls.
        wavelength: WavelengthSettings,
    },
    /// Direct plus exactly once-scattered light, with layer-exact path integration.
    Single {
        /// Actual optical column, independent of WGS84 ellipsoidal height.
        atmosphere: &'a LayeredAtmosphere,
        /// Existing validated aerosol phase.
        phase: &'a AerosolPhase,
        /// Explicit within-bin assumption.
        assumption: WithinBinSpectrum,
        /// Independent HEALPix kernel/horizon refinement.
        angular: HealpixSettings,
        /// Independent wavelength refinement.
        wavelength: WavelengthSettings,
    },
    /// Experimental projected/Fourier physical orders; every guard remains active.
    Multiple {
        /// Actual optical column, independent of WGS84 ellipsoidal height.
        atmosphere: &'a LayeredAtmosphere,
        /// Existing validated aerosol phase.
        phase: &'a AerosolPhase,
        /// Explicit within-bin assumption.
        assumption: WithinBinSpectrum,
        /// Independent boundary, diffuse, height, order, kernel and spectral plan.
        settings: ProjectedSettings,
    },
}

/// Exact incident pixel mean and original context. The source is shared, never
/// copied; its checksum, full coverage, grid, provenance and statistical channels
/// remain available through the existing map API. Missing uncertainties are not zero.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct StarlightIncident {
    /// Verified original experimental product, with its population limitations.
    pub source: Arc<StarlightMap>,
    /// Exact complete native bin, vacuum nm.
    pub band: [Nanometers; 2],
    /// Incident bin-integrated photons/(cm² ns sr), before any transport.
    pub toa: BandRadiance,
    /// WGS84 observer and caller-supplied TT/UT1 for the same physical instant.
    pub geometry: StarlightGeometry,
    /// Geometric horizontal direction; north-clockwise azimuth.
    pub view: Horizontal,
}

/// Complete-bin direct contribution. Scattered light and propagated physical
/// uncertainty are uncomputed; this is not a complete ground-radiance prediction.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct StarlightDirect {
    /// Exact source/TOA and geometry context.
    pub incident: StarlightIncident,
    /// Unscattered photons/(cm² ns sr), attenuated once along the output path.
    pub direct: BandRadiance,
    /// Actual upstream optical column and declared height datum.
    pub atmosphere: LayeredAtmosphere,
    /// Approximation, distinct from quadrature diagnostics or measured spectra.
    pub assumption: WithinBinSpectrum,
    /// Original complete-bin numerical controls.
    pub wavelength_settings: WavelengthSettings,
    /// Accepted Gaussian order.
    pub wavelength_order: usize,
    /// Last absolute successive-order change; not a physical confidence interval.
    pub wavelength_change: BandRadiance,
    /// Conservative entire wavelength plan, charged before integration.
    pub planned_work: usize,
}

/// Mode-specific output, retaining existing scattering results without copying
/// their radiance fields into a second representation. All modes are experimental;
/// no observational admission, calibration or population completeness is implied.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum SpectralStarlightResult {
    /// No atmospheric calculation.
    Identity(StarlightIncident),
    /// Only the surviving unscattered contribution.
    Direct(Box<StarlightDirect>),
    /// Existing first-order result; higher orders are unavailable.
    Single(Box<StarlightTransport>),
    /// Existing accepted projected result and all convergence/resource diagnostics.
    Multiple(Box<ProjectedStarlightMultipleScattering>),
}

/// Statistical 1σ of the quantities of a [`SpectralStarlightResult`], in photons/(cm² ns sr).
///
/// Only the statistical errors of the map take part. Those of its calibration, of the stars
/// that it lacks, of the atmosphere and of the model are unknown, which is not zero.
///
/// Scattered light comes from many pixels. The values given for it are the largest that any
/// correlation between their errors can produce. A star is in one pixel only, so those
/// errors are mostly independent and the true value is much smaller. To limit a sum of
/// scattering orders or of bins, add their values.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct SpectralStarlightErrors {
    /// Error of [`SpectralStarlightResult::toa`].
    pub toa: BandRadiance,
    /// Error of [`SpectralStarlightResult::direct`]. It comes from one pixel, so it is exact.
    pub direct: Option<BandRadiance>,
    /// Upper limit of the error of [`SpectralStarlightResult::single`].
    pub single: Option<BandRadiance>,
    /// Upper limit of the error of [`SpectralStarlightResult::higher_orders`].
    pub higher_orders: Option<BandRadiance>,
}

impl SpectralStarlightResult {
    /// Propagated physical uncertainty is unavailable. Source statistical errors,
    /// quadrature changes and physical/model unknowns are separate channels.
    /// [`NsbEvaluator::spectral_starlight_errors`] gives the statistical one.
    pub fn uncertainty(&self) -> Option<BandRadiance> {
        match self {
            Self::Single(r) => r.uncertainty,
            Self::Multiple(r) => r.transport.uncertainty,
            _ => None,
        }
    }

    /// Exact incident native-bin radiance, photons/(cm² ns sr).
    pub fn toa(&self) -> BandRadiance {
        match self {
            Self::Identity(r) => r.toa,
            Self::Direct(r) => r.incident.toa,
            Self::Single(r) => r.toa,
            Self::Multiple(r) => r.transport.toa,
        }
    }

    /// Surviving unscattered light; unavailable in identity mode.
    pub fn direct(&self) -> Option<BandRadiance> {
        match self {
            Self::Identity(_) => None,
            Self::Direct(r) => Some(r.direct),
            Self::Single(r) => Some(r.direct),
            Self::Multiple(r) => Some(r.transport.direct),
        }
    }

    /// Exactly once-scattered light; unavailable unless computed.
    pub fn single(&self) -> Option<BandRadiance> {
        match self {
            Self::Single(r) => Some(r.single),
            Self::Multiple(r) => Some(r.transport.single),
            _ => None,
        }
    }

    /// Second and subsequent orders; unavailable in all partial calculations.
    pub fn higher_orders(&self) -> Option<BandRadiance> {
        match self {
            Self::Multiple(r) => Some(r.transport.higher_orders),
            _ => None,
        }
    }

    /// All computed scattering orders; unavailable for truncated/direct modes.
    pub fn total_scattered(&self) -> Option<BandRadiance> {
        match self {
            Self::Multiple(r) => Some(r.transport.total_scattered),
            _ => None,
        }
    }

    /// Direct plus accepted physical orders, within the solver's explicit
    /// discretization/tail criteria. Partial calculations never supply this total.
    pub fn ground_total(&self) -> Option<BandRadiance> {
        match self {
            Self::Multiple(r) => Some(r.transport.total),
            _ => None,
        }
    }
}

impl NsbEvaluator {
    /// Evaluate one complete native spectral Starlight bin with an explicit
    /// transport choice. Uses the already configured, checksum-verified source.
    /// No download, broadband composition, site calibration or model selection.
    ///
    /// Supply TT and UT1 for the same physical instant using external supported
    /// time/Earth-orientation data; no UTC substitution is performed. The WGS84
    /// observer height and atmosphere's column datum remain distinct. Atmospheric
    /// modes assume scalar plane-parallel geometric rays, black ground, no
    /// refraction/polarization/emission/reflection, and zenith 0–80°.
    ///
    /// # Errors
    /// Rejects absent/integrated products, incomplete bins or bands outside
    /// 360–570 nm, invalid geometry, inadequate atmosphere/phase coverage,
    /// excessive work/memory and any unaccepted convergence. Errors contain no
    /// partial accepted radiance. Physical/model uncertainty remains unknown.
    pub fn evaluate_spectral_starlight(
        &self,
        geometry: StarlightGeometry,
        view: Horizontal,
        band: [Nanometers; 2],
        mode: SpectralStarlightMode<'_>,
    ) -> Result<SpectralStarlightResult> {
        only(self.evaluate_spectral_starlight_views(geometry, &[view], band, mode)?)
    }

    /// Evaluate one complete native spectral Starlight bin in many directions.
    ///
    /// Entry `i` is what [`Self::evaluate_spectral_starlight`] returns for `views[i]`, or
    /// its error. [`SpectralStarlightMode::Multiple`] solves the light inside the
    /// atmosphere once and reads it in every direction, so its `workspace_bytes` covers
    /// the directions solved together. The other modes evaluate each direction by itself.
    ///
    /// # Errors
    /// The call fails if the product, the band or the geometry is rejected, or if the
    /// field that the directions share has no solution within its plan. Every other
    /// error stays in its entry.
    pub fn evaluate_spectral_starlight_views(
        &self,
        geometry: StarlightGeometry,
        views: &[Horizontal],
        band: [Nanometers; 2],
        mode: SpectralStarlightMode<'_>,
    ) -> Result<Vec<Result<SpectralStarlightResult>>> {
        self.spectral_views(geometry, views, band, mode, Ok)
    }

    /// Statistical errors of what [`Self::evaluate_spectral_starlight_views`] returns for the
    /// same arguments.
    ///
    /// The error of each pixel of the map goes through the same calculation as its light, in
    /// the same time and with the same limits. Errors can vary more than the light from pixel
    /// to pixel. If they do not converge, use a finer plan or, since an error needs fewer
    /// digits, larger tolerances.
    ///
    /// # Errors
    /// Fails as the evaluation does, and when the map has no statistical error for each bin.
    pub fn spectral_starlight_errors(
        &self,
        geometry: StarlightGeometry,
        views: &[Horizontal],
        band: [Nanometers; 2],
        mode: SpectralStarlightMode<'_>,
    ) -> Result<Vec<Result<SpectralStarlightErrors>>> {
        let results =
            self.spectral_views(geometry, views, band, mode, |sky| sky.statistical_errors())?;
        let errors = |result: SpectralStarlightResult| SpectralStarlightErrors {
            toa: result.toa(),
            direct: result.direct(),
            single: result.single(),
            higher_orders: result.higher_orders(),
        };
        Ok(results
            .into_iter()
            .map(|result| result.map(errors))
            .collect())
    }

    /// Evaluates a sky made from the configured map.
    fn spectral_views<'a>(
        &'a self,
        geometry: StarlightGeometry,
        views: &[Horizontal],
        band: [Nanometers; 2],
        mode: SpectralStarlightMode<'_>,
        source: impl FnOnce(StarlightSky<'a>) -> Result<StarlightSky<'a>>,
    ) -> Result<Vec<Result<SpectralStarlightResult>>> {
        let model = self.starlight().ok_or_else(|| {
            NsbError::Unsupported(
                "spectral Starlight requires an explicitly configured product".into(),
            )
        })?;
        let assumption = match mode {
            SpectralStarlightMode::Identity => WithinBinSpectrum::FlatPhotonDensity,
            SpectralStarlightMode::Direct { assumption, .. }
            | SpectralStarlightMode::Single { assumption, .. }
            | SpectralStarlightMode::Multiple { assumption, .. } => assumption,
        };
        // Reuse the current verified local→ICRS→Galactic adapter. Identity uses
        // only its exact bin lookup, never a reconstructed spectral density.
        let sky = source(StarlightSky::new(model.map(), geometry, band, assumption)?)?;
        let incident = |view| -> Result<StarlightIncident> {
            Ok(StarlightIncident {
                source: model.shared_map(),
                band,
                toa: sky.toa(view)?,
                geometry,
                view,
            })
        };
        let each = |evaluate: &dyn Fn(Horizontal) -> Result<SpectralStarlightResult>| {
            Ok(views.iter().map(|&view| evaluate(view)).collect())
        };
        match mode {
            SpectralStarlightMode::Identity => {
                each(&|view| Ok(SpectralStarlightResult::Identity(incident(view)?)))
            }
            SpectralStarlightMode::Direct {
                atmosphere,
                wavelength,
                ..
            } => each(&|view| {
                let r = direct_bin(atmosphere, &sky, view, wavelength)?;
                Ok(SpectralStarlightResult::Direct(Box::new(StarlightDirect {
                    incident: incident(view)?,
                    direct: r.direct,
                    atmosphere: atmosphere.clone(),
                    assumption,
                    wavelength_settings: wavelength,
                    wavelength_order: r.order,
                    wavelength_change: r.change,
                    planned_work: r.planned_work,
                })))
            }),
            SpectralStarlightMode::Single {
                atmosphere,
                phase,
                angular,
                wavelength,
                ..
            } => each(&|view| {
                let r = starlight_healpix_single_scattering(
                    atmosphere, phase, &sky, view, angular, wavelength,
                )?;
                Ok(SpectralStarlightResult::Single(Box::new(r)))
            }),
            SpectralStarlightMode::Multiple {
                atmosphere,
                phase,
                settings,
                ..
            } => Ok(projected_starlight_multiple_scattering_views(
                atmosphere, phase, &sky, views, settings,
            )?
            .into_iter()
            .map(|result| result.map(|r| SpectralStarlightResult::Multiple(Box::new(r))))
            .collect()),
        }
    }
}

#[cfg(test)]
mod tests;
