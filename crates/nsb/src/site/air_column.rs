// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Optical depths of the air above a place, at the wavelengths of the component spectra.
//!
//! They depend neither on the time nor on the direction, and take longer to compute than
//! the light of a component that crosses them.

use super::AtmosphericConditions;
use crate::error::{NsbError, Result};
use crate::recent::Recent;
use crate::spectra::{wavelength, Samples, SAMPLES};
use siderust::qtty::{Airmasses, Nanometers, OpticalDepths};
use std::sync::Arc;

/// Vertical optical depths of molecules and aerosol at every nanometre of the band.
#[derive(Debug)]
pub(crate) struct VerticalDepths {
    molecules: Samples,
    aerosol: Samples,
}

impl VerticalDepths {
    pub(crate) fn new(depths: impl Fn(Nanometers) -> [OpticalDepths; 2]) -> Result<Self> {
        let depths: [[f64; 2]; SAMPLES] =
            std::array::from_fn(|i| depths(wavelength(i)).map(|depth| depth.value()));
        let usable = |depth: &f64| (0.0..f64::INFINITY).contains(depth);
        if !depths.iter().flatten().all(usable) {
            return Err(NsbError::OutOfRange(
                "the optical depths of the atmosphere must be finite and non-negative".into(),
            ));
        }
        Ok(Self {
            molecules: depths.map(|[molecules, _]| molecules),
            aerosol: depths.map(|[_, aerosol]| aerosol),
        })
    }

    /// Both depths at one sample of the band.
    pub(crate) fn at(&self, sample: usize) -> [OpticalDepths; 2] {
        [self.molecules[sample], self.aerosol[sample]].map(OpticalDepths::new)
    }

    /// Share of the light left after these airmasses of molecules and of aerosol.
    pub(crate) fn transmission(&self, path: [Airmasses; 2]) -> Samples {
        std::array::from_fn(|i| attenuation(self.at(i), path))
    }
}

/// `exp(−(X₁ τ₁ + X₂ τ₂))` for two vertical depths and the airmasses that light crosses.
pub(crate) fn attenuation(depths: [OpticalDepths; 2], path: [Airmasses; 2]) -> f64 {
    (-(path[0].value() * depths[0].value() + path[1].value() * depths[1].value())).exp()
}

/// The air above a place.
#[derive(Debug)]
pub(crate) struct AirColumn {
    pub(crate) conditions: AtmosphericConditions,
    pub(crate) depths: VerticalDepths,
}

impl AirColumn {
    /// The column of an atmosphere, computed the first time it is seen.
    pub(crate) fn shared(conditions: AtmosphericConditions) -> Result<Arc<Self>> {
        static COLUMNS: Recent<AtmosphericConditions, AirColumn> = Recent::new();
        COLUMNS.get(conditions, || {
            let depths = VerticalDepths::new(|wavelength| conditions.vertical_depths(wavelength))?;
            Ok(Self { conditions, depths })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use siderust::qtty::Hectopascals;

    #[test]
    fn a_column_has_the_depths_of_its_atmosphere() {
        let conditions = AtmosphericConditions::paranal_average();
        let air = AirColumn::shared(conditions).unwrap();
        let left = air.depths.transmission([1.2, 0.4].map(Airmasses::new));
        for (i, left) in left.into_iter().enumerate() {
            let depths = conditions.vertical_depths(wavelength(i));
            assert_eq!(air.depths.at(i), depths);
            let [molecules, aerosol] = depths.map(|depth| depth.value());
            assert_eq!(left, (-(1.2 * molecules + 0.4 * aerosol)).exp());
        }
        // Another request finds the same column.
        assert!(Arc::ptr_eq(&air, &AirColumn::shared(conditions).unwrap()));
    }

    #[test]
    fn an_atmosphere_without_usable_depths_is_an_error() {
        let with = |change: fn(&mut AtmosphericConditions)| {
            let mut conditions = AtmosphericConditions::paranal_average();
            change(&mut conditions);
            AirColumn::shared(conditions)
        };
        assert!(with(|air| air.surface_pressure = Hectopascals::new(0.0)).is_ok());
        for bad in [
            with(|air| air.surface_pressure = Hectopascals::new(-1.0)),
            with(|air| air.surface_pressure = Hectopascals::new(f64::NAN)),
            with(|air| air.mie_params.tau0 = OpticalDepths::new(f64::INFINITY)),
            with(|air| air.mie_params.alpha = -1.0e6),
        ] {
            assert!(matches!(bad, Err(NsbError::OutOfRange(_))));
        }
    }
}
