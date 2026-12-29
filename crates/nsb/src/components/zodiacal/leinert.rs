// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Brightness of the zodiacal light over the sky (Leinert et al. 1998).
//!
//! The brightness at 500 nm depends on the ecliptic latitude `β` and on the longitude
//! from the Sun `λ − λ_sun`. [`Leinert1998Grid`] interpolates it linearly in steps of 5°.
//!
//! # Published tables
//!
//! The grid joins two tables, both in S10 units (stars of magnitude 10 per square
//! degree):
//!
//! - Levasseur-Regourd & Dumont (1980), Table 2, in steps of 5°. It has no values near
//!   the Sun.
//! - Leinert et al. (1998), Table 16, an update of the former in steps of 5° to 15°. It
//!   comes as close as 14° to the Sun.
//!
//! The grid returns every value of the update. Leinert et al. refer to the older table
//! for the finer steps, so between the values of the update the grid takes the older
//! ones, shifted by the change that the update makes around them.
//!
//! Neither table has values for the eight steps closest to the Sun. They repeat the
//! nearest published longitude at the same latitude, which is a lower limit. They only
//! affect directions within 18° of the Sun, which are below the horizon during
//! astronomical night.
//!
//! # Distance to the Sun
//!
//! The table holds for an observer at 1 au (Leinert et al. 1998, Eq. 14). At a
//! distance `r` the brightness is `(r / 1 au)^-2.3` times higher in every direction.
//! The Helios probes measured the exponent, −2.3 ± 0.05, between 0.3 and 1 au and
//! from 16° to 160° from the Sun (Leinert et al. 1981). On the Earth the factor goes
//! from 0.963 in July to 1.040 in January.
//!
//! # References
//!
//! - A. C. Levasseur-Regourd & R. Dumont, "Absolute photometry of zodiacal light", *A&A*
//!   84 (1980) 277–279.
//! - Ch. Leinert et al., "The zodiacal light from 1.0 to 0.3 A.U. as observed by the
//!   HELIOS space probes", *A&A* 103 (1981) 177–188.
//! - Ch. Leinert et al., "The 1997 reference of diffuse night sky brightness", *A&AS* 127
//!   (1998) 1–99.

use std::sync::OnceLock;

use crate::error::{NsbError, Result};
use crate::units::angular::{Degree, Degrees, Radians};
use crate::units::radiometry::{S10s as S10, S10 as S10Unit};
use siderust::optica::data::Provenance;
use siderust::optica::grid::{Grid2D, OutOfRange};
use siderust::qtty::AstronomicalUnits;

/// A direction without a published value.
const NONE: f64 = 0.0;

