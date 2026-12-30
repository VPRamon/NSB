// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! What the aerosol of every place has in common: how it scatters light and thins out.
//!
//! How much of it there is belongs to each [`AtmosphericConditions`](super::AtmosphericConditions).

use crate::error::{NsbError, Result};
use crate::transport::gauss_unit_interval;
use siderust::qtty::{Degrees, Kilometers, Micrometers, Nanometer, Nanometers};
use std::sync::OnceLock;

/// Share of the light removed by the aerosol that it scatters. It absorbs the rest.
///
/// The median of satellite measurements around Cerro Paranal, which go from 0.90 to 0.99:
/// Section 2.4.1 of Jones et al. (2013), A&A 560, A91.
pub(crate) const SCATTERED_SHARE: f64 = 0.97;

/// Height above the observer in which the aerosol falls by a factor e: the troposphere of
/// Elterman (1966), as in Section 2.4.1 of Jones et al. (2013).
pub(crate) const SCALE_HEIGHT: Kilometers = Kilometers::new(1.2);

const FILE: &str = "moonlight_mie_nsb_v1.dat";
const TABLE: &str = include_str!("../../data/moonlight_mie_nsb_v1.dat");

/// Phase function of the aerosol, whose mean over the sphere is one.
///
/// `docs/nsb_components/moonlight/mie-phase-validation.md` says where it comes from.
#[derive(Debug)]
pub(crate) struct AerosolPhase {
    angle_deg: Vec<f64>,
    wavelength_nm: Vec<f64>,
    data: Vec<f64>,
}

impl AerosolPhase {
    pub(crate) fn bundled() -> &'static Self {
        static BUNDLED: OnceLock<AerosolPhase> = OnceLock::new();
        BUNDLED.get_or_init(|| parse_grid(TABLE, FILE).expect("bundled aerosol phase function"))
    }

    pub(crate) fn lookup(&self, angle: Degrees, wavelength: Nanometers) -> f64 {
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

    /// Mean over the sphere of the function times each Legendre polynomial.
    pub(crate) fn legendre<const N: usize>(&self, wavelength: Nanometers) -> [f64; N] {
        // Three points are enough between angles that are close to each other.
        let points = gauss_unit_interval(3).expect("the roots of a polynomial of degree 3");
        let mut means = [0.0; N];
        for pair in self.angle_deg.windows(2) {
            let [start, width] = [pair[0], pair[1] - pair[0]].map(Degrees::new);
            for (position, weight) in &points {
                let angle = start + width * *position;
                let (sine, cosine) = angle.sin_cos();
                let part = self.lookup(angle, wavelength) * sine * width.value() * weight;
                let (mut now, mut next) = (part, part * cosine);
                for (l, mean) in means.iter_mut().enumerate() {
                    *mean += now;
                    let l = l as f64;
                    (now, next) = (
                        next,
                        ((2.0 * l + 3.0) * cosine * next - (l + 1.0) * now) / (l + 2.0),
                    );
                }
            }
        }
        // The first one is the mean of the function, which is one.
        means.map(|mean| mean / means[0])
    }

    /// The same function at a few wavelengths, for many angles.
    pub(crate) fn at<const N: usize>(&self, wavelengths: [Nanometers; N]) -> AerosolCurves<N> {
        let values = |&angle| wavelengths.map(|w| self.lookup(Degrees::new(angle), w));
        AerosolCurves {
            values: self.angle_deg.iter().map(values).collect(),
            angle_deg: self.angle_deg.clone(),
        }
    }
}

/// Phase function of the aerosol at `N` wavelengths, with straight lines between its angles.
#[derive(Debug)]
pub(crate) struct AerosolCurves<const N: usize> {
    pub(crate) angle_deg: Vec<f64>,
    values: Vec<[f64; N]>,
}

impl<const N: usize> AerosolCurves<N> {
    /// Values of all the wavelengths at a scattering angle.
    pub(crate) fn toward(&self, angle: Degrees) -> [f64; N] {
        let (low, high, t) = bracket_clamped(&self.angle_deg, angle.value());
        let [low, high] = [low, high].map(|angle| &self.values[angle]);
        std::array::from_fn(|i| low[i] + t * (high[i] - low[i]))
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

fn parse_grid(raw: &str, file: &'static str) -> Result<AerosolPhase> {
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

    Ok(AerosolPhase {
        angle_deg,
        wavelength_nm,
        data,
    })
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
    use crate::checksum::sha256_hex;

    #[test]
    fn the_bundled_table_is_the_validated_one() {
        assert_eq!(
            sha256_hex(TABLE.as_bytes()),
            "8ac2548e2699dee1448f60d867d4c2fd5a49b4702dba63297972e81cb3cb4bbc"
        );
        let phase = AerosolPhase::bundled();
        assert_eq!(
            (phase.angle_deg.len(), phase.wavelength_nm.len()),
            (355, 36)
        );
        let forward = phase.lookup(Degrees::new(0.0), Nanometers::new(300.0));
        assert!((forward - 154.664_001_7).abs() < 1.0e-6);
    }

    #[test]
    fn the_phase_function_has_a_mean_of_one_over_the_sphere() {
        let wavelengths = [350.0, 551.0, 650.0].map(Nanometers::new);
        let curves = AerosolPhase::bundled().at(wavelengths);
        let steps = 200_000;
        let step = std::f64::consts::PI / f64::from(steps);
        let mut mean = [0.0; 3];
        for i in 0..steps {
            let angle = (f64::from(i) + 0.5) * step;
            let values = curves.toward(Degrees::new(angle.to_degrees()));
            for (mean, value) in mean.iter_mut().zip(values) {
                *mean += 0.5 * value * angle.sin() * step;
            }
        }
        // The generator normalises the points of the table, not the lines between them.
        for mean in mean {
            assert!((mean - 1.0).abs() < 2.0e-4, "{mean}");
        }
    }

    #[test]
    fn the_curves_have_the_values_of_the_table_and_end_at_its_borders() {
        let wavelengths = [100.0, 300.0, 444.4, 650.0, 700.0].map(Nanometers::new);
        let phase = AerosolPhase::bundled();
        let curves = phase.at(wavelengths);
        for angle in [-1.0, 0.0, 0.123, 7.0, 91.7, 180.0, 181.0].map(Degrees::new) {
            let expected = wavelengths.map(|wavelength| phase.lookup(angle, wavelength));
            for (value, expected) in curves.toward(angle).into_iter().zip(expected) {
                assert!((value / expected - 1.0).abs() < 1.0e-14, "{angle}");
            }
        }
        // 300 nm is the first wavelength of the table, and 650 nm the last one.
        let forward = curves.toward(Degrees::new(-1.0));
        assert!((forward[0] / forward[1] - 1.0).abs() < 1.0e-14);
        assert_eq!(forward[4], forward[3]);
    }

    #[test]
    fn a_table_with_wrong_axes_or_values_is_an_error() {
        for raw in [
            "2 2\n0.3 0.3\n0 180\n1 1\n1 1\n",
            "2 2\n0.3 0.65\n0 0\n1 1\n1 1\n",
            "2 2\n0.3 0.65\n0 180\n1 -1\n1 1\n",
            "2 2\n0.3 0.65\n0 180\n1 1\n1 1\nextra\n",
        ] {
            assert!(parse_grid(raw, "test.dat").is_err(), "accepted: {raw}");
        }
    }
}
