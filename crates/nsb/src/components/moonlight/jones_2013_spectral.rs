// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Wavelength-resolved scattered moonlight (Jones et al. 2013).

use super::scattering::{wavelengths, ScatteredLight, ScatteringTable, WAVELENGTHS};
use super::*;
use crate::spectra::{between, solar, wavelength, Samples, B, BAND, V};
use crate::units::radiometry::{
    spectral_radiance_to_photon_radiance_ns_nm,
    PhotonsPerSquareCentimeterNanosecondSteradianNanometer as SpectralBandPhotonRadiance,
};
use crate::units::{s10_for_spectral_photon_radiance, PerSteradian, SolarSpectralIrradiance};
use siderust::event::lunar::photometry::MEAN_MOON_DISTANCE;
use siderust::{lunar_phase_attenuation_jones2013, reflected_lunar_spectral_irradiance_jones2013};
use std::array::from_fn;
use std::sync::OnceLock;

/// Moonlight of the spectral model over a place at one instant.
#[derive(Debug)]
pub(crate) struct SpectralMoonlight {
    /// Light of the Moon relative to the full Moon at its mean distance.
    brightness: f64,
    scattered: ScatteredLight,
}

impl SpectralMoonlight {
    pub(super) fn new(table: &ScatteringTable, moon: &Moon) -> Self {
        Self {
            brightness: lunar_phase_attenuation_jones2013(moon.phase.phase_angle).value()
                * (MEAN_MOON_DISTANCE / moon.distance).powi(2),
            scattered: table.lit_from(moon.direction),
        }
    }

    pub(super) fn light(&self, direction: HorizontalTarget) -> Result<BandLight> {
        static BANDS: OnceLock<[[f64; WAVELENGTHS]; 3]> = OnceLock::new();
        let [band, b, v] = BANDS.get_or_init(|| {
            let sample = |wavelength: Nanometers| {
                let sample = (wavelength - BAND[0]).value() as usize;
                full_moon().map(|light| light[sample])
            };
            [
                full_moon().map(|light| between(&light, BAND)),
                sample(B),
                sample(V),
            ]
        });
        let light = self.scattered.toward(direction);
        let s10 = |radiance, wavelength| {
            s10_for_spectral_photon_radiance(SpectralBandPhotonRadiance::new(radiance), wavelength)
        };
        Ok(BandLight {
            integrated: BandPhotonRadiance::new(self.radiance(&light, band)?),
            b_flux_s10: s10(self.radiance(&light, b)?, B),
            v_flux_s10: s10(self.radiance(&light, v)?, V),
        })
    }

    pub(super) fn between(
        &self,
        direction: HorizontalTarget,
        band: [Nanometers; 2],
    ) -> Result<BandPhotonRadiance> {
        let light = self.scattered.toward(direction);
        let full_moon = full_moon().map(|light| between(&light, band));
        Ok(BandPhotonRadiance::new(self.radiance(&light, &full_moon)?))
    }

    /// Radiance of the scattered light, for the light of the full Moon that each
    /// wavelength of the table stands for.
    fn radiance(&self, light: &[f64; WAVELENGTHS], full_moon: &[f64; WAVELENGTHS]) -> Result<f64> {
        let light: f64 = light.iter().zip(full_moon).map(|(l, m)| l * m).sum();
        let radiance = self.brightness * light;
        if !radiance.is_finite() {
            return Err(NsbError::OutOfRange("moonlight must be finite".into()));
        }
        Ok(radiance.max(0.0))
    }
}

/// Light of the full Moon at its mean distance above the atmosphere, in
/// photons cm⁻² ns⁻¹ nm⁻¹, times the Lagrange polynomial of each wavelength of the tables.
///
/// In the model of Jones et al. (2013) the phase and the distance change the light of
/// every wavelength by the same factor.
fn full_moon() -> &'static [Samples; WAVELENGTHS] {
    static MOON: OnceLock<[Samples; WAVELENGTHS]> = OnceLock::new();
    MOON.get_or_init(|| {
        let photons: Samples = from_fn(|i| {
            let irradiance: SolarSpectralIrradiance = reflected_lunar_spectral_irradiance_jones2013(
                solar::irradiance()[i],
                wavelength(i),
                Radians::new(0.0),
                MEAN_MOON_DISTANCE,
            );
            let radiance = irradiance * PerSteradian::new(1.0);
            spectral_radiance_to_photon_radiance_ns_nm(radiance, wavelength(i)).value()
        });
        let nodes = wavelengths();
        from_fn(|n| {
            from_fn(|i| {
                let others = nodes.iter().filter(|&&node| node != nodes[n]);
                let polynomial = others.map(|&o| (wavelength(i) - o) / (nodes[n] - o));
                photons[i] * polynomial.product::<f64>()
            })
        })
    })
}