/// Levasseur-Regourd & Dumont (1980), Table 2: longitudes from the Sun from 180° to 0°,
/// latitudes from 0° to 90°, both in steps of 5°.
#[rustfmt::skip]
const TABLE_1980: [[f64; 19]; 37] = [
    [ 180.,  166., 152., 139., 127., 116., 105.,  96.,  89.,  82.,  76.,  71.,  66.,  62., 59., 58., 58., 60., 63.], // 180°
    [ 169.,  163., 151., 138., 126., 115., 105.,  96.,  89.,  82.,  76.,  71.,  66.,  62., 59., 58., 58., 60., 63.], // 175°
    [ 161.,  158., 147., 135., 123., 114., 104.,  96.,  89.,  82.,  76.,  70.,  66.,  62., 59., 58., 58., 60., 63.], // 170°
    [ 153.,  150., 140., 129., 118., 110., 102.,  95.,  88.,  81.,  75.,  70.,  65.,  62., 59., 58., 58., 60., 63.], // 165°
    [ 147.,  144., 134., 122., 113., 106.,  98.,  93.,  86.,  80.,  75.,  69.,  65.,  61., 59., 58., 59., 61., 63.], // 160°
    [ 143.,  140., 130., 118., 110., 102.,  94.,  89.,  83.,  78.,  73.,  68.,  64.,  61., 58., 58., 59., 61., 63.], // 155°
    [ 140.,  139., 129., 116., 107.,  99.,  91.,  86.,  80.,  75.,  71.,  67.,  63.,  60., 58., 58., 59., 61., 63.], // 150°
    [ 139.,  138., 129., 115., 106.,  97.,  89.,  83.,  77.,  73.,  69.,  65.,  62.,  60., 58., 58., 59., 61., 63.], // 145°
    [ 139.,  138., 129., 115., 105.,  96.,  87.,  81.,  75.,  71.,  67.,  64.,  62.,  60., 58., 59., 60., 61., 63.], // 140°
    [ 140.,  139., 130., 115., 105.,  95.,  86.,  80.,  74.,  70.,  66.,  63.,  61.,  59., 58., 59., 60., 62., 63.], // 135°
    [ 141.,  140., 132., 116., 105.,  95.,  86.,  80.,  74.,  69.,  65.,  63.,  61.,  60., 59., 60., 60., 62., 63.], // 130°
    [ 144.,  142., 135., 118., 106.,  96.,  87.,  80.,  74.,  69.,  65.,  63.,  61.,  60., 59., 60., 61., 62., 63.], // 125°
    [ 147.,  145., 138., 120., 108.,  98.,  88.,  81.,  75.,  70.,  66.,  63.,  61.,  60., 59., 60., 61., 62., 63.], // 120°
    [ 152.,  150., 143., 124., 111., 100.,  89.,  82.,  76.,  71.,  67.,  64.,  62.,  61., 60., 61., 61., 62., 63.], // 115°
    [ 158.,  156., 148., 128., 113., 101.,  91.,  84.,  78.,  73.,  68.,  65.,  63.,  61., 61., 61., 62., 62., 63.], // 110°
    [ 166.,  164., 154., 133., 117., 104.,  93.,  86.,  80.,  75.,  70.,  67.,  64.,  62., 61., 62., 62., 62., 63.], // 105°
    [ 175.,  172., 160., 137., 120., 107.,  96.,  89.,  82.,  77.,  72.,  68.,  65.,  63., 62., 62., 62., 62., 63.], // 100°
    [ 187.,  184., 168., 144., 125., 111.,  99.,  92.,  84.,  79.,  74.,  70.,  66.,  64., 63., 63., 62., 63., 63.], // 95°
    [ 202.,  196., 176., 151., 130., 115., 103.,  95.,  87.,  81.,  76.,  72.,  68.,  66., 64., 64., 63., 63., 63.], // 90°
    [ 219.,  211., 186., 158., 137., 121., 108.,  99.,  90.,  84.,  79.,  74.,  70.,  68., 65., 64., 63., 63., 63.], // 85°
    [ 239.,  227., 197., 167., 144., 127., 113., 103.,  94.,  87.,  82.,  77.,  72.,  70., 67., 65., 64., 63., 63.], // 80°
    [ 264.,  248., 210., 177., 153., 134., 118., 107.,  98.,  91.,  85.,  79.,  74.,  71., 68., 66., 64., 63., 63.], // 75°
    [ 296.,  273., 228., 188., 162., 142., 124., 112., 103.,  95.,  88.,  82.,  77.,  73., 69., 67., 65., 64., 63.], // 70°
    [ 338.,  305., 250., 205., 174., 152., 133., 120., 109.,  99.,  92.,  85.,  79.,  75., 70., 68., 65., 64., 63.], // 65°
    [ 394.,  342., 275., 228., 190., 163., 143., 129., 116., 105.,  96.,  89.,  82.,  77., 72., 69., 66., 64., 63.], // 60°
    [ 470.,  395., 310., 253., 209., 179., 158., 140., 125., 113., 103.,  93.,  85.,  79., 74., 70., 66., 64., 63.], // 55°
    [ 572.,  458., 355., 285., 238., 200., 173., 152., 135., 120., 108.,  98.,  89.,  82., 76., 71., 67., 65., 63.], // 50°
    [ 712.,  550., 422., 335., 270., 228., 195., 168., 146., 130., 115., 103.,  92.,  84., 78., 72., 67., 65., 63.], // 45°
    [ 920.,  695., 510., 400., 316., 262., 220., 186., 160., 140., 123., 108.,  95.,  87., 80., 74., 68., 65., 63.], // 40°
    [1275.,  905., 630., 495., 384., 312., 250., 208., 177., 151., 132., 113.,  99.,  90., 82., 75., 69., 66., 63.], // 35°
    [1930., 1210., 825., 615., 475., 370., 285., 230., 194., 162., 140., 119., 103.,  93., 84., 76., 70., 66., 63.], // 30°
    [ NONE,  NONE, NONE, NONE, 580., 425., 320., 253., 209., 174., 150., 126., 107.,  96., 86., 78., 72., 67., 63.], // 25°
    [ NONE,  NONE, NONE, NONE, NONE, 490., 355., 278., 226., 185., 157., 130., 111.,  98., 88., 79., 73., 67., 63.], // 20°
    [ NONE,  NONE, NONE, NONE, NONE, NONE, 410., 310., 242., 196., 162., 136., 115., 100., 89., 80., 73., 67., 63.], // 15°
    [ NONE,  NONE, NONE, NONE, NONE, NONE, 460., 340., 260., 206., 167., 138., 117., 102., 90., 80., 74., 68., 63.], // 10°
    [ NONE,  NONE, NONE, NONE, NONE, NONE, 490., 355., 271., 212., 169., 139., 118., 103., 90., 80., 74., 68., 63.], // 5°
    [ NONE,  NONE, NONE, NONE, NONE, NONE, 500., 360., 275., 215., 170., 140., 118., 103., 90., 80., 74., 68., 63.], // 0°
];

