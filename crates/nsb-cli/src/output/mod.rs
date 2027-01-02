// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
pub mod csv;
pub mod json;
pub mod table;

use crate::cli::OutputFormat;
use crate::parsing::location::ObservatoryOutput;
use anyhow::Result;
use nsb::units::radiometry::PhotonsPerSquareCentimeterNanosecondSteradian as BandPhotonRadiance;
use nsb::{ComponentMask, NsbComponentDescriptor, NsbModelConfig, NsbResult, TargetDirection};
use siderust::coordinates::centers::Geodetic;
use siderust::coordinates::frames::ECEF;
use tempoch::{Period, Time, UTC};

pub struct WindowOutput<'a> {
    pub start: Time<UTC>,
    pub end: Time<UTC>,
    pub min: Option<BandPhotonRadiance>,
    pub max: BandPhotonRadiance,
    pub components: ComponentMask,
    pub airglow_extrapolation_possible: bool,
    pub config: &'a NsbModelConfig,
    pub descriptions: &'a [NsbComponentDescriptor],
    pub periods: &'a [Period<UTC>],
}

pub fn write_point(
    format: OutputFormat,
    time: Time<UTC>,
    observer: Geodetic<ECEF>,
    target: TargetDirection,
    config: &NsbModelConfig,
    result: &NsbResult,
) -> Result<()> {
    match format {
        OutputFormat::Table => table::write_point(time, observer, target, result),
        OutputFormat::Json => json::write_point(time, observer, target, config, result),
        OutputFormat::Csv => csv::write_point(config, result),
    }
}

pub fn write_window(format: OutputFormat, output: &WindowOutput<'_>) -> Result<()> {
    match format {
        OutputFormat::Table => table::write_window(output.min, output.max, output.periods),
        OutputFormat::Json => json::write_window(output),
        OutputFormat::Csv => csv::write_window(output),
    }
}

pub fn write_sites(format: OutputFormat, sites: &[ObservatoryOutput]) -> Result<()> {
    match format {
        OutputFormat::Table => table::write_sites(sites),
        OutputFormat::Json => json::write_sites(sites),
        OutputFormat::Csv => csv::write_sites(sites),
    }
}
