// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Built-in site profiles, by name.
//!
//! Observatory coordinates live in `data/observatories.toml`. The atmospheres of the CTAO
//! presets are files in `crates/nsb/site-profiles`, in the format that users write for
//! their own site, so the core crate stays free of observatory names. The Python binding
//! reads the same files.

use nsb::site::{CustomSite, SiteProfile};
use nsb::{GenericClearSky, NsbModelConfig};

/// CLI / data-layer name for the generic clear-sky profile.
pub const GENERIC_CLEAR_SKY: &str = "generic-clear-sky";
/// CLI name for the CTAO-North planning profile.
pub const CTA_NORTH: &str = "cta-north";
/// CLI name for the CTAO-South planning profile.
pub const CTA_SOUTH: &str = "cta-south";
/// The main name of each built-in profile.
pub const NAMES: [&str; 3] = [GENERIC_CLEAR_SKY, CTA_NORTH, CTA_SOUTH];

/// CTAO-North planning assumptions (not an observatory identity).
pub fn ctao_north_planning() -> SiteProfile<CustomSite> {
    SiteProfile::from_toml(include_str!(
        "../../nsb/site-profiles/ctao-north-planning.toml"
    ))
    .expect("built-in CTAO-North profile is valid")
}

/// CTAO-South planning assumptions (not an observatory identity).
pub fn ctao_south_planning() -> SiteProfile<CustomSite> {
    SiteProfile::from_toml(include_str!(
        "../../nsb/site-profiles/ctao-south-planning.toml"
    ))
    .expect("built-in CTAO-South profile is valid")
}

/// Select a built-in profile by one of its names.
pub fn apply(config: NsbModelConfig, name: &str) -> Option<NsbModelConfig> {
    match name {
        GENERIC_CLEAR_SKY | "generic" => {
            Some(config.with_site_profile(SiteProfile::<GenericClearSky>::generic_clear_sky()))
        }
        CTA_NORTH | "ctao-north" | "ctao-north-planning" => {
            Some(config.with_site_profile(ctao_north_planning()))
        }
        CTA_SOUTH | "ctao-south" | "ctao-south-planning" => {
            Some(config.with_site_profile(ctao_south_planning()))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nsb::site::CalibrationStatus;

    #[test]
    fn ctao_presets_preserve_planning_assumptions() {
        let north = ctao_north_planning();
        let south = ctao_south_planning();

        assert_eq!(north.name(), "ctao-north-planning");
        assert_eq!(south.name(), "ctao-south-planning");
        assert_eq!(
            north.calibration_status(),
            CalibrationStatus::PlanningPreset
        );
        assert_eq!(
            south.calibration_status(),
            CalibrationStatus::PlanningPreset
        );
        for (profile, source, values) in [
            (
                north,
                "Fruck et al. 2022",
                "788 hPa; aerosol optical depth 0.03 at 532 nm",
            ),
            (
                south,
                "Patat et al. 2011",
                "785 hPa; aerosol optical depth 0.02732 at 550 nm",
            ),
        ] {
            let provenance = profile.atmosphere_provenance();
            assert!(provenance.contains(source), "{provenance}");
            assert!(provenance.contains(values), "{provenance}");
            assert!(provenance.contains("not a calibration of the site"));
        }
    }

    #[test]
    fn observatory_identity_is_independent_of_profile_resolution() {
        assert_eq!(
            apply(NsbModelConfig::generic_clear_sky(), "cta-north")
                .unwrap()
                .site_profile_name(),
            "ctao-north-planning"
        );
        assert_eq!(
            apply(NsbModelConfig::generic_clear_sky(), "cta-south")
                .unwrap()
                .site_profile_name(),
            "ctao-south-planning"
        );
        assert_eq!(
            apply(NsbModelConfig::generic_clear_sky(), "generic-clear-sky")
                .unwrap()
                .site_profile_name(),
            "generic-clear-sky"
        );
        assert!(apply(NsbModelConfig::generic_clear_sky(), "not-a-real-profile").is_none());
    }
}