/// Longitudes from the Sun, in degrees, of the rows of [`TABLE_1998`].
const LONGITUDES_1998: [f64; 19] = [
    180., 165., 150., 135., 120., 105., 90., 75., 60., 45., 40., 35., 30., 25., 20., 15., 10., 5.,
    0.,
];

/// Latitudes, in degrees, of the columns of [`TABLE_1998`].
const LATITUDES_1998: [f64; 11] = [0., 5., 10., 15., 20., 25., 30., 45., 60., 75., 90.];

/// Leinert et al. (1998), Table 16 and the brightness at the pole.
#[rustfmt::skip]
const TABLE_1998: [[f64; 11]; 19] = [
    [ 180.,  166.,  152.,  139.,  127., 116., 105.,  82.,  65., 56., 60.], // 180°
    [ 153.,  150.,  140.,  129.,  118., 110., 102.,  81.,  64., 56., 60.], // 165°
    [ 140.,  139.,  129.,  116.,  107.,  99.,  91.,  75.,  62., 56., 60.], // 150°
    [ 140.,  139.,  130.,  115.,  105.,  95.,  86.,  70.,  60., 57., 60.], // 135°
    [ 147.,  145.,  138.,  120.,  108.,  98.,  88.,  70.,  60., 58., 60.], // 120°
    [ 166.,  164.,  154.,  133.,  117., 104.,  93.,  75.,  64., 60., 60.], // 105°
    [ 202.,  196.,  176.,  151.,  130., 115., 103.,  81.,  67., 62., 60.], // 90°
    [ 264.,  248.,  210.,  177.,  153., 134., 118.,  91.,  73., 64., 60.], // 75°
    [ 395.,  345.,  275.,  228.,  190., 163., 143., 105.,  81., 67., 60.], // 60°
    [ 710.,  570.,  435.,  345.,  278., 228., 195., 130.,  91., 70., 60.], // 45°
    [ 925.,  735.,  545.,  415.,  325., 264., 220., 140.,  94., 72., 60.], // 40°
    [1290.,  990.,  710.,  530.,  400., 310., 250., 151.,  98., 73., 60.], // 35°
    [1940., 1460.,  955.,  660.,  480., 365., 285., 162., 102., 74., 60.], // 30°
    [3000., 2210., 1350.,  860.,  585., 425., 320., 174., 106., 76., 60.], // 25°
    [5000., 3500., 1880., 1100.,  710., 495., 355., 185., 110., 77., 60.], // 20°
    [9000., 5300., 2690., 1450.,  870., 590., 410., 196., 114., 78., 60.], // 15°
    [ NONE,  NONE, 3700., 1930., 1070., 675., 460., 206., 116., 78., 60.], // 10°
    [ NONE,  NONE,  NONE, 2300., 1200., 740., 490., 212., 117., 78., 60.], // 5°
    [ NONE,  NONE,  NONE, 2450., 1260., 770., 500., 215., 117., 78., 60.], // 0°
];

