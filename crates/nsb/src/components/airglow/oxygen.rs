// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Opt-in PALACE oxygen subset. Integrated delta-line fluxes in vacuum wavelength.
use super::climatology::{Climatology, ClimatologyCell, Variability};
use super::extinction::scattering_path;
use super::geometry::{ValidatedZenithDomain, VanRhijnConfig};
use crate::site::{air_column::attenuation, AtmosphericConditions};
use crate::units::radiometry::PhotonsPerSquareCentimeterNanosecondSteradian as BandPhotonRadiance;
use crate::units::{Quantity, Rayleighs, SolarFluxUnits};
use crate::{NsbError, Result};
use serde::{Deserialize, Deserializer};
use siderust::qtty::{Degrees, Kilometers, Nanometers};

const RAW: &str = include_str!("../../../data/airglow_palace_oxygen_v1.json");
const FILE: &str = "airglow_palace_oxygen_v1.json";
/// F10.7 at which PALACE v1.0 gives the line intensities.
const REFERENCE: SolarFluxUnits = SolarFluxUnits::new(100.0);

/// An emission line without width.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Line {
    #[serde(rename = "wavelength_nm", deserialize_with = "quantity")]
    wavelength: Nanometers,
    #[serde(rename = "intensity_r", deserialize_with = "quantity")]
    intensity: Rayleighs,
    #[serde(rename = "height_km", deserialize_with = "quantity")]
    height: Kilometers,
    /// Lines of a family change together.
    family: usize,
}

/// A number of the file, in the unit that its field names.
fn quantity<'de, D: Deserializer<'de>, U: crate::units::Unit>(
    number: D,
) -> std::result::Result<Quantity<U>, D::Error> {
    f64::deserialize(number).map(Quantity::new)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    schema_version: u32,
    wavelength_convention: String,
    radiance_unit: String,
    lines: [Line; 4],
    climatology: Vec<[Variability; 2]>,
}

/// The lines, and how each family changes with the month and the hour of the night.
#[derive(Debug, Clone)]
pub(super) struct Oxygen {
    lines: [Line; 4],
    climatology: Climatology<2>,
}

impl std::str::FromStr for Oxygen {
    type Err = NsbError;

    fn from_str(source: &str) -> Result<Self> {
        let error = |message| NsbError::DataParse {
            file: FILE,
            message,
        };
        let file: File = serde_json::from_str(source).map_err(|e| error(e.to_string()))?;
        if file.schema_version != 1
            || file.wavelength_convention != "vacuum_nm"
            || file.radiance_unit != "R"
        {
            return Err(error(
                "unknown schema, wavelength convention or unit".into(),
            ));
        }
        let positive = |value: f64| value.is_finite() && value > 0.0;
        if !file.lines.iter().all(|line| {
            line.family < 2
                && positive(line.wavelength.value())
                && positive(line.intensity.value())
                && positive(line.height.value())
        }) {
            return Err(error("invalid oxygen line".into()));
        }
        Ok(Self {
            lines: file.lines,
            climatology: Climatology::new(REFERENCE, file.climatology)
                .ok_or_else(|| error("invalid oxygen climatology".into()))?,
        })
    }
}

const ZENITH_DOMAIN: ValidatedZenithDomain =
    ValidatedZenithDomain::new(Degrees::new(0.0), Degrees::new(60.0));

/// Enforce the Oxygen zenith-distance domain, also by day and below the horizon.
pub(crate) fn validated_zenith_distance(altitude: Degrees) -> Result<Degrees> {
    ZENITH_DOMAIN
        .admit(Degrees::new(90.0) - altitude)
        .ok_or_else(|| {
            NsbError::OutOfRange(
                "experimental PALACE oxygen requires zenith distance <= 60 degrees".into(),
            )
        })
}

impl Oxygen {
    /// The bundled lines. The checksum of the file was verified when NSB was compiled.
    pub(super) fn bundled() -> Result<Self> {
        RAW.parse()
    }

