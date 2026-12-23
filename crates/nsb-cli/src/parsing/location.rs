// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
use crate::cli::ObserverArgs;
use crate::error::CliError;
pub use nsb_presets::observatories::resolve_site;
use nsb_presets::observatories::{aliases_for, bundled_catalog};
use serde::Serialize;
use siderust::catalogs::{Observatory, ObservatoryCatalog};
use siderust::coordinates::centers::Geodetic;
use siderust::coordinates::frames::ECEF;
use siderust::qtty::{Degrees, Meters};
use std::path::Path;

/// Serialization/formatting view derived from a Siderust observatory.
///
/// This is not an observatory domain model: it owns no maintained scientific
/// data and is constructed only at the output boundary.
#[derive(Debug, Serialize)]
pub struct ObservatoryOutput {
    pub name: String,
    pub longitude_deg: f64,
    pub latitude_deg: f64,
    pub height_m: f64,
    pub aliases: Vec<String>,
}

impl ObservatoryOutput {
    pub fn from_observatory(observatory: &Observatory) -> Self {
        let geodetic = observatory.geodetic();
        Self {
            name: observatory.name.to_string(),
            longitude_deg: geodetic.lon.value(),
            latitude_deg: geodetic.lat.value(),
            height_m: geodetic.height.value(),
            aliases: aliases_for(&observatory.name),
        }
    }
}

/// Loads the active observatory catalog for a command.
///
/// Precedence policy:
///
/// 1. With `--observatory-catalog PATH`, the user file **replaces** the entire
///    effective catalog for that command (neither Siderust builtins nor NSB
///    extensions are consulted).
/// 2. Without that flag, the effective catalog is
///    `ObservatoryCatalog::builtin()` extended with NSB's bundled
///    `observatories.toml`. Exact name collisions between those layers are
///    errors; there is no silent override and no CTAO→ORM/Paranal fallback.
pub fn load_catalog(path: Option<&Path>) -> Result<ObservatoryCatalog, CliError> {
    match path {
        Some(path) => ObservatoryCatalog::from_path(path)
            .map_err(|source| CliError::ObservatoryCatalog(source.to_string())),
        None => {
            bundled_catalog().map_err(|source| CliError::ObservatoryCatalog(source.to_string()))
        }
    }
}

pub fn resolve_observer(args: &ObserverArgs) -> Result<Geodetic<ECEF>, CliError> {
    match (args.site.as_deref(), args.lon, args.lat, args.height) {
        (Some(site), None, None, None) => {
            let catalog = load_catalog(args.observatory_catalog.as_deref())?;
            resolve_site(&catalog, site)
                .map(Observatory::geodetic)
                .ok_or_else(|| CliError::UnknownSite(site.to_string()))
        }
        (None, Some(lon), Some(lat), Some(height)) => {
            validate_coordinates(lon, lat, height)?;
            Ok(Geodetic::<ECEF>::new_raw(
                Degrees::new(lon),
                Degrees::new(lat),
                Meters::new(height),
            ))
        }
        _ => Err(CliError::InvalidObserver),
    }
}

pub fn catalog_output(catalog: &ObservatoryCatalog) -> Vec<ObservatoryOutput> {
    catalog
        .iter()
        .map(ObservatoryOutput::from_observatory)
        .collect()
}

fn validate_coordinates(lon: f64, lat: f64, height: f64) -> Result<(), CliError> {
    if !lon.is_finite() || !(-180.0..=180.0).contains(&lon) {
        return Err(CliError::InvalidCoordinates(
            "--lon must be finite and in [-180, 180] degrees".into(),
        ));
    }
    if !lat.is_finite() || !(-90.0..=90.0).contains(&lat) {
        return Err(CliError::InvalidCoordinates(
            "--lat must be finite and in [-90, 90] degrees".into(),
        ));
    }
    if !height.is_finite() || !(-500.0..=10_000.0).contains(&height) {
        return Err(CliError::InvalidCoordinates(
            "--height must be finite and in [-500, 10000] metres".into(),
        ));
    }
    Ok(())
}
