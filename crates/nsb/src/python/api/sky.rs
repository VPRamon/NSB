// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! `nsb.Sky`: one direction, or NumPy arrays of directions in all the threads.

use super::errors::to_py_err;
use super::queries::{target_direction_from_python, target_from_icrs};
use super::results::{PyNsbResult, PyRestrictedBandResult};
use crate::band::validate_band;
use crate::units::length::Nanometers;
use crate::{HorizontalTarget, NsbError, Sky, TargetDirection, DEG};
use pyo3::exceptions::PyTypeError;
use pyo3::prelude::*;
use pyo3::pybacked::PyBackedBytes;
use pyo3::types::{PyByteArray, PyDict};
use rayon::prelude::*;
use siderust::coordinates::spherical::direction;

#[pymethods]
impl Sky {
    /// Radiance toward one target over 300-650 nm, in photons/(cm2 ns sr).
    #[pyo3(name = "radiance")]
    fn py_radiance(&self, target: &Bound<'_, PyAny>) -> PyResult<f64> {
        self.radiance(target_direction_from_python(target)?)
            .map(|value| value.value())
            .map_err(to_py_err)
    }

    /// The components toward one target, as `NsbEvaluator.evaluate` gives them.
    #[pyo3(name = "evaluate")]
    fn py_evaluate(&self, target: &Bound<'_, PyAny>) -> PyResult<PyNsbResult> {
        self.evaluate(target_direction_from_python(target)?)
            .map(Into::into)
            .map_err(to_py_err)
    }

    /// Radiance between two wavelengths, as `NsbEvaluator.integrate_band` gives it.
    #[pyo3(name = "integrate_band")]
    fn py_integrate_band(
        &self,
        target: &Bound<'_, PyAny>,
        lower_nm: f64,
        upper_nm: f64,
    ) -> PyResult<f64> {
        let [lower, upper] = [lower_nm, upper_nm].map(Nanometers::new);
        self.integrate_band(target_direction_from_python(target)?, lower, upper)
            .map(|value| value.value())
            .map_err(to_py_err)
    }

    /// The components between two wavelengths.
    #[pyo3(name = "integrate_band_components")]
    fn py_integrate_band_components(
        &self,
        target: &Bound<'_, PyAny>,
        lower_nm: f64,
        upper_nm: f64,
    ) -> PyResult<PyRestrictedBandResult> {
        let [lower, upper] = [lower_nm, upper_nm].map(Nanometers::new);
        self.integrate_band_components(target_direction_from_python(target)?, lower, upper)
            .map(Into::into)
            .map_err(to_py_err)
    }

    /// Radiance in every direction of two arrays of altitude and azimuth.
    ///
    /// The arrays follow the broadcasting rules of NumPy. The result is NaN where a
    /// component has no value; `evaluate` tells why.
    #[pyo3(name = "radiance_horizontal", signature = (alt_deg, az_deg, *, band_nm=None))]
    fn py_radiance_horizontal<'py>(
        &self,
        alt_deg: &Bound<'py, PyAny>,
        az_deg: &Bound<'py, PyAny>,
        band_nm: Option<[f64; 2]>,
    ) -> PyResult<Bound<'py, PyAny>> {
        self.map([alt_deg, az_deg], band_nm, |[altitude, azimuth]| {
            HorizontalTarget::new(altitude * DEG, azimuth * DEG).into()
        })
    }

    /// Radiance in every direction of two arrays of ICRS coordinates.
    ///
    /// The arrays follow the broadcasting rules of NumPy. The result is NaN where a
    /// component has no value; `evaluate` tells why.
    #[pyo3(name = "radiance_icrs", signature = (ra_deg, dec_deg, *, band_nm=None))]
    fn py_radiance_icrs<'py>(
        &self,
        ra_deg: &Bound<'py, PyAny>,
        dec_deg: &Bound<'py, PyAny>,
        band_nm: Option<[f64; 2]>,
    ) -> PyResult<Bound<'py, PyAny>> {
        self.map([ra_deg, dec_deg], band_nm, |[ra, dec]| {
            target_from_icrs(direction::ICRS::new(ra * DEG, dec * DEG)).into()
        })
    }
}

impl Sky {
    fn map<'py>(
        &self,
        angles: [&Bound<'py, PyAny>; 2],
        band_nm: Option<[f64; 2]>,
        target: impl Fn([f64; 2]) -> TargetDirection + Sync,
    ) -> PyResult<Bound<'py, PyAny>> {
        let py = angles[0].py();
        let band = band_nm.map(|band| band.map(Nanometers::new));
        if let Some([lower, upper]) = band {
            validate_band(lower, upper).map_err(to_py_err)?;
        }
        let radiance = |target| {
            let value = match band {
                None => self.radiance(target),
                Some([lower, upper]) => self.integrate_band(target, lower, upper),
            };
            match value {
                Ok(value) => Ok(value.value()),
                Err(NsbError::OutOfRange(_)) => Ok(f64::NAN),
                Err(error) => Err(error),
            }
        };
        let numpy = py.import("numpy")?;
        let (shape, angles) = broadcast(&numpy, angles)?;
        let [first, second] = angles.each_ref().map(|bytes| bytes.as_chunks::<8>().0);
        let fill = |values: &mut [[u8; 8]]| {
            let directions = first.par_iter().zip(second);
            values
                .par_iter_mut()
                .zip(directions)
                .try_for_each(|(value, (a, b))| {
                    let angles = [*a, *b].map(f64::from_ne_bytes);
                    if !angles.iter().all(|angle| angle.is_finite()) {
                        return Err(NsbError::OutOfRange("a direction must be finite".into()));
                    }
                    *value = radiance(target(angles))?.to_ne_bytes();
                    Ok(())
                })
        };
        // NumPy takes this memory, so a map exists only once.
        let values = PyByteArray::new_with(py, 8 * first.len(), |bytes| {
            py.detach(|| fill(bytes.as_chunks_mut().0))
                .map_err(to_py_err)
        })?;
        numpy
            .call_method1("frombuffer", (values, "f8"))?
            .call_method1("reshape", (shape,))
    }
}

/// The common shape of two arrays in degrees, and a copy of their values in its order.
///
/// Another Python thread could change the arrays during the calculation, but not a copy.
fn broadcast<'py>(
    numpy: &Bound<'py, PyModule>,
    angles: [&Bound<'py, PyAny>; 2],
) -> PyResult<(Bound<'py, PyAny>, [PyBackedBytes; 2])> {
    for angle in angles {
        if angle.hasattr("unit")? {
            return Err(PyTypeError::new_err(
                "the angles must be plain numbers in degrees, such as angle.to_value(\"deg\")",
            ));
        }
    }
    let arrays = numpy.call_method1("broadcast_arrays", (angles[0], angles[1]))?;
    let no_loss = PyDict::new(numpy.py());
    no_loss.set_item("casting", "same_kind")?;
    let bytes = |index: usize| {
        arrays
            .get_item(index)?
            .call_method("astype", ("f8",), Some(&no_loss))?
            .call_method0("tobytes")?
            .extract()
            .map_err(PyErr::from)
    };
    let shape = arrays.get_item(0)?.getattr("shape")?;
    Ok((shape, [bytes(0)?, bytes(1)?]))
}