    /// Lines between two wavelengths in a cell of the climatology: their mean radiance, and
    /// the sum of the standard deviations of the lines; no independence assumed.
    pub(super) fn integrate(
        &self,
        cell: ClimatologyCell,
        zenith: Degrees,
        atmosphere: AtmosphericConditions,
        solar_flux: SolarFluxUnits,
        [lower, upper]: [Nanometers; 2],
    ) -> Result<[BandPhotonRadiance; 2]> {
        let factors = self.climatology.at(cell, solar_flux)?;
        let path = scattering_path(zenith);
        let mut light = [BandPhotonRadiance::new(0.0); 2];
        // Half-open bins conserve flux on adjacent intervals. All lines lie strictly inside
        // the supported 300..650 nm outer interval.
        for line in &self.lines {
            if line.wavelength < lower || line.wavelength >= upper {
                continue;
            }
            let geometry = VanRhijnConfig::from_continuum_height(line.height)
                .geometry_factor(zenith)?
                .value();
            let transmission = attenuation(atmosphere.vertical_depths(line.wavelength), path);
            let emitted: BandPhotonRadiance = line.intensity.to();
            let radiance = emitted * (geometry * transmission);
            for (sum, factor) in light.iter_mut().zip(factors) {
                *sum += radiance * factor[line.family];
            }
        }
        Ok(light)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn source_units_families_and_flux_are_pinned() {
        let d = Oxygen::bundled().unwrap();
        assert_eq!(d.lines[0].height, Kilometers::new(97.));
        assert_eq!(d.lines[1].height, Kilometers::new(250.));
        let total = Rayleighs::new(d.lines.iter().map(|l| l.intensity.value()).sum());
        assert!((total.value() - 326.40829679742455).abs() < 1.0e-8);
        let total: BandPhotonRadiance = total.to();
        assert!((total.value() - 0.025974).abs() < 1.0e-6);
    }

    /// Every month and hour answers at any solar flux, as the published line of
    /// each family or zero where that line is negative.
    #[test]
    fn every_cell_follows_the_linear_fit_until_it_reaches_zero() {
        let oxygen = Oxygen::bundled().unwrap();
        let mut floored = 0;
        for (cell, families) in oxygen.climatology.cells() {
            // Only the green line lies below 600 nm and only the red ones above.
            for (family, lower, upper) in [(0, 500.0, 600.0), (1, 600.0, 650.0)] {
                let at = |sfu: f64| {
                    let light = oxygen.integrate(
                        cell,
                        Degrees::new(60.0),
                        AtmosphericConditions::paranal_average(),
                        SolarFluxUnits::new(sfu),
                        [lower, upper].map(Nanometers::new),
                    );
                    light.unwrap().map(|radiance| radiance.value())
                };
                let [reference, sigma] = at(100.0);
                for sfu in 60..=300 {
                    let sfu = f64::from(sfu);
                    let line = 1.0 + 0.01 * families[family].solar_slope * (sfu - 100.0);
                    let [mean, spread] = at(sfu);
                    assert!((mean - reference * line.max(0.0)).abs() <= 1.0e-14);
                    assert_eq!(spread, sigma, "the spread has no solar term");
                    floored += usize::from(line < 0.0);
                }
            }
        }
        assert!(floored > 0);
    }

    #[test]
    fn a_file_that_does_not_follow_the_schema_is_an_error() {
        for (field, changed) in [
            ("\"schema_version\": 1", "\"schema_version\": 2"),
            ("vacuum_nm", "air_nm"),
            ("\"R\"", "\"W\""),
            ("\"family\": 1", "\"family\": 2"),
            ("\"height_km\": 97", "\"height_km\": -97"),
            ("\"lines\"", "\"line\""),
        ] {
            assert!(RAW.contains(field), "{field}");
            let error = RAW.replacen(field, changed, 1).parse::<Oxygen>();
            assert!(
                matches!(error, Err(NsbError::DataParse { file: FILE, .. })),
                "{field}"
            );
        }
    }
}
