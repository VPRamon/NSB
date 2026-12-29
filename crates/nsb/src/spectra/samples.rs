// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! The wavelengths at which every component gives its spectrum, and sums over them.

use crate::error::{NsbError, Result};
use crate::units::length::Nanometers;
use crate::units::radiometry::{
    PhotonsPerSquareCentimeterNanosecondSteradian as BandPhotonRadiance,
    PhotonsPerSquareCentimeterNanosecondSteradianNanometer as SpectralBandPhotonRadiance, S10s,
};
use crate::units::s10_for_spectral_photon_radiance;

/// The band of NSB.
pub(crate) const BAND: [Nanometers; 2] = [Nanometers::new(300.0), Nanometers::new(650.0)];

/// Wavelengths of the B and V diagnostics.
pub(crate) const B: Nanometers = Nanometers::new(445.0);
pub(crate) const V: Nanometers = Nanometers::new(551.0);

/// One sample at every nanometre of the band.
pub(crate) const SAMPLES: usize = 351;

pub(crate) type Samples = [f64; SAMPLES];

/// The wavelength of a sample.
pub(crate) fn wavelength(sample: usize) -> Nanometers {
    BAND[0] + Nanometers::new(sample as f64)
}

/// Photon radiance at every nanometre of the band, in photons cm⁻² ns⁻¹ sr⁻¹ nm⁻¹.
#[derive(Debug, Clone)]
pub(crate) struct PhotonSpectrum(Samples);

impl PhotonSpectrum {
    pub(crate) const DARK: Self = Self([0.0; SAMPLES]);

    /// The light of a component. It is an error where it is negative or not finite.
    pub(crate) fn new(component: &str, radiance: Samples) -> Result<Self> {
        // Without an early exit, so that several values are compared at a time.
        let impossible = radiance.iter().fold(0, |found, value| {
            found | u64::from(!(0.0..=f64::MAX).contains(value))
        });
        if impossible == 0 {
            return Ok(Self(radiance));
        }
        Err(NsbError::OutOfRange(format!(
            "the spectrum of {component} must be finite and non-negative"
        )))
    }

    /// Radiance at one sample of the band.
    pub(crate) fn at(&self, sample: usize) -> SpectralBandPhotonRadiance {
        SpectralBandPhotonRadiance::new(self.0[sample])
    }

    /// Light from one wavelength of the band to a longer one.
    pub(crate) fn between(&self, band: [Nanometers; 2]) -> BandPhotonRadiance {
        BandPhotonRadiance::new(between(&self.0, band))
    }

    /// Light of the whole band.
    pub(crate) fn integrated(&self) -> BandPhotonRadiance {
        self.between(BAND)
    }

    pub(crate) fn light(&self) -> BandLight {
        let s10 = |wavelength: Nanometers| {
            let radiance = self.at((wavelength - BAND[0]).value() as usize);
            s10_for_spectral_photon_radiance(radiance, wavelength)
        };
        BandLight {
            integrated: self.integrated(),
            b_flux_s10: s10(B),
            v_flux_s10: s10(V),
        }
    }
}

/// Integral over the wavelength from one of the band to a longer one, with straight lines
/// between the samples.
pub(crate) fn between(samples: &Samples, band: [Nanometers; 2]) -> f64 {
    let [lower, upper] = band.map(|end| (end - BAND[0]).value());
    // The cell between one sample and the next, from one position to another.
    let part = |cell: usize, from: f64, to: f64| {
        let middle = 0.5 * (from + to) - cell as f64;
        (to - from) * (samples[cell] + middle * (samples[cell + 1] - samples[cell]))
    };
    let (first, last) = (lower as usize, upper.ceil() as usize - 1);
    if first == last {
        return part(first, lower, upper);
    }
    let inside = &samples[first + 1..=last];
    part(first, lower, (first + 1) as f64) + part(last, last as f64, upper) + sum(inside)
        - 0.5 * (samples[first + 1] + samples[last])
}

/// Sum of many values, eight at a time.
fn sum(values: &[f64]) -> f64 {
    let (chunks, rest) = values.as_chunks::<8>();
    let mut sums = [0.0; 8];
    for chunk in chunks {
        for (sum, value) in sums.iter_mut().zip(chunk) {
            *sum += value;
        }
    }
    sums.iter().chain(rest).sum()
}