/// Re-exported as the canonical name used by zodiacal spectrum calculations.
pub(super) use crate::units::S10_TO_W_M2_SR_UM as LEINERT_S10_TO_W_M2_SR_UM;

/// x-axis = β [deg, ascending], y-axis = λ-λ_sun [deg, descending].
type LeinertGrid = Grid2D<Degree, Degree, S10Unit>;

/// Thread-safe handle to the lazily-initialised Leinert (1998) S10 grid.
pub(crate) struct Leinert1998Grid;

impl Leinert1998Grid {
    /// S10 brightness at 500 nm for an observer at `sun_distance` from the Sun.
    ///
    /// # Errors
    ///
    /// The same as [`Self::lookup_s10`].
    pub(crate) fn brightness(
        beta: Radians,
        delta_lambda: Radians,
        sun_distance: AstronomicalUnits,
    ) -> Result<S10> {
        Ok(Self::lookup_s10(beta, delta_lambda)? * distance_factor(sun_distance))
    }

    /// Bilinear interpolation in the published tables at `(β [rad], (λ−λ_sun) [rad])`.
    ///
    /// Returns the S10 brightness at 500 nm and 1 au. Inputs are in radians; the
    /// function converts them to degrees internally before querying the grid.
    ///
    /// # Errors
    ///
    /// Returns [`NsbError::OutOfRange`] if `beta` or `delta_lambda` is not
    /// finite, or if `|β| > 90°`.
    pub(super) fn lookup_s10(beta: Radians, delta_lambda: Radians) -> Result<S10> {
        if !beta.is_finite() {
            return Err(NsbError::OutOfRange(format!(
                "β={} rad is not finite",
                beta.value()
            )));
        }
        if !delta_lambda.is_finite() {
            return Err(NsbError::OutOfRange(format!(
                "Δλ={} rad is not finite",
                delta_lambda.value()
            )));
        }
        let beta_abs = beta.abs().to::<Degree>();
        let dl_abs = delta_lambda.abs().to::<Degree>().min(Degrees::new(180.0));
        if beta_abs > Degrees::new(90.0) {
            return Err(NsbError::OutOfRange(format!(
                "β={}° not in [0,90]",
                beta_abs.value()
            )));
        }
        Ok(grid().interp_at(beta_abs, dl_abs))
    }
}

/// Brightness at a distance from the Sun, relative to the table.
pub(super) fn distance_factor(sun_distance: AstronomicalUnits) -> f64 {
    sun_distance.value().powf(-2.3)
}

fn grid() -> &'static LeinertGrid {
    static G: OnceLock<LeinertGrid> = OnceLock::new();
    G.get_or_init(|| {
        let latitudes: Vec<f64> = (0..19).map(|j| f64::from(j) * 5.0).collect();
        let longitudes: Vec<f64> = (0..37).map(|i| 180.0 - f64::from(i) * 5.0).collect();
        new_grid(&latitudes, &longitudes, merged_table().as_flattened())
            .with_provenance(Provenance::cited("Levasseur-Regourd+1980, Leinert+1998"))
    })
}

fn new_grid(latitudes: &[f64], longitudes: &[f64], values: &[f64]) -> LeinertGrid {
    Grid2D::from_raw_row_major(latitudes, longitudes, values, OutOfRange::ClampToEndpoints)
        .expect("the published tables have valid axes")
}

