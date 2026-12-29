// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! How the emissions of PALACE change with the month, the hour of the night and the Sun.

use crate::error::{NsbError, Result};
use crate::units::SolarFluxUnits;
use serde::Deserialize;

/// Months of the year, and hours of the night in each one.
const MONTHS: u32 = 12;
const HOURS: u32 = 12;
pub(super) const CELLS: usize = (MONTHS * HOURS) as usize;

/// A month and an hour of the night.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ClimatologyCell(usize);

impl ClimatologyCell {
    /// The month, and the hour counted from the one that starts at 18:00. Both start at one.
    pub(crate) fn new(month: u32, hour: u32) -> Self {
        assert!((1..=MONTHS).contains(&month) && (1..=HOURS).contains(&hour));
        Self(((month - 1) * HOURS + hour - 1) as usize)
    }
}

/// An emission in one cell, relative to its reference intensity.
#[derive(Debug, Clone, Copy, Deserialize)]
pub(super) struct Variability {
    /// Mean at the reference solar flux.
    pub(super) mean: f64,
    /// Relative change of the mean for 100 sfu more.
    pub(super) solar_slope: f64,
    /// Standard deviation, relative to the mean at the reference solar flux.
    pub(super) sigma: f64,
}

impl Variability {
    fn is_valid(&self) -> bool {
        let is_size = |value: f64| value.is_finite() && value >= 0.0;
        is_size(self.mean) && self.solar_slope.is_finite() && is_size(self.sigma)
    }

    /// Mean and standard deviation for a solar flux above the reference (PALACE Eqs. 1
    /// and 2).
    ///
    /// The fit used 67–166 sfu. Extrapolated far enough, the line of some months and hours
    /// crosses zero. An intensity cannot be negative, so it stops at zero. The deviation
    /// does not depend on the solar flux.
    fn at(&self, excess: SolarFluxUnits) -> Result<[f64; 2]> {
        let mean = self.mean * (1.0 + self.solar_slope * (excess / SolarFluxUnits::new(100.0)));
        if !mean.is_finite() {
            return Err(NsbError::OutOfRange(format!(
                "the PALACE response is not finite {} sfu from its reference",
                excess.value()
            )));
        }
        Ok([mean.max(0.0), self.mean * self.sigma])
    }
}

/// Some emissions in every cell.
#[derive(Debug, Clone)]
pub(super) struct Climatology<const N: usize> {
    reference: SolarFluxUnits,
    cells: Vec<[Variability; N]>,
}

impl<const N: usize> Climatology<N> {
    /// `None` unless every cell, in the order of the months and their hours, is valid.
    pub(super) fn new(reference: SolarFluxUnits, cells: Vec<[Variability; N]>) -> Option<Self> {
        let valid = cells.len() == CELLS && cells.iter().flatten().all(Variability::is_valid);
        valid.then_some(Self { reference, cells })
    }

    /// Means of the emissions in a cell, and their standard deviations.
    pub(super) fn at(
        &self,
        cell: ClimatologyCell,
        solar_flux: SolarFluxUnits,
    ) -> Result<[[f64; N]; 2]> {
        let [mut mean, mut sigma] = [[0.0; N]; 2];
        for (i, emission) in self.cells[cell.0].iter().enumerate() {
            [mean[i], sigma[i]] = emission.at(solar_flux - self.reference)?;
        }
        Ok([mean, sigma])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    impl<const N: usize> Climatology<N> {
        pub(in crate::components::airglow) fn cells(
            &self,
        ) -> impl Iterator<Item = (ClimatologyCell, &[Variability; N])> {
            (0..).map(ClimatologyCell).zip(&self.cells)
        }
    }

    #[test]
    fn the_response_to_the_sun_stops_at_zero_and_must_be_finite() {
        let emission = Variability {
            mean: 2.0,
            solar_slope: -1.0,
            sigma: 0.25,
        };
        for (excess, mean) in [
            (-100.0, 4.0),
            (0.0, 2.0),
            (50.0, 1.0),
            (100.0, 0.0),
            (101.0, 0.0),
        ] {
            assert_eq!(
                emission.at(SolarFluxUnits::new(excess)).unwrap(),
                [mean, 0.5]
            );
        }
        for bad in [f64::NAN, f64::INFINITY] {
            assert!(matches!(
                emission.at(SolarFluxUnits::new(bad)),
                Err(NsbError::OutOfRange(_))
            ));
        }
    }

    #[test]
    fn a_climatology_has_a_valid_row_for_every_cell() {
        let row = [Variability {
            mean: 1.0,
            solar_slope: 0.5,
            sigma: 0.3,
        }];
        let is_valid = |rows| Climatology::new(SolarFluxUnits::new(100.0), rows).is_some();
        assert!(is_valid(vec![row; 144]));
        assert!(!is_valid(vec![row; 143]));
        for change in [
            |v: &mut Variability| v.mean = -1.0,
            |v: &mut Variability| v.solar_slope = f64::NAN,
            |v: &mut Variability| v.sigma = f64::INFINITY,
        ] {
            let mut rows = vec![row; 144];
            change(&mut rows[70][0]);
            assert!(!is_valid(rows));
        }
        assert_eq!(ClimatologyCell::new(1, 1), ClimatologyCell(0));
        assert_eq!(ClimatologyCell::new(2, 1), ClimatologyCell(12));
        assert_eq!(ClimatologyCell::new(12, 12), ClimatologyCell(143));
    }
}
