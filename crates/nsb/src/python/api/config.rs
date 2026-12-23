// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;

use super::selectors::PySiteProfile;
use crate::{
    AirglowModel, AirglowSelection, MoonlightModel, NsbModelConfig, StarlightExtinction,
    StarlightSpectrum, ZodiacalExtinction,
};

#[pymethods]
impl NsbModelConfig {
    #[staticmethod]
    #[pyo3(name = "generic_clear_sky")]
    fn py_generic_clear_sky() -> Self {
        Self::generic_clear_sky()
    }

    #[pyo3(name = "with_site_profile")]
    fn py_with_site_profile(&self, profile: PySiteProfile) -> Self {
        profile.apply(self.clone())
    }

    #[pyo3(name = "with_moonlight_model")]
    fn py_with_moonlight_model(&self, model: MoonlightModel) -> Self {
        self.clone().with_moonlight_model(model)
    }

    #[pyo3(name = "with_airglow_calibration_toml")]
    fn py_with_airglow_calibration_toml(&self, raw: &str) -> PyResult<Self> {
        let profile = crate::site::AirglowCalibrationProfile::from_toml_str(raw)
            .map_err(|e| PyValueError::new_err(e.to_string()))?;
        self.clone()
            .with_airglow_calibration(profile)
            .map_err(|e| PyValueError::new_err(e.to_string()))
    }

    #[pyo3(name = "with_solar_radio_flux_sfu")]
    fn py_with_solar_radio_flux_sfu(&self, sfu: f64) -> PyResult<Self> {
        if !sfu.is_finite() || sfu <= 0. {
            return Err(PyValueError::new_err("F10.7 must be finite and positive"));
        }
        Ok(self
            .clone()
            .with_solar_radio_flux(crate::SolarFluxUnits::new(sfu)))
    }

    #[pyo3(name = "with_airglow_model")]
    fn py_with_airglow_model(&self, model: AirglowModel) -> Self {
        self.clone().with_airglow_model(model)
    }

    #[pyo3(name = "with_automatic_airglow")]
    fn py_with_automatic_airglow(&self) -> Self {
        self.clone()
            .with_airglow_selection(AirglowSelection::Automatic)
    }

    #[pyo3(name = "with_zodiacal_extinction")]
    fn py_with_zodiacal_extinction(&self, extinction: ZodiacalExtinction) -> Self {
        self.clone().with_zodiacal_extinction(extinction)
    }

    #[pyo3(name = "with_starlight_extinction")]
    fn py_with_starlight_extinction(&self, extinction: StarlightExtinction) -> Self {
        self.clone().with_starlight_extinction(extinction)
    }

    #[pyo3(name = "with_starlight_spectrum")]
    fn py_with_starlight_spectrum(&self, spectrum: StarlightSpectrum) -> Self {
        self.clone().with_starlight_spectrum(spectrum)
    }

    #[getter(site_profile)]
    fn py_site_profile(&self) -> PyResult<PySiteProfile> {
        PySiteProfile::from_name(self.site_profile_name()).ok_or_else(|| {
            PyValueError::new_err(format!(
                "site profile '{}' has no Python application-layer selector",
                self.site_profile_name()
            ))
        })
    }

    #[getter(moonlight_model)]
    fn py_moonlight_model(&self) -> MoonlightModel {
        self.moonlight_model()
    }

    #[getter(airglow_selection)]
    fn py_airglow_selection(&self) -> &'static str {
        self.airglow_selection().as_str()
    }

    #[getter(airglow_model)]
    fn py_airglow_model(&self) -> Option<AirglowModel> {
        self.airglow_model()
    }

    #[getter(zodiacal_extinction)]
    fn py_zodiacal_extinction(&self) -> ZodiacalExtinction {
        self.zodiacal_extinction()
    }

    #[getter(starlight_extinction)]
    fn py_starlight_extinction(&self) -> StarlightExtinction {
        self.starlight_extinction()
    }

    #[getter(starlight_spectrum)]
    fn py_starlight_spectrum(&self) -> StarlightSpectrum {
        self.starlight_spectrum()
    }

    #[getter(is_airglow_site_calibrated)]
    fn py_is_airglow_site_calibrated(&self) -> bool {
        self.is_airglow_site_calibrated()
    }

    fn __repr__(&self) -> String {
        format!(
            "NsbModelConfig(site_profile='{}', moonlight_model='{}', airglow_selection='{}', zodiacal_extinction='{}', starlight_extinction='{}', starlight_spectrum='{}')",
            self.site_profile_name(),
            self.moonlight_model().as_str(),
            self.airglow_selection().as_str(),
            self.zodiacal_extinction().as_str(),
            self.starlight_extinction().as_str(),
            self.starlight_spectrum().as_str(),
        )
    }
}