/// Both tables in one, with the rows and columns of [`TABLE_1980`].
fn merged_table() -> [[f64; 19]; 37] {
    let mut update = TABLE_1998;
    let mut change = Vec::new();
    for (i, longitude) in LONGITUDES_1998.into_iter().enumerate() {
        let older = &TABLE_1980[(180.0 - longitude) as usize / 5];
        for (j, latitude) in LATITUDES_1998.into_iter().enumerate() {
            // Rows go towards the Sun: a missing value repeats the last published one.
            if update[i][j] == NONE {
                update[i][j] = update[i - 1][j];
            }
            change.push(update[i][j] - older[latitude as usize / 5]);
        }
    }
    let change = new_grid(&LATITUDES_1998, &LONGITUDES_1998, &change);
    std::array::from_fn(|i| {
        std::array::from_fn(|j| {
            let [latitude, longitude] = [5.0 * j as f64, 180.0 - 5.0 * i as f64];
            let change = change.interp_at(Degrees::new(latitude), Degrees::new(longitude));
            TABLE_1980[i][j] + change.value()
        })
    })
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;

    /// The same interpolation as the grid, in plain arithmetic.
    pub(crate) fn reference_lookup_s10(beta_rad: f64, delta_lambda_rad: f64) -> f64 {
        static TABLE: OnceLock<[[f64; 19]; 37]> = OnceLock::new();
        let table = TABLE.get_or_init(merged_table);
        let x = beta_rad.to_degrees().abs() / 5.0;
        let y = 36.0 - delta_lambda_rad.to_degrees().abs().min(180.0) / 5.0;
        let [j, i] = [(x as usize).min(17), (y as usize).min(35)];
        let [tx, ty] = [x - j as f64, y - i as f64];
        let along = |row: [f64; 19]| row[j] + (row[j + 1] - row[j]) * tx;
        along(table[i]) + (along(table[i + 1]) - along(table[i])) * ty
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Leinert et al. (1998), Table 17: the map of Table 16 in units of
    /// 1e-8 W m^-2 sr^-1 um^-1, without the value at the pole.
    #[rustfmt::skip]
    const TABLE_17: [[f64; 10]; 19] = [
        [  230.,  212.,  195.,  178.,  163., 148., 134., 105.,  83.,  72.], // 180°
        [  196.,  192.,  179.,  165.,  151., 141., 131., 104.,  82.,  72.], // 165°
        [  179.,  178.,  165.,  148.,  137., 127., 116.,  96.,  79.,  72.], // 150°
        [  179.,  178.,  166.,  147.,  134., 122., 110.,  90.,  77.,  73.], // 135°
        [  188.,  186.,  177.,  154.,  138., 125., 113.,  90.,  77.,  74.], // 120°
        [  212.,  210.,  197.,  170.,  150., 133., 119.,  96.,  82.,  77.], // 105°
        [  259.,  251.,  225.,  193.,  166., 147., 132., 104.,  86.,  79.], // 90°
        [  338.,  317.,  269.,  227.,  196., 172., 151., 116.,  93.,  82.], // 75°
        [  505.,  442.,  352.,  292.,  243., 209., 183., 134., 104.,  86.], // 60°
        [  910.,  730.,  555.,  442.,  356., 292., 250., 166., 116.,  90.], // 45°
        [ 1180.,  940.,  700.,  530.,  416., 338., 282., 179., 120.,  92.], // 40°
        [ 1650., 1270.,  910.,  680.,  510., 397., 320., 193., 125.,  93.], // 35°
        [ 2480., 1870., 1220.,  845.,  615., 467., 365., 207., 131.,  95.], // 30°
        [ 3840., 2830., 1730., 1100.,  749., 545., 410., 223., 136.,  97.], // 25°
        [ 6400., 4480., 2410., 1410.,  910., 635., 454., 237., 141.,  99.], // 20°
        [11500., 6780., 3440., 1860., 1110., 755., 525., 251., 146., 100.], // 15°
        [  NONE,  NONE, 4740., 2470., 1370., 865., 590., 264., 148., 100.], // 10°
        [  NONE,  NONE,  NONE, 2940., 1540., 945., 625., 271., 150., 100.], // 5°
        [  NONE,  NONE,  NONE, 3140., 1610., 985., 640., 275., 150., 100.], // 0°
    ];

    fn at(latitude: f64, longitude: f64) -> f64 {
        grid()
            .interp_at(Degrees::new(latitude), Degrees::new(longitude))
            .value()
    }

    fn elongation(latitude: f64, longitude: f64) -> f64 {
        let [latitude, longitude] = [latitude, longitude].map(f64::to_radians);
        (latitude.cos() * longitude.cos()).acos().to_degrees()
    }

    #[test]
    fn every_value_of_1998_is_returned() {
        let mut directions = 0;
        for (i, longitude) in LONGITUDES_1998.into_iter().enumerate() {
            let [values, energies] = [&TABLE_1998[i][..], &TABLE_17[i][..]];
            for (latitude, &value) in LATITUDES_1998.into_iter().zip(values) {
                if value != NONE {
                    assert_eq!(at(latitude, longitude), value, "{latitude}, {longitude}");
                    directions += 1;
                }
            }
            // The paper prints the map twice. One S10 is 1.28 units of the second table,
            // which has at most three significant digits.
            for (value, energy) in values.iter().zip(energies) {
                let error = (value * 1.28 - energy).abs();
                assert!(
                    error <= 0.5 + 0.012 * energy,
                    "{longitude}: {value}, {energy}"
                );
            }
        }
        assert_eq!(directions, 182 + 19);
    }

    #[test]
    fn the_finer_steps_follow_the_table_of_1980() {
        let mut steps = 0;
        for (i, row) in TABLE_1980.into_iter().enumerate() {
            for (j, value) in row.into_iter().enumerate() {
                let [latitude, longitude] = [5.0 * j as f64, 180.0 - 5.0 * i as f64];
                if !(LATITUDES_1998.contains(&latitude) && LONGITUDES_1998.contains(&longitude)) {
                    let change = at(latitude, longitude) / value - 1.0;
                    assert!((-0.05..0.032).contains(&change), "{latitude}, {longitude}");
                    steps += 1;
                }
            }
        }
        assert_eq!(steps, 37 * 19 - 19 * 11);
        // Values that an earlier version of this grid had copied wrong.
        assert_eq!(at(30.0, 65.0), 133.0);
        assert_eq!(at(35.0, 50.0), 152.0);
        // The update takes 1 S10 off at 60 degrees of latitude and 2 at 75.
        assert!((at(65.0, 85.0) - (68.0 - 4.0 / 3.0)).abs() < 1.0e-12);
    }

    #[test]
    fn the_brightness_has_no_steps() {
        for latitude in [0.0, 2.0, 7.0, 12.0, 17.0, 22.0, 27.0, 40.0, 70.0] {
            for i in 0..18_000 {
                let longitude = f64::from(i) * 0.01;
                let [near, far] = [at(latitude, longitude), at(latitude, longitude + 0.01)];
                assert!((near / far - 1.0).abs() < 0.003, "{latitude}, {longitude}");
            }
        }
    }

    #[test]
    fn missing_values_only_affect_directions_close_to_the_sun() {
        let mut missing = 0;
        for (i, longitude) in LONGITUDES_1998.into_iter().enumerate() {
            for (j, latitude) in LATITUDES_1998.into_iter().enumerate() {
                if TABLE_1998[i][j] == NONE {
                    missing += 1;
                    assert_eq!(at(latitude, longitude), at(latitude, longitude + 5.0));
                    // The farthest direction from the Sun that this value can affect.
                    assert!(elongation(latitude + 5.0, longitude + 5.0) < 18.0);
                }
            }
        }
        assert_eq!(missing, 8);
    }
}
