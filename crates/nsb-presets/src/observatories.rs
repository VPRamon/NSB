// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Siderust's observatory catalog extended with NSB's bundled records.

use serde::Deserialize;
use siderust::catalogs::{Observatory, ObservatoryCatalog};
use std::collections::BTreeMap;
use std::sync::OnceLock;

const NSB_BUNDLED_OBSERVATORIES: &str = include_str!("../data/observatories.toml");
const NSB_BUNDLED_ALIASES: &str = include_str!("../data/observatory-aliases.toml");

/// The bundled observatory extensions could not be composed.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct CatalogError(String);

#[derive(Debug, Deserialize)]
struct AliasFile {
    aliases: BTreeMap<String, String>,
}

fn alias_map() -> &'static BTreeMap<String, String> {
    static ALIASES: OnceLock<BTreeMap<String, String>> = OnceLock::new();
    ALIASES.get_or_init(|| {
        toml::from_str::<AliasFile>(NSB_BUNDLED_ALIASES)
            .expect("bundled observatory alias metadata must be valid TOML")
            .aliases
    })
}

/// `ObservatoryCatalog::builtin()` extended with NSB's `observatories.toml`.
///
/// Exact name collisions between those layers are errors; there is no silent
/// override and no CTAO→ORM/Paranal fallback.
pub fn bundled_catalog() -> Result<ObservatoryCatalog, CatalogError> {
    let mut catalog = ObservatoryCatalog::builtin();
    let extensions = ObservatoryCatalog::from_toml(NSB_BUNDLED_OBSERVATORIES)
        .map_err(|source| CatalogError(source.to_string()))?;
    catalog
        .extend(extensions)
        .map_err(|source| CatalogError(source.to_string()))?;
    Ok(catalog)
}

/// Look up an exact catalog name, then an NSB alias such as `CTAO-S`.
pub fn resolve_site<'a>(catalog: &'a ObservatoryCatalog, name: &str) -> Option<&'a Observatory> {
    if let Some(observatory) = catalog.get(name.trim()) {
        return Some(observatory);
    }
    let normalized = normalize_alias(name);
    let catalog_name = alias_map()
        .iter()
        .find(|(alias, _)| normalize_alias(alias) == normalized)
        .map(|(_, catalog_name)| catalog_name)?;
    catalog.get(catalog_name)
}

/// Aliases that point at one exact catalog name.
pub fn aliases_for(name: &str) -> Vec<String> {
    alias_map()
        .iter()
        .filter(|(_, catalog_name)| catalog_name.as_str() == name)
        .map(|(alias, _)| alias.clone())
        .collect()
}

fn normalize_alias(alias: &str) -> String {
    alias.trim().to_ascii_uppercase().replace(['_', ' '], "-")
}

#[cfg(test)]
mod tests;
