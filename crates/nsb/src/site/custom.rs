// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Site profiles that get their name at run time, for example from a TOML file.

use super::calibration::is_stable_identifier;
use super::{
    AirglowSiteCalibration, CalibrationStatus, GenericClearSky, ProfileAtmosphere, SiteProfile,
    SiteProfileConfig, SiteProfileTag,
};
use crate::{NsbError, Result};
use serde::Deserialize;
use siderust::atmosphere::{MieParams, DEFAULT_SCALE_HEIGHT};
use siderust::qtty::{Hectopascals, Nanometers, OpticalDepths};

/// Type-level identity of a site profile whose name is given at run time.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CustomSite;

impl SiteProfileTag for CustomSite {
    const NAME: &'static str = "custom-site";
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProfileFile {
    schema_version: u32,
    name: String,
    provenance: String,
    surface_pressure_hpa: Option<f64>,
    aerosol: Option<Aerosol>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Aerosol {
    optical_depth: f64,
    wavelength_nm: f64,
    angstrom_exponent: f64,
}

impl SiteProfile<CustomSite> {
    /// Planning profile with a name given at run time.
    ///
    /// What is not given is as in the generic profile: the `surface_pressure` follows from
    /// the height of each observer, and the `aerosol` is the clean continental one at the
    /// height of that pressure. The name has lowercase letters, digits and single hyphens.
    /// Values that no place on the ground has are errors, because they come from a wrong
    /// unit or sign: a pressure outside 300–1100 hPa, an optical depth outside 0–10, a
    /// reference wavelength outside 300–2500 nm, or an Ångström exponent (minus
    /// [`MieParams::alpha`]) outside −1 to 4.
    pub fn custom(
        name: impl Into<String>,
        surface_pressure: Option<Hectopascals>,
        aerosol: impl Into<Option<MieParams>>,
        provenance: impl Into<String>,
    ) -> Result<Self> {
        let (name, aerosol, provenance) = (name.into(), aerosol.into(), provenance.into());
        if !is_stable_identifier(&name) || name == GenericClearSky::NAME {
            return Err(NsbError::OutOfRange(format!(
                "site-profile name {name:?} must have lowercase letters, digits and single hyphens, and must not be {:?}",
                GenericClearSky::NAME
            )));
        }
        super::validate_nonempty(&provenance, "site-profile provenance")?;
        let pressure = match surface_pressure {
            Some(pressure) => {
                in_range("surface pressure in hPa", pressure.value(), 300.0, 1100.0)?;
                format!("surface pressure {} hPa", pressure.value())
            }
            None => "surface pressure from the height of the observer".to_owned(),
        };
        let particles = match aerosol {
            Some(MieParams {
                tau0,
                alpha,
                lambda_ref,
            }) => {
                let (depth, wavelength) = (tau0.value(), lambda_ref.value());
                in_range("aerosol optical depth", depth, 0.0, 10.0)?;
                in_range("aerosol wavelength in nm", wavelength, 300.0, 2500.0)?;
                in_range("Ångström exponent", -alpha, -1.0, 4.0)?;
                format!(
                    "aerosol optical depth {depth} at {wavelength} nm, Ångström exponent {}",
                    -alpha
                )
            }
            None => "clean continental aerosol at the height of that pressure".to_owned(),
        };
        Ok(Self::from_config(SiteProfileConfig {
            airglow_profile: None,
            name,
            calibration_status: CalibrationStatus::PlanningPreset,
            _representative_altitude: None,
            atmosphere: ProfileAtmosphere {
                surface_pressure,
                rayleigh_scale_height: DEFAULT_SCALE_HEIGHT,
                aerosol,
            },
            atmosphere_provenance: format!("{provenance} [{pressure}; {particles}]"),
            airglow: AirglowSiteCalibration::skycalc_neutral(),
        }))
    }

    /// Read a planning profile from the text of a TOML file.
    ///
    /// `surface_pressure_hpa` and the table `aerosol` are optional, and
    /// [`custom`](Self::custom) says what replaces them and which limits the values have.
    /// The optical depth of the aerosol goes as (λ / `wavelength_nm`)^−`angstrom_exponent`.
    ///
    /// ```
    /// use nsb::{NsbModelConfig, SiteProfile};
    ///
    /// let profile = SiteProfile::from_toml(
    ///     r#"
    ///     schema_version = 1
    ///     name = "my-observatory-clear"
    ///     provenance = "Barometer and sun photometer of the site, clear nights of 2025."
    ///     surface_pressure_hpa = 920.0
    ///
    ///     [aerosol]
    ///     optical_depth = 0.12
    ///     wavelength_nm = 550.0
    ///     angstrom_exponent = 1.3
    ///     "#,
    /// )?;
    /// let config = NsbModelConfig::generic_clear_sky().with_site_profile(profile);
    /// assert_eq!(config.site_profile_name(), "my-observatory-clear");
    /// # Ok::<(), nsb::NsbError>(())
    /// ```
    pub fn from_toml(text: &str) -> Result<Self> {
        let invalid = |message: String| NsbError::DataParse {
            file: "site profile",
            message,
        };
        let file: ProfileFile = toml::from_str(text).map_err(|error| invalid(error.to_string()))?;
        if file.schema_version != 1 {
            return Err(invalid(format!(
                "schema_version {} is not supported; this version reads 1",
                file.schema_version
            )));
        }
        Self::custom(
            file.name,
            file.surface_pressure_hpa.map(Hectopascals::new),
            file.aerosol.map(|aerosol| MieParams {
                tau0: OpticalDepths::new(aerosol.optical_depth),
                alpha: -aerosol.angstrom_exponent,
                lambda_ref: Nanometers::new(aerosol.wavelength_nm),
            }),
            file.provenance,
        )
    }
}

fn in_range(field: &str, value: f64, lower: f64, upper: f64) -> Result<()> {
    if (lower..=upper).contains(&value) {
        return Ok(());
    }
    Err(NsbError::OutOfRange(format!(
        "{field} must be between {lower} and {upper}, got {value}"
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::site::AtmosphericConditions;
    use siderust::coordinates::{centers::Geodetic, frames::ECEF};
    use siderust::qtty::{Degrees, Meters};

    const FILE: &str = r#"
        schema_version = 1
        name = "coast-clear-2025"
        provenance = "Barometer and sun photometer, clear nights."
        surface_pressure_hpa = 1009.5

        [aerosol]
        optical_depth = 0.12
        wavelength_nm = 500.0
        angstrom_exponent = 1.3
    "#;

    fn observer(height_m: f64) -> Geodetic<ECEF> {
        Geodetic::new_raw(
            Degrees::new(12.5),
            Degrees::new(41.9),
            Meters::new(height_m),
        )
    }

    fn atmosphere(text: &str, height_m: f64) -> AtmosphericConditions {
        let profile = SiteProfile::from_toml(text).unwrap();
        profile.erase().atmosphere_at(observer(height_m))
    }

    #[test]
    fn a_file_gives_the_atmosphere_of_the_site() {
        let conditions = atmosphere(FILE, 2_000.0);
        assert_eq!(conditions.surface_pressure.value(), 1009.5);
        assert_eq!(
            conditions.mie_params,
            MieParams {
                tau0: OpticalDepths::new(0.12),
                alpha: -1.3,
                lambda_ref: Nanometers::new(500.0),
            }
        );
        let profile = SiteProfile::from_toml(FILE).unwrap();
        assert_eq!(profile.name(), "coast-clear-2025");
        assert_eq!(
            profile.calibration_status(),
            CalibrationStatus::PlanningPreset
        );
        assert_eq!(
            profile.atmosphere_provenance(),
            "Barometer and sun photometer, clear nights. [surface pressure 1009.5 hPa; aerosol \
             optical depth 0.12 at 500 nm, Ångström exponent 1.3]"
        );
        assert!(format!("{profile:?}").contains("coast-clear-2025"));
    }

    #[test]
    fn without_a_pressure_it_follows_the_height_of_the_observer() {
        let file = FILE.replace("surface_pressure_hpa = 1009.5", "");
        for height in [0.0, 800.0, 4_205.0] {
            let conditions = atmosphere(&file, height);
            let generic = AtmosphericConditions::generic_clear_sky(observer(height));
            assert_eq!(conditions.surface_pressure, generic.surface_pressure);
            assert_eq!(conditions.mie_params.tau0.value(), 0.12);
        }
        assert!(SiteProfile::from_toml(&file)
            .unwrap()
            .atmosphere_provenance()
            .contains("surface pressure from the height of the observer"));
    }

    #[test]
    fn without_an_aerosol_it_is_the_generic_one() {
        let (pressure_only, _) = FILE.split_once("[aerosol]").unwrap();
        let pressure = Hectopascals::new(1009.5);
        assert_eq!(
            atmosphere(pressure_only, 2_000.0),
            AtmosphericConditions::clear_sky_with_pressure(pressure).unwrap()
        );
        assert_eq!(
            SiteProfile::from_toml(pressure_only)
                .unwrap()
                .atmosphere_provenance(),
            "Barometer and sun photometer, clear nights. [surface pressure 1009.5 hPa; clean \
             continental aerosol at the height of that pressure]"
        );
        let neither = pressure_only.replace("surface_pressure_hpa = 1009.5", "");
        let generic = AtmosphericConditions::generic_clear_sky(observer(2_000.0));
        assert_eq!(atmosphere(&neither, 2_000.0), generic);
    }

    #[test]
    fn the_aerosol_of_the_ctao_files_is_the_published_one() {
        // Patat et al. (2011) for Paranal and Fruck et al. (2022) for La Palma.
        let south = include_str!("../../site-profiles/ctao-south-planning.toml");
        let north = include_str!("../../site-profiles/ctao-north-planning.toml");
        let paranal = AtmosphericConditions::paranal_average();
        for wavelength in [350.0, 500.0, 650.0].map(Nanometers::new) {
            let [_, published] = paranal.vertical_depths(wavelength);
            let [_, ours] = atmosphere(south, 0.0).vertical_depths(wavelength);
            assert!((ours / published - 1.0).abs() < 1.0e-3);
        }
        let [_, laser] = atmosphere(north, 0.0).vertical_depths(Nanometers::new(532.0));
        assert_eq!(laser.value(), 0.03);
    }

    #[test]
    fn a_file_with_a_mistake_is_an_error_that_names_it() {
        for (valid, wrong, named) in [
            (
                "schema_version = 1",
                "schema_version = 2",
                "schema_version 2",
            ),
            ("schema_version = 1", "", "schema_version"),
            ("provenance = ", "source = ", "source"),
            (
                "\"Barometer and sun photometer, clear nights.\"",
                "\" \"",
                "provenance",
            ),
            ("coast-clear-2025", "", "name"),
            ("coast-clear-2025", "Coast 2025", "name"),
            ("coast-clear-2025", "generic-clear-sky", "name"),
            ("= 1009.5", "= 100950.0", "surface pressure"),
            ("= 1009.5", "= 100.95", "surface pressure"),
            ("= 1009.5", "= nan", "surface pressure"),
            ("[aerosol]", "[dust]", "dust"),
            ("optical_depth = 0.12", "", "optical_depth"),
            ("= 0.12", "= -0.12", "optical depth"),
            ("= 0.12", "= inf", "optical depth"),
            ("= 500.0", "= 0.5", "wavelength"),
            ("= 500.0", "= 5000.0", "wavelength"),
            ("= 1.3", "= -1.3", "Ångström exponent"),
            ("= 1.3", "= nan", "Ångström exponent"),
        ] {
            assert_eq!(FILE.matches(valid).count(), 1, "{valid}");
            let result = SiteProfile::from_toml(&FILE.replace(valid, wrong));
            let error = result.expect_err(wrong).to_string();
            assert!(error.contains(named), "{wrong}: {error}");
        }
    }
}
