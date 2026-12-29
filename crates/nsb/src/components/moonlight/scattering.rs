// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Tabulated scattering grids used by the Jones (2013) spectral moonlight model.
//!
//! The bundled tables are owned by the moonlight component. The independently
//! generated `moonlight_mie_nsb_v1.dat` provides the wavelength/angle Mie phase
//! grid, and `moonlight_multiscatter_nsb_v1.dat` provides the independently
//! generated matching multiple-scattering correction grid.

use crate::error::{NsbError, Result};
use crate::spectra::{wavelength, Samples};
use siderust::qtty::{Degrees, Micrometers, Nanometer, Nanometers};

const MIE_RAW: &str = include_str!("../../../data/moonlight_mie_nsb_v1.dat");
const SSCAT_RAW: &str = include_str!("../../../data/moonlight_multiscatter_nsb_v1.dat");

#[derive(Clone, Debug)]
pub struct ScatterGrid {
    angle_deg: Vec<f64>,
    wavelength_nm: Vec<f64>,
    data: Vec<f64>,
    /// Values of each angle at every nanometre of the band.
    in_band: Vec<Samples>,
}

impl ScatterGrid {
    pub fn new() -> Self {
        Self::mie_phase().expect("bundled Mie phase grid must parse")
    }

    pub fn mie_phase() -> Result<Self> {
        parse_grid(MIE_RAW, "moonlight_mie_nsb_v1.dat")
    }

    pub fn multiple_scattering_correction() -> Result<Self> {
        parse_grid(SSCAT_RAW, "moonlight_multiscatter_nsb_v1.dat")
    }

    pub fn lookup(&self, angle: Degrees, wavelength: Nanometers) -> f64 {
        let nw = self.wavelength_nm.len();
        let (a0, a1, ta) = bracket_clamped(&self.angle_deg, angle.value());
        let (w0, w1, tw) = bracket_clamped(&self.wavelength_nm, wavelength.value());

        let v00 = self.data[a0 * nw + w0];
        let v01 = self.data[a0 * nw + w1];
        let v10 = self.data[a1 * nw + w0];
        let v11 = self.data[a1 * nw + w1];

        let row0 = v00 + tw * (v01 - v00);
        let row1 = v10 + tw * (v11 - v10);
        row0 + ta * (row1 - row0)
    }

    /// [`Self::lookup`] at every nanometre of the band.
    pub fn at_angle(&self, angle: Degrees) -> Samples {
        let (low, high, t) = bracket_clamped(&self.angle_deg, angle.value());
        let [low, high] = [low, high].map(|angle| &self.in_band[angle]);
        std::array::from_fn(|i| low[i] + t * (high[i] - low[i]))
    }
}

impl Default for ScatterGrid {
    fn default() -> Self {
        Self::new()
    }
}

fn bracket_clamped(axis: &[f64], value: f64) -> (usize, usize, f64) {
    debug_assert!(!axis.is_empty());
    if value <= axis[0] {
        return (0, 0, 0.0);
    }
    let last = axis.len() - 1;
    if value >= axis[last] {
        return (last, last, 0.0);
    }
    let upper = axis.partition_point(|&x| x <= value);
    let lower = upper - 1;
    let denom = axis[upper] - axis[lower];
    let t = if denom > 0.0 {
        (value - axis[lower]) / denom
    } else {
        0.0
    };
    (lower, upper, t.clamp(0.0, 1.0))
}

fn parse_grid(raw: &str, file: &'static str) -> Result<ScatterGrid> {
    let mut lines = raw.lines().filter_map(|line| {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            None
        } else {
            Some(t)
        }
    });

    let dims = lines
        .next()
        .ok_or_else(|| parse_err(file, "missing dimensions"))?;
    let dims = parse_usizes(dims, file, "dimensions")?;
    if dims.len() != 2 || dims[0] == 0 || dims[1] == 0 {
        return Err(parse_err(file, "dimensions must contain two values"));
    }
    let (n_wavelength, n_angle) = (dims[0], dims[1]);

    let wavelength_um = parse_f64s(
        lines
            .next()
            .ok_or_else(|| parse_err(file, "missing wavelength axis"))?,
        file,
        "wavelength axis",
    )?;
    if wavelength_um.len() != n_wavelength {
        return Err(parse_err(file, "wavelength axis length mismatch"));
    }
    if wavelength_um.iter().any(|value| !value.is_finite())
        || !wavelength_um.windows(2).all(|pair| pair[0] < pair[1])
    {
        return Err(parse_err(
            file,
            "wavelength axis must be finite and strictly increasing",
        ));
    }
    let wavelength_nm: Vec<f64> = wavelength_um
        .into_iter()
        .map(|x| Micrometers::new(x).to::<Nanometer>().value())
        .collect();

    let angle_deg = parse_f64s(
        lines
            .next()
            .ok_or_else(|| parse_err(file, "missing angle axis"))?,
        file,
        "angle axis",
    )?;
    if angle_deg.len() != n_angle {
        return Err(parse_err(file, "angle axis length mismatch"));
    }
    if angle_deg.iter().any(|value| !value.is_finite())
        || !angle_deg.windows(2).all(|pair| pair[0] < pair[1])
    {
        return Err(parse_err(
            file,
            "angle axis must be finite and strictly increasing",
        ));
    }

    let mut wavelength_major = Vec::with_capacity(n_wavelength);
    for row_idx in 0..n_wavelength {
        let row = lines
            .next()
            .ok_or_else(|| parse_err(file, "premature EOF in grid data"))?;
        let values = parse_f64s(row, file, "grid row")?;
        if values.len() != n_angle {
            return Err(parse_err(
                file,
                format!("grid row {row_idx} length mismatch"),
            ));
        }
        if values
            .iter()
            .any(|value| !value.is_finite() || *value < 0.0)
        {
            return Err(parse_err(
                file,
                format!("grid row {row_idx} contains invalid values"),
            ));
        }
        wavelength_major.push(values);
    }
    if lines.next().is_some() {
        return Err(parse_err(file, "unexpected data after grid rows"));
    }

    let mut data = Vec::with_capacity(n_angle * n_wavelength);
    for angle_idx in 0..n_angle {
        for row in wavelength_major.iter().take(n_wavelength) {
            data.push(row[angle_idx]);
        }
    }

    let mut grid = ScatterGrid {
        angle_deg,
        wavelength_nm,
        data,
        in_band: Vec::new(),
    };
    let row = |&angle| std::array::from_fn(|i| grid.lookup(Degrees::new(angle), wavelength(i)));
    grid.in_band = grid.angle_deg.iter().map(row).collect();
    Ok(grid)
}

