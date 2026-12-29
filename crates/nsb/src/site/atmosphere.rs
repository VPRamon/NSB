// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Shared atmospheric assumptions for site-aware NSB components.
//!
//! These conditions are intentionally component-neutral. Every component uses the
//! pressure and the aerosol of the selected site profile.

use crate::{NsbError, Result};

use siderust::atmosphere::{
    mie_optical_depth, rayleigh_optical_depth_bodhaine99, AtmosphereProfile, MieParams,
    DEFAULT_SCALE_HEIGHT,
};
use siderust::coordinates::centers::Geodetic;
use siderust::coordinates::frames::ECEF;
use siderust::qtty::{Hectopascals, Kilometer, Kilometers, Meters, Nanometers, OpticalDepths};

const SEA_LEVEL_PRESSURE: Hectopascals = Hectopascals::new(1013.25);
const PRESSURE_SCALE_HEIGHT: Meters = Meters::new(8_400.0);

/// Aerosol of Cerro Paranal: 0.013 mag per airmass at 1 µm and a slope of −1.38, from
/// Section 5 of Patat et al. (2011), A&A 527, A91. The fit starts at 400 nm.
const PARANAL_AEROSOL: MieParams = MieParams {
    tau0: OpticalDepths::new(0.027_322),
    alpha: -1.38,
    lambda_ref: Nanometers::new(550.0),
};

/// Atmospheric inputs shared by NSB components that model scattering.
///
/// Observer altitude is deliberately not stored here. Site geometry remains
/// tied to the [`Geodetic`] observer passed to the component or evaluator.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct AtmosphericConditions {
    /// Surface pressure used for Rayleigh scattering.
    pub surface_pressure: Hectopascals,
    /// Rayleigh atmospheric scale height.
    pub rayleigh_scale_height: Kilometers,
    /// Aerosol optical-depth and phase-function parameters.
    pub mie_params: MieParams,
}

/// Bodhaine Rayleigh optical depth for conditions whose pressure is already local.
///
/// `AtmosphericConditions::surface_pressure` represents the local atmospheric
/// column selected by the site profile. Siderust's Bodhaine helper also applies
/// an exponential reduction from observer altitude, so supplying both local
/// pressure and the query altitude would reduce the Rayleigh column twice.
pub(crate) fn rayleigh_optical_depth_local_pressure(
    wavelength: Nanometers,
    atmosphere: AtmosphericConditions,
) -> OpticalDepths {
    rayleigh_optical_depth_bodhaine99(
        wavelength,
        atmosphere.surface_pressure,
        Kilometers::new(0.0),
        atmosphere.rayleigh_scale_height,
    )
}

impl AtmosphericConditions {
    /// Convert a Siderust profile while intentionally discarding its altitude.
    pub fn from_profile_without_altitude(profile: AtmosphereProfile) -> Self {
        Self {
            surface_pressure: profile.surface_pressure,
            rayleigh_scale_height: profile.rayleigh_scale_height,
            mie_params: profile.mie_params,
        }
    }

    /// Clear sky of a place of which only the height is known.
    ///
    /// The pressure is the average one at that height. The aerosol is the clean continental
    /// one of Hess et al. (1998) above it, so a high place has less. Neither is a
    /// measurement of the place, which can have several times more dust or haze.
    pub fn generic_clear_sky(location: Geodetic<ECEF>) -> Self {
        Self::of_pressure(generic_pressure(location))
    }

    /// Clear sky of a place with a known pressure.
    ///
    /// It has the aerosol of [`generic_clear_sky`](Self::generic_clear_sky) at the height
    /// where this is the average pressure.
    pub fn clear_sky_with_pressure(surface_pressure: Hectopascals) -> Result<Self> {
        validate_positive_finite(surface_pressure.value(), "surface pressure")?;
        Ok(Self::of_pressure(surface_pressure))
    }

    fn of_pressure(surface_pressure: Hectopascals) -> Self {
        Self {
            surface_pressure,
            rayleigh_scale_height: DEFAULT_SCALE_HEIGHT,
            mie_params: generic_aerosol(surface_pressure),
        }
    }

