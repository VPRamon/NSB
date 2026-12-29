// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Opt-in PALACE oxygen subset. Integrated delta-line fluxes in vacuum wavelength.
use super::calibration::solar_scale;
use super::extinction::scattering_path;
use super::geometry::{ValidatedZenithDomain, VanRhijnConfig};
use super::units::RAYLEIGH;
use crate::site::{air_column::attenuation, AtmosphericConditions};
use crate::{NsbError, Result};
use serde::Deserialize;
use siderust::qtty::{Degrees, Kilometers, Nanometers};

const RAW: &str = include_str!("../../../data/airglow_palace_oxygen_v1.json");
const FILE: &str = "airglow_palace_oxygen_v1.json";
/// F10.7 at which PALACE v1.0 gives the line intensities.
const REFERENCE_SFU: f64 = 100.0;
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Line {
    wavelength_nm: f64,
    intensity_r: f64,
    height_km: f64,
    family: usize,
}

/// The lines, and how each family changes with the month and the hour of the night.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Oxygen {
    schema_version: u32,
    wavelength_convention: String,
    radiance_unit: String,
    lines: [Line; 4],
    /// Relative mean, solar slope and residual sigma of the two families.
    climatology: Vec<[[f64; 3]; 2]>,
}

impl std::str::FromStr for Oxygen {
    type Err = NsbError;

    fn from_str(source: &str) -> Result<Self> {
        let error = |message| NsbError::DataParse {
            file: FILE,
            message,
        };
        let oxygen: Self = serde_json::from_str(source).map_err(|e| error(e.to_string()))?;
        if oxygen.schema_version != 1
            || oxygen.wavelength_convention != "vacuum_nm"
            || oxygen.radiance_unit != "R"
        {
            return Err(error(
                "unknown schema, wavelength convention or unit".into(),
            ));
        }
        let positive = |value: f64| value.is_finite() && value > 0.0;
        if !oxygen.lines.iter().all(|line| {
            line.family < 2
                && positive(line.wavelength_nm)
                && positive(line.intensity_r)
                && positive(line.height_km)
        }) {
            return Err(error("invalid oxygen line".into()));
        }
        let valid = |[relative, slope, residual]: &[f64; 3]| {
            positive(*relative) && slope.is_finite() && positive(*residual)
        };
        if oxygen.climatology.len() != 144 || !oxygen.climatology.iter().flatten().all(valid) {
            return Err(error("invalid oxygen climatology".into()));
        }
        Ok(oxygen)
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

    /// Lines between two wavelengths in a cell of the climatology: their mean radiance and
    /// the sum of the residual sigma of each family; no independence assumed.
    pub(super) fn integrate(
        &self,
        (month, bin): (u32, usize),
        zenith: Degrees,
        atmosphere: AtmosphericConditions,
        solar_sfu: f64,
        [lower, upper]: [Nanometers; 2],
    ) -> Result<[f64; 2]> {
        let cell = self.climatology[(month as usize - 1) * 12 + bin - 1];
        let path = scattering_path(zenith);
        let mut mean = 0.;
        let mut sigma = 0.;
        for l in &self.lines {
            // Half-open bins conserve flux on adjacent intervals. All lines lie
            // strictly inside the supported 300..650 nm outer interval.
            let wavelength = Nanometers::new(l.wavelength_nm);
            if wavelength < lower || wavelength >= upper {
                continue;
            }
            let [relative, slope, residual] = cell[l.family];
            let factor = solar_scale("oxygen line", relative, slope, solar_sfu - REFERENCE_SFU)?;
            let geometry = VanRhijnConfig::from_continuum_height(Kilometers::new(l.height_km))
                .geometry_factor(zenith)?
                .value();
            let transmission = attenuation(atmosphere.vertical_depths(wavelength), path);
            let scale = RAYLEIGH * l.intensity_r * geometry * transmission;
            mean += scale * factor;
            sigma += scale * relative * residual;
        }
        Ok([mean, sigma])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn source_units_families_and_flux_are_pinned() {
        let d = Oxygen::bundled().unwrap();
        assert_eq!(d.lines[0].height_km, 97.);
        assert_eq!(d.lines[1].height_km, 250.);
        let total: f64 = d.lines.iter().map(|l| l.intensity_r).sum();
        assert!((total - 326.40829679742455).abs() < 1.0e-8);
        // 1 R = 10^6/(4 pi) photons cm^-2 s^-1 sr^-1.
        assert!((total * 1.0e-3 / (4. * std::f64::consts::PI) - 0.025974).abs() < 1.0e-6);
    }

    /// Every month and hour answers at any solar flux, as the published line of
    /// each family or zero where that line is negative.
    #[test]
    fn every_cell_follows_the_linear_fit_until_it_reaches_zero() {
        let oxygen = Oxygen::bundled().unwrap();
        let mut floored = 0;
        for (index, cell) in oxygen.climatology.iter().enumerate() {
            // Only the green line lies below 600 nm and only the red ones above.
            for (family, lower, upper) in [(0, 500.0, 600.0), (1, 600.0, 650.0)] {
                let at = |sfu: f64| {
                    oxygen
                        .integrate(
                            (index as u32 / 12 + 1, index % 12 + 1),
                            Degrees::new(60.0),
                            AtmosphericConditions::paranal_average(),
                            sfu,
                            [lower, upper].map(Nanometers::new),
                        )
                        .unwrap()
                };
                let [reference, sigma] = at(100.0);
                for sfu in 60..=300 {
                    let sfu = f64::from(sfu);
                    let line = 1.0 + 0.01 * cell[family][1] * (sfu - 100.0);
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
