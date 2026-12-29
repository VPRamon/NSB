// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Point NSB evaluation and component composition.

use super::metadata::{
    airglow_metadata, moonlight_metadata, starlight_metadata, zodiacal_metadata,
};
use super::types::{ComponentMask, NsbComponent, NsbResult, PreparedPointQuery};
use super::NsbEvaluator;
use crate::components::{moonlight::MoonlightSky, sun::SunPosition};
use crate::error::Result;
use crate::units::photometry::s10_to_surface_brightness;
use crate::units::radiometry::{
    PhotonsPerSquareCentimeterNanosecondSteradian as BandPhotonRadiance, S10s as S10,
};
use crate::NSB_S10_ZP;
use std::cell::LazyCell;
use tempoch::{Time, JD, TT, UTC};

pub(crate) fn evaluate(
    evaluator: &NsbEvaluator,
    query: &PreparedPointQuery,
    time: Time<UTC>,
) -> Result<NsbResult> {
    let target = super::resolve_target_direction(query.target, query.observer, time)?;
    let mut components = Vec::new();
    let mut total = BandPhotonRadiance::new(0.0);
    let (mut b_total, mut v_total) = (S10::new(0.0), S10::new(0.0));
    // The summed 300–650 nm radiance can be available even when B/V
    // diagnostics are missing. Never present a partial B/V sum as complete.
    let mut bv_complete = true;
    let sun = LazyCell::new(|| SunPosition::at(time.to::<TT>().to::<JD>()));

    if query.components.contains(ComponentMask::ZODIACAL) {
        let out = evaluator
            .zodiacal()
            .compute(time, query.observer, target, *sun)?;
        total += out.integrated;
        b_total += out.b_flux_s10;
        v_total += out.v_flux_s10;
        components.push(NsbComponent {
            name: "zodiacal",
            integrated: out.integrated,
            b_flux_s10: out.b_flux_s10,
            v_flux_s10: out.v_flux_s10,
            bv_diagnostics_available: true,
            relative_uncertainty: None,
            statistical_uncertainty: None,
            systematic_uncertainty: None,
            total_uncertainty: None,
            metadata: zodiacal_metadata(
                evaluator.model_config().zodiacal_model(),
                evaluator.model_config().zodiacal_extinction(),
                evaluator.model_config().site_profile(),
            ),
        });
    }
    if query.components.contains(ComponentMask::STARLIGHT) {
        let out = evaluator.evaluate_starlight(query.observer, time, target)?;
        total += out.integrated;
        bv_complete &= out.s10_diagnostics_provided;
        b_total += out.b_flux_s10;
        v_total += out.v_flux_s10;
        components.push(NsbComponent {
            name: "starlight",
            integrated: out.integrated,
            b_flux_s10: out.b_flux_s10,
            v_flux_s10: out.v_flux_s10,
            bv_diagnostics_available: out.s10_diagnostics_provided,
            relative_uncertainty: out.relative_uncertainty(),
            statistical_uncertainty: out.statistical_uncertainty,
            systematic_uncertainty: out.systematic_uncertainty,
            total_uncertainty: out.total_uncertainty,
            metadata: starlight_metadata(
                evaluator.model_config().starlight_product(),
                evaluator.starlight().map(|model| model.map().provenance()),
                evaluator.model_config().starlight_extinction(),
                evaluator.model_config().site_profile(),
            ),
        });
    }
    if query.components.contains(ComponentMask::AIRGLOW) {
        let (out, solar) = evaluator.evaluate_airglow_resolved(query.observer, time, target)?;
        total += out.integrated;
        b_total += out.b_flux_s10;
        v_total += out.v_flux_s10;
        let mut metadata = airglow_metadata(
            evaluator.airglow_resolved(),
            evaluator.model_config().site_profile(),
            query.observer,
            Some(&solar),
            evaluator.model_config().airglow_geometry(),
            out.physical_outcome,
            out.physical_zero_reason,
        );
        if evaluator.airglow_resolved().model == crate::AirglowModel::ParanalPalaceOxygenV1 {
            let domain = crate::components::airglow::OxygenF107DomainDiagnostic::from_resolved(
                &solar,
                evaluator.airglow_continuum(),
            );
            use std::fmt::Write;
            write!(
                metadata.provenance.to_mut(),
                "; {}",
                domain.provenance_fragment()
            )
            .expect("writing to a String cannot fail");
            metadata.oxygen_f107_domain = Some(domain);
        }
        components.push(NsbComponent {
            name: "airglow",
            integrated: out.integrated,
            b_flux_s10: out.b_flux_s10,
            v_flux_s10: out.v_flux_s10,
            bv_diagnostics_available: true,
            relative_uncertainty: out.relative_uncertainty,
            statistical_uncertainty: None,
            systematic_uncertainty: None,
            total_uncertainty: None,
            metadata,
        });
    }
    if query.components.contains(ComponentMask::MOON) {
        let sky = MoonlightSky::at(time, query.observer, *sun);
        let out = evaluator.evaluate_moonlight(query.observer, time, target, &sky)?;
        total += out.integrated;
        b_total += out.b_flux_s10;
        v_total += out.v_flux_s10;
        components.push(NsbComponent {
            name: "moon",
            integrated: out.integrated,
            b_flux_s10: out.b_flux_s10,
            v_flux_s10: out.v_flux_s10,
            bv_diagnostics_available: true,
            relative_uncertainty: None,
            statistical_uncertainty: None,
            systematic_uncertainty: None,
            total_uncertainty: None,
            metadata: moonlight_metadata(
                evaluator.model_config().moonlight_model(),
                evaluator.model_config().site_profile(),
                query.observer,
            ),
        });
    }

    Ok(NsbResult {
        integrated: total,
        // SurfaceBrightness is frozen as a non-optional type. A NaN marks
        // absent B/V diagnostics explicitly instead of silently reporting
        // the other components' partial photometry.
        b_mag: if bv_complete {
            s10_to_surface_brightness(b_total.max(S10::new(f64::MIN_POSITIVE)), NSB_S10_ZP.value())
        } else {
            crate::units::photometry::SurfaceBrightness::new(f64::NAN)
        },
        v_mag: if bv_complete {
            s10_to_surface_brightness(v_total.max(S10::new(f64::MIN_POSITIVE)), NSB_S10_ZP.value())
        } else {
            crate::units::photometry::SurfaceBrightness::new(f64::NAN)
        },
        components,
        band_diagnostic: if bv_complete {
            super::BandDiagnostic::MONOCHROMATIC_S10_PROXY
        } else {
            super::BandDiagnostic {
                convention: "monochromatic-central-wavelength-s10-proxy-incomplete",
                ..super::BandDiagnostic::MONOCHROMATIC_S10_PROXY
            }
        },
    })
}