#[cfg(test)]
mod tests {
    use super::super::scattering::tests::reference;
    use super::*;

    const NM: Nanometers = Nanometers::new(1.0);

    fn moon(phase_angle: f64, direction: HorizontalTarget, distance: Kilometers) -> Moon {
        Moon {
            direction,
            phase: MoonPhaseGeometry {
                phase_angle: Radians::new(phase_angle.to_radians()),
                illuminated_fraction: IlluminationFractions::new(
                    0.5 * (1.0 + phase_angle.to_radians().cos()),
                ),
                elongation: Radians::new(0.0),
                waxing: true,
            },
            distance,
        }
    }

    fn place(altitude: f64, azimuth: f64) -> HorizontalTarget {
        HorizontalTarget::new(Degrees::new(altitude), Degrees::new(azimuth))
    }

    fn sky(conditions: AtmosphericConditions, moon: Moon) -> MoonlightSky {
        MoonlightModel::Jones2013Spectral
            .sky(moon, conditions)
            .unwrap()
    }

    /// Light of the Moon above the atmosphere between two wavelengths, by a sum of what
    /// Siderust gives, in photons cm⁻² ns⁻¹.
    fn irradiance(moon: &Moon, band: [Nanometers; 2]) -> f64 {
        let photons = from_fn(|i| {
            let irradiance = reflected_lunar_spectral_irradiance_jones2013(
                solar::irradiance()[i],
                wavelength(i),
                moon.phase.phase_angle,
                moon.distance,
            );
            let radiance = irradiance * PerSteradian::new(1.0);
            spectral_radiance_to_photon_radiance_ns_nm(radiance, wavelength(i)).value()
        });
        between(&photons, band)
    }

    #[test]
    fn moonlight_agrees_with_discrete_ordinates() {
        let reference = reference();
        for case in reference
            .cases
            .iter()
            .filter(|case| case.ground_albedo == 0.0)
        {
            for (w, &wavelength) in reference.wavelengths_nm.iter().enumerate() {
                let band = [-0.5, 0.5].map(|side| Nanometers::new(wavelength) + NM * side);
                reference.for_each(case, w, |source, view, expected| {
                    let moon = moon(30.0, source, Kilometers::new(370_000.0));
                    let light = sky(case.conditions(), moon).between(view, band).unwrap();
                    let error = light.value() / irradiance(&moon, band) / expected - 1.0;
                    assert!(
                        error.abs() < 6.0e-3,
                        "{wavelength} nm, {source} {view}: {error}"
                    );
                });
            }
        }
    }

    #[test]
    fn moonlight_follows_the_distance_and_the_phase_of_the_moon() {
        let light = |phase, distance| {
            let moon = moon(phase, place(60.0, 30.0), Kilometers::new(distance));
            let sky = sky(AtmosphericConditions::paranal_average(), moon);
            let light = sky.light(place(45.0, 110.0)).unwrap();
            [
                light.integrated.value(),
                light.b_flux_s10.value(),
                light.v_flux_s10.value(),
            ]
        };
        let reference = light(60.0, 384_400.0);
        let brighter = |light: [f64; 3], expected: f64| {
            for (light, reference) in light.into_iter().zip(reference) {
                assert!((light / reference / expected - 1.0).abs() < 1.0e-12);
            }
        };
        brighter(light(60.0, 350_000.0), (384_400.0_f64 / 350_000.0).powi(2));
        let phase = |angle: f64| {
            lunar_phase_attenuation_jones2013(Radians::new(angle.to_radians())).value()
        };
        brighter(light(10.0, 384_400.0), phase(10.0) / phase(60.0));
    }

    #[test]
    fn sub_bands_add_up_and_read_the_same_light() {
        let moon = moon(20.0, place(35.0, 200.0), MEAN_MOON_DISTANCE);
        let sky = sky(AtmosphericConditions::paranal_average(), moon);
        let direction = place(62.0, 80.0);
        let light = sky.light(direction).unwrap();
        let part = |lower, upper| {
            let band = [lower, upper].map(Nanometers::new);
            sky.between(direction, band).unwrap().value()
        };
        let ends = [300.0, 333.3, 445.0, 445.25, 551.0, 650.0];
        let sum: f64 = ends.windows(2).map(|ends| part(ends[0], ends[1])).sum();
        assert!((sum / light.integrated.value() - 1.0).abs() < 1.0e-13);
        // A narrow band around 551 nm has the light of the V diagnostic.
        let radiance = SpectralBandPhotonRadiance::new(part(550.999, 551.001) / 0.002);
        let v = s10_for_spectral_photon_radiance(radiance, V);
        assert!((v / light.v_flux_s10 - 1.0).abs() < 1.0e-3);
    }
}
