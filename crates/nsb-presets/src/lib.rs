// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Application-layer presets shared by the NSB command line and desktop GUI.
//!
//! The core `nsb` crate deliberately owns no observatory catalog and no named
//! project profiles. This unpublished crate keeps the two applications on the
//! same sites and planning assumptions.

pub mod observatories;
pub mod site_profiles;

/// Tests the Rust blocks of the guides, which no published crate contains.
#[cfg(doctest)]
mod guides {
    #[doc = include_str!("../../../docs/user-guide/airglow-calibration.md")]
    mod airglow_calibration {}
    #[doc = include_str!("../../../docs/nsb_components/airglow/README.md")]
    mod airglow {}
    #[doc = include_str!("../../../docs/nsb_components/airglow/f107-resolver.md")]
    mod f107_resolver {}
    #[doc = include_str!("../../../docs/nsb_components/zodiacal/README.md")]
    mod zodiacal {}
    #[doc = include_str!("../../../docs/specifications/ctao-site-profiles.md")]
    mod ctao_site_profiles {}
    #[doc = include_str!("../../../docs/specifications/starlight-spectral-map.md")]
    mod starlight_spectral_map {}
}
