// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Application-layer presets shared by the NSB command line and desktop GUI.
//!
//! The core `nsb` crate deliberately owns no observatory catalog and no named
//! project profiles. This unpublished crate keeps the two applications on the
//! same sites and planning assumptions.

pub mod observatories;
pub mod site_profiles;
