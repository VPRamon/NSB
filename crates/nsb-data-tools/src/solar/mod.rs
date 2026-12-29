// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Solar-activity (F10.7) acquisition and local store maintenance.
//!
//! Network access lives here only. The `nsb` runtime resolves against pinned
//! local/bundled stores and never fetches online data.

mod providers;
mod update;

pub use providers::{
    parse_45_day_forecast_json, parse_daily_solar_indices, parse_noon_flux_listing,
    parse_observed_solar_cycle_indices, parse_predicted_solar_cycle,
};
pub use update::{
    freeze_store, import_store, resolve_against_store, status_report, status_report_at,
    update_store, verify_store, FreezeParams, StoreStatus, UpdateMode, UpdateReport,
};