    /// Clear sky of Cerro Paranal: 744 hPa and the aerosol of Patat et al. (2011).
    pub fn paranal_average() -> Self {
        Self {
            mie_params: PARANAL_AEROSOL,
            ..Self::from_profile_without_altitude(AtmosphereProfile::EL_PARANAL)
        }
    }

    /// Vertical optical depths of the molecules and of the aerosol.
    pub(crate) fn vertical_depths(&self, wavelength: Nanometers) -> [OpticalDepths; 2] {
        [
            rayleigh_optical_depth_local_pressure(wavelength, *self),
            mie_optical_depth(&self.mie_params, wavelength),
        ]
    }

    pub(crate) fn validate(&self) -> Result<()> {
        validate_positive_finite(self.surface_pressure.value(), "surface pressure")?;
        validate_positive_finite(self.rayleigh_scale_height.value(), "Rayleigh scale height")?;
        let mie = self.mie_params;
        if !mie.tau0.value().is_finite() || mie.tau0.value() < 0.0 {
            return Err(NsbError::OutOfRange(
                "Mie optical depth must be finite and nonnegative".to_owned(),
            ));
        }
        if !mie.alpha.is_finite() {
            return Err(NsbError::OutOfRange(
                "Mie wavelength exponent must be finite".to_owned(),
            ));
        }
        validate_positive_finite(mie.lambda_ref.value(), "Mie reference wavelength")
    }
}

/// Average pressure at the height of a place.
pub(super) fn generic_pressure(location: Geodetic<ECEF>) -> Hectopascals {
    let height = location.height.max(Meters::new(0.0));
    SEA_LEVEL_PRESSURE * (-(height / PRESSURE_SCALE_HEIGHT)).exp()
}

/// Clean continental aerosol above the height where a pressure is the average one.
///
/// Tables 3 and 5 of Hess, Koepke & Schult (1998), "Optical Properties of Aerosols and
/// Clouds", BAMS 79, 831, at 550 nm: a layer of 2 km with 0.026 km⁻¹ at its base, the free
/// troposphere up to 12 km with an optical depth of 0.013, and the stratosphere with 0.005.
/// The first two thin out with a scale height of 8 km. One exponent stays within 4 % of
/// their spectrum between 350 and 650 nm up to 2.5 km, and within 6 % up to 5 km.
pub(super) fn generic_aerosol(pressure: Hectopascals) -> MieParams {
    const SCALE_HEIGHT: Kilometers = Kilometers::new(8.0);
    let density = |height: Kilometers| (-(height / SCALE_HEIGHT)).exp();

    let height = PRESSURE_SCALE_HEIGHT.to::<Kilometer>() * (SEA_LEVEL_PRESSURE / pressure).ln();
    let ground = density(height.max(Kilometers::new(0.0)));
    let [layer_top, tropopause] = [2.0, 12.0].map(|top| density(Kilometers::new(top)));
    let layer = 0.026 * SCALE_HEIGHT.value() * (ground - layer_top).max(0.0);
    let troposphere =
        0.013 * (ground.min(layer_top) - tropopause).max(0.0) / (layer_top - tropopause);
    MieParams {
        tau0: OpticalDepths::new(layer + troposphere + 0.005),
        alpha: -1.24,
        lambda_ref: Nanometers::new(550.0),
    }
}