fn parse_f64s(row: &str, file: &'static str, label: &'static str) -> Result<Vec<f64>> {
    row.split_whitespace()
        .map(|x| {
            x.parse::<f64>()
                .map_err(|_| parse_err(file, format!("bad {label} value: {x:?}")))
        })
        .collect()
}

fn parse_usizes(row: &str, file: &'static str, label: &'static str) -> Result<Vec<usize>> {
    row.split_whitespace()
        .map(|x| {
            x.parse::<usize>()
                .map_err(|_| parse_err(file, format!("bad {label} value: {x:?}")))
        })
        .collect()
}

fn parse_err(file: &'static str, message: impl Into<String>) -> NsbError {
    NsbError::DataParse {
        file,
        message: message.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use siderust::checksum::{sha256, to_hex};

    #[test]
    fn moonlight_scattering_checksums_match() {
        assert_eq!(
            to_hex(&sha256(MIE_RAW.as_bytes())),
            "8ac2548e2699dee1448f60d867d4c2fd5a49b4702dba63297972e81cb3cb4bbc"
        );
        assert_eq!(
            to_hex(&sha256(SSCAT_RAW.as_bytes())),
            "7251dd540a7dd0a10eceda9bec12e5061a1bbc29332ac2f92b44e4684f3cc050"
        );
    }

    #[test]
    fn moonlight_mie_phase_grid_loads_known_value() {
        let grid = ScatterGrid::mie_phase().unwrap();
        assert_eq!((grid.angle_deg.len(), grid.wavelength_nm.len()), (355, 36));
        let v = grid.lookup(Degrees::new(0.0), Nanometers::new(300.0));
        assert!((v - 154.664_001_7).abs() < 1.0e-6);
    }

    #[test]
    fn moonlight_scattering_correction_grid_loads_known_value() {
        let grid = ScatterGrid::multiple_scattering_correction().unwrap();
        assert_eq!((grid.angle_deg.len(), grid.wavelength_nm.len()), (16, 36));
        let v = grid.lookup(Degrees::new(0.0), Nanometers::new(300.0));
        assert!((v - 1.120_330_77).abs() < 1.0e-8);
    }

    #[test]
    fn moonlight_scattering_lookup_clamps_to_boundaries() {
        let grid = ScatterGrid::mie_phase().unwrap();
        let low = grid.lookup(Degrees::new(-10.0), Nanometers::new(100.0));
        let edge = grid.lookup(Degrees::new(0.0), Nanometers::new(300.0));
        assert!((low - edge).abs() < 1.0e-12);
    }

    #[test]
    fn one_angle_has_the_values_of_every_wavelength() {
        for grid in [
            ScatterGrid::mie_phase().unwrap(),
            ScatterGrid::multiple_scattering_correction().unwrap(),
        ] {
            for angle in [-1.0, 0.0, 0.123, 7.0, 91.7, 180.0, 181.0].map(Degrees::new) {
                for (i, value) in grid.at_angle(angle).into_iter().enumerate() {
                    let expected = grid.lookup(angle, wavelength(i));
                    assert!((value / expected - 1.0).abs() < 1.0e-14, "{angle} {i}");
                }
            }
        }
    }

    #[test]
    fn scattering_grid_parser_rejects_invalid_axes_values_and_trailing_data() {
        const FILE: &str = "test-scattering-grid.dat";
        let cases = [
            "2 2\n0.3 0.3\n0 180\n1 1\n1 1\n",
            "2 2\n0.3 0.65\n0 0\n1 1\n1 1\n",
            "2 2\n0.3 0.65\n0 180\n1 -1\n1 1\n",
            "2 2\n0.3 0.65\n0 180\n1 1\n1 1\nextra\n",
        ];
        for raw in cases {
            assert!(
                parse_grid(raw, FILE).is_err(),
                "accepted invalid grid: {raw}"
            );
        }
    }
}