/// Light of a component over the whole band, and its brightness at 445 and 551 nm.
#[derive(Debug, Clone, Copy)]
pub(crate) struct BandLight {
    pub(crate) integrated: BandPhotonRadiance,
    pub(crate) b_flux_s10: S10s,
    pub(crate) v_flux_s10: S10s,
}

impl BandLight {
    pub(crate) const NONE: Self = Self {
        integrated: BandPhotonRadiance::new(0.0),
        b_flux_s10: S10s::new(0.0),
        v_flux_s10: S10s::new(0.0),
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nm(ends: [f64; 2]) -> [Nanometers; 2] {
        ends.map(Nanometers::new)
    }

    /// The values of a function of the wavelength in nm.
    fn sampled(value: impl Fn(f64) -> f64) -> Samples {
        std::array::from_fn(|i| value(wavelength(i).value()))
    }

    #[test]
    fn bands_have_the_integral_of_the_straight_lines() {
        // 2λ − 100 has the mean of its two ends in every band.
        let line = PhotonSpectrum::new("test", sampled(|w| 2.0 * w - 100.0)).unwrap();
        for [lower, upper] in [
            [300.0, 650.0],
            [350.0, 470.0],
            [350.25, 469.75],
            [400.2, 400.7],
            [300.0, 300.000_001],
            [649.999_999, 650.0],
        ] {
            let expected = (lower + upper - 100.0) * (upper - lower);
            let actual = line.between(nm([lower, upper])).value();
            let error = (actual / expected - 1.0).abs();
            assert!(error < 1.0e-13, "{lower}-{upper}: {actual} {expected}");
        }
        // Between two samples a curve is a straight line: a corner at 400 nm.
        let corner = PhotonSpectrum(sampled(|w| f64::from(u8::from(w == 400.0))));
        assert_eq!(corner.integrated().value(), 1.0);
        assert_eq!(corner.between(nm([399.5, 400.5])).value(), 0.75);
    }

    #[test]
    fn bands_agree_with_the_integral_of_siderust_and_add_up() {
        let wave = sampled(|w| 1.0 + (w / 7.0).sin());
        let wavelengths = sampled(|w| w);
        let spectrum = PhotonSpectrum::new("test", wave).unwrap();
        let mut sum = 0.0;
        for ends in [300.0, 317.3, 317.4, 450.25, 451.0, 650.0].windows(2) {
            let [lower, upper] = [ends[0], ends[1]];
            let part = spectrum.between(nm([lower, upper])).value();
            let expected = siderust::optica::spectrum::integrate::trapz_range(
                &wavelengths,
                &wave,
                lower,
                upper,
            );
            assert!((part - expected).abs() < 1.0e-13 * expected);
            sum += part;
        }
        let whole = spectrum.integrated().value();
        assert!((sum / whole - 1.0).abs() < 1.0e-13);
    }

    #[test]
    fn diagnostics_read_the_samples_of_their_wavelength() {
        let light = PhotonSpectrum(sampled(|w| match w {
            445.0 => 1.0,
            551.0 => 2.0,
            _ => 0.0,
        }))
        .light();
        let expected = |radiance, wavelength| {
            s10_for_spectral_photon_radiance(SpectralBandPhotonRadiance::new(radiance), wavelength)
        };
        assert_eq!(light.b_flux_s10, expected(1.0, Nanometers::new(445.0)));
        assert_eq!(light.v_flux_s10, expected(2.0, Nanometers::new(551.0)));
    }

    #[test]
    fn impossible_light_is_an_error() {
        for bad in [-1.0e-30, f64::NAN, f64::INFINITY] {
            let mut radiance = [1.0; SAMPLES];
            radiance[SAMPLES - 1] = bad;
            let error = PhotonSpectrum::new("moonlight", radiance).unwrap_err();
            assert!(matches!(&error, NsbError::OutOfRange(m) if m.contains("moonlight")));
        }
        assert_eq!(PhotonSpectrum::DARK.integrated().value(), 0.0);
    }
}