fn validate_positive_finite(value: f64, field: &str) -> Result<()> {
    if !value.is_finite() || value <= 0.0 {
        return Err(NsbError::OutOfRange(format!(
            "{field} must be finite and greater than zero"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use siderust::qtty::{Degrees, Meters};
    use std::f64::consts::LN_10;

    fn at_height(meters: f64) -> AtmosphericConditions {
        AtmosphericConditions::generic_clear_sky(Geodetic::new_raw(
            Degrees::new(12.5),
            Degrees::new(41.9),
            Meters::new(meters),
        ))
    }

    fn aerosol(conditions: AtmosphericConditions, wavelength: f64) -> f64 {
        let [_, aerosol] = conditions.vertical_depths(Nanometers::new(wavelength));
        aerosol.value()
    }

    #[test]
    fn the_generic_aerosol_is_the_clean_continental_one_of_opac() {
        // Table 3 of Hess et al. (1998): the whole column has an optical depth of 0.064.
        assert!((aerosol(at_height(0.0), 550.0) - 0.064).abs() < 1.0e-4);
        // Above the layer of 2 km only 0.013 of the free troposphere and 0.005 are left.
        assert!((aerosol(at_height(2_000.0), 550.0) - 0.018).abs() < 1.0e-9);
        assert!((aerosol(at_height(12_000.0), 550.0) - 0.005).abs() < 1.0e-9);
        // Exponents of the layer: 1.10 between 350 and 500 nm, 1.42 between 500 and 800 nm.
        let table = [
            (
                350.0,
                (0.5_f64 / 0.55).powf(-1.42) * (0.35_f64 / 0.5).powf(-1.10),
            ),
            (
                450.0,
                (0.5_f64 / 0.55).powf(-1.42) * (0.45_f64 / 0.5).powf(-1.10),
            ),
            (650.0, (0.65_f64 / 0.55).powf(-1.42)),
        ];
        for (wavelength, ratio) in table {
            let ours = aerosol(at_height(500.0), wavelength) / aerosol(at_height(500.0), 550.0);
            assert!(
                (ours / ratio - 1.0).abs() < 0.04,
                "{wavelength} nm: {ours} {ratio}"
            );
        }
    }

    #[test]
    fn the_generic_aerosol_is_close_to_what_high_sites_measured() {
        for (site, height, wavelength, measured) in [
            // Patat et al. (2011), A&A 527, A91.
            ("Paranal", 2_635.0, 550.0, 0.0273),
            // Fruck et al. (2022), MNRAS 515, 4520: clear nights of seven years.
            ("La Palma", 2_200.0, 532.0, 0.030),
            // Formenti et al. (2002) in Table 4 of Winkler (2022), arXiv:2205.07773.
            ("Sutherland", 1_798.0, 550.0, 0.0198),
            // Buton et al. (2013), A&A 549, A8: medians of 40 and 10 mmag per airmass.
            ("Mauna Kea", 4_205.0, 320.0, 0.4 * LN_10 * 0.040),
            ("Mauna Kea", 4_205.0, 1_000.0, 0.4 * LN_10 * 0.010),
        ] {
            let ratio = aerosol(at_height(height), wavelength) / measured;
            assert!((0.5..2.0).contains(&ratio), "{site}: {ratio}");
        }
    }

    #[test]
    fn a_pressure_gives_the_aerosol_of_its_height() {
        for height in [0.0, 800.0, 2_635.0, 4_205.0] {
            let generic = at_height(height);
            let pressure = generic.surface_pressure;
            let given = AtmosphericConditions::clear_sky_with_pressure(pressure).unwrap();
            assert_eq!(given, generic);
        }
        // The average pressure at sea level is not a limit.
        let low = AtmosphericConditions::clear_sky_with_pressure(Hectopascals::new(1_050.0));
        assert_eq!(aerosol(low.unwrap(), 550.0), aerosol(at_height(0.0), 550.0));
    }

    #[test]
    fn paranal_has_its_published_aerosol() {
        let paranal = AtmosphericConditions::paranal_average();
        assert_eq!(paranal.surface_pressure.value(), 744.0);
        for wavelength in [400.0, 550.0, 650.0_f64] {
            // Patat et al. (2011), Section 5: magnitudes per airmass, wavelength in microns.
            let published = 0.4 * LN_10 * 0.013 * (wavelength / 1_000.0).powf(-1.38);
            let error = aerosol(paranal, wavelength) / published - 1.0;
            assert!(error.abs() < 1.0e-4, "{wavelength} nm: {error}");
        }
    }
}
