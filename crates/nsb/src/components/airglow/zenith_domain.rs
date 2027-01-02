// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Where airglow is evaluated beyond the zenith distances of its scattering fit.

use super::extinction::NOLL_AIRGLOW_SCATTERING_FIT_MAX_ZENITH;
use super::geometry::ValidatedZenithDomain;
use crate::units::angular::Degrees;

/// Zenith distance of an airglow evaluation against the fit of its scattering.
///
/// Noll et al. (2012) fitted the effective scattering of airglow mainly up to 60° from
/// the zenith. NSB evaluates the same formulae down to the horizon. This says whether a
/// result lies there; it does not establish validation inside the fitted range either.
///
/// This is a record for reports. Its numbers are in the unit that each field names.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct AirglowZenithDomainDiagnostic {
    /// Zenith distance of the evaluated direction, in degrees.
    pub zenith_distance_deg: f64,
}

impl AirglowZenithDomainDiagnostic {
    /// Largest zenith distance of the scattering fit.
    pub const FIT_MAX_ZENITH_DISTANCE: Degrees = NOLL_AIRGLOW_SCATTERING_FIT_MAX_ZENITH;

    /// Scientific interpretation carried by CLI, Python and prose metadata.
    pub const LIMITATION: &str = "Beyond 60 deg zenith distance the Noll et al. (2012) effective scattering is extrapolated: molecular absorption is not modelled and there is no observational validation of airglow there.";

    pub(crate) fn at_altitude(altitude: Degrees) -> Self {
        Self {
            zenith_distance_deg: (Degrees::new(90.0) - altitude).value(),
        }
    }

    /// Whether the direction lies beyond the fit. A direction at the limit, or beyond it
    /// by a rounding error, does not.
    pub fn extrapolated(&self) -> bool {
        ValidatedZenithDomain::new(Degrees::new(0.0), Self::FIT_MAX_ZENITH_DISTANCE)
            .admit(Degrees::new(self.zenith_distance_deg))
            .is_none()
    }

    pub(crate) fn provenance_fragment(&self) -> String {
        let fragment = format!(
            "airglow_zenith_domain zenith_distance_deg={} fit_max_deg={} extrapolated={}",
            self.zenith_distance_deg,
            Self::FIT_MAX_ZENITH_DISTANCE.value(),
            self.extrapolated(),
        );
        if self.extrapolated() {
            format!("{fragment}; {}", Self::LIMITATION)
        } else {
            fragment
        }
    }
}
