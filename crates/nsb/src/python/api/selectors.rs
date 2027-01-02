// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
use pyo3::exceptions::PyTypeError;
use pyo3::prelude::*;

use super::errors::to_py_err;
use crate::site::{SiteProfile, SiteProfileConfig};
use crate::{
    AirglowModel, ComponentMask, MoonlightModel, StarlightExtinction, StarlightSpectrum,
    ZodiacalExtinction,
};
use siderust::atmosphere::MieParams;
use siderust::qtty::{Hectopascals, Nanometers, OpticalDepths};

/// Atmosphere of a site, with a name and a note about its origin.
///
/// The CTAO presets live at this binding boundary rather than in the generic Rust API.
#[pyclass(name = "SiteProfile", eq, frozen, module = "nsb", from_py_object)]
#[derive(Debug, Clone, PartialEq)]
pub(in crate::python) struct PySiteProfile(pub(super) SiteProfileConfig);

#[pymethods]
#[allow(non_snake_case)]
impl PySiteProfile {
    #[classattr]
    fn GENERIC_CLEAR_SKY() -> Self {
        Self(SiteProfile::generic_clear_sky().erase())
    }

    #[classattr]
    fn CTA_NORTH() -> PyResult<Self> {
        Self::from_toml(include_str!(
            "../../../site-profiles/ctao-north-planning.toml"
        ))
    }

    #[classattr]
    fn CTA_SOUTH() -> PyResult<Self> {
        Self::from_toml(include_str!(
            "../../../site-profiles/ctao-south-planning.toml"
        ))
    }

    #[classattr]
    fn MAGIC() -> PyResult<Self> {
        Self::from_toml(include_str!("../../../site-profiles/magic-planning.toml"))
    }

    #[classattr]
    fn HESS() -> PyResult<Self> {
        Self::from_toml(include_str!("../../../site-profiles/hess-planning.toml"))
    }

    /// Without `surface_pressure_hpa`, the pressure follows from the height of the observer.
    /// Without the three values of the aerosol, it is the clean continental one at the
    /// height of that pressure.
    #[new]
    #[pyo3(signature = (name, *, provenance, aerosol_optical_depth=None, aerosol_wavelength_nm=None, angstrom_exponent=None, surface_pressure_hpa=None))]
    fn new(
        name: String,
        provenance: String,
        aerosol_optical_depth: Option<f64>,
        aerosol_wavelength_nm: Option<f64>,
        angstrom_exponent: Option<f64>,
        surface_pressure_hpa: Option<f64>,
    ) -> PyResult<Self> {
        let aerosol = match (
            aerosol_optical_depth,
            aerosol_wavelength_nm,
            angstrom_exponent,
        ) {
            (Some(depth), Some(wavelength), Some(exponent)) => Some(MieParams {
                tau0: OpticalDepths::new(depth),
                alpha: -exponent,
                lambda_ref: Nanometers::new(wavelength),
            }),
            (None, None, None) => None,
            _ => {
                return Err(PyTypeError::new_err(
                    "an aerosol takes aerosol_optical_depth, aerosol_wavelength_nm and angstrom_exponent",
                ))
            }
        };
        let pressure = surface_pressure_hpa.map(Hectopascals::new);
        SiteProfile::custom(name, pressure, aerosol, provenance)
            .map(|profile| Self(profile.erase()))
            .map_err(to_py_err)
    }

    /// Read the text of a site-profile file.
    #[staticmethod]
    fn from_toml(text: &str) -> PyResult<Self> {
        SiteProfile::from_toml(text)
            .map(|profile| Self(profile.erase()))
            .map_err(to_py_err)
    }

    fn as_str(&self) -> &str {
        self.0.name()
    }

    #[getter]
    fn provenance(&self) -> &str {
        self.0.atmosphere_provenance()
    }

    fn __repr__(&self) -> String {
        format!("SiteProfile('{}')", self.0.name())
    }
}

macro_rules! selector_methods {
    ($type:ty, $python_name:literal) => {
        #[pymethods]
        impl $type {
            #[pyo3(name = "as_str")]
            fn py_as_str(&self) -> &'static str {
                <$type>::as_str(*self)
            }

            fn __repr__(&self) -> String {
                format!("{}('{}')", $python_name, <$type>::as_str(*self))
            }
        }
    };
}

selector_methods!(MoonlightModel, "MoonlightModel");
selector_methods!(AirglowModel, "AirglowModel");
selector_methods!(ZodiacalExtinction, "ZodiacalExtinction");
selector_methods!(StarlightExtinction, "StarlightExtinction");
selector_methods!(StarlightSpectrum, "StarlightSpectrum");

#[pymethods]
impl ComponentMask {
    #[getter(bits)]
    fn py_bits(&self) -> u8 {
        self.bits()
    }

    #[pyo3(name = "contains")]
    fn py_contains(&self, other: Self) -> bool {
        self.contains(other)
    }

    fn __or__(&self, other: Self) -> Self {
        *self | other
    }

    fn __and__(&self, other: Self) -> Self {
        *self & other
    }

    fn __repr__(&self) -> String {
        format!("ComponentMask(bits={:#06b})", self.bits())
    }
}

pub(in crate::python) fn install_component_mask_constants(
    py: Python<'_>,
    module: &Bound<'_, PyModule>,
) -> PyResult<()> {
    let ty = module.getattr("ComponentMask")?;
    for (name, value) in [
        ("ZODIACAL", ComponentMask::ZODIACAL),
        ("STARLIGHT", ComponentMask::STARLIGHT),
        ("AIRGLOW", ComponentMask::AIRGLOW),
        ("MOON", ComponentMask::MOON),
        ("TWILIGHT", ComponentMask::TWILIGHT),
        ("DEFAULT", ComponentMask::DEFAULT),
        ("ALL", ComponentMask::ALL),
    ] {
        ty.setattr(name, Py::new(py, value)?)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::site::{CalibrationStatus, CustomSite};
    use crate::NsbModelConfig;

    #[test]
    fn python_ctao_presets_are_planning_profiles() {
        for (preset, name) in [
            (PySiteProfile::CTA_NORTH(), "ctao-north-planning"),
            (PySiteProfile::CTA_SOUTH(), "ctao-south-planning"),
        ] {
            let config =
                NsbModelConfig::generic_clear_sky()
                    .with_site_profile(SiteProfile::<CustomSite>::from_config(preset.unwrap().0));
            assert_eq!(config.site_profile_name(), name);
            assert_eq!(
                config.airglow_calibration_status(),
                CalibrationStatus::PlanningPreset
            );
            assert!(!config.is_airglow_site_calibrated());
        }
    }
}
