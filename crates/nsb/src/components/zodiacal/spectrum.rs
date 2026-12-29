// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Zodiacal-light spectral computation.
//!
//! Builds the wavelength-resolved and integrated zodiacal photon radiance from:
//!
//! 1. An S10 brightness at 500 nm (from the Leinert grid, scaled to the distance
//!    between the Earth and the Sun, or a custom source).
//! 2. The solar spectrum: one S10 is a fixed fraction of it at every wavelength.
//! 3. A wavelength-dependent reddening factor (Leinert et al. 1998, Eq. 22), which is
//!    one at 500 nm.
//! 4. An optional atmospheric extinction strategy.
//!
//! The integration covers the 300–650 nm band. B/V surface brightnesses are
//! computed by interpolation at exactly 445 nm and 551 nm respectively.

use crate::error::{NsbError, Result};
use crate::site::AtmosphericConditions;
use crate::spectra::solar::SolarSpectrum;
use crate::units::{
    s10_for_spectral_photon_radiance, PerSteradian, Quantity, SolarSpectralIrradiance,
    WattPerSquareMeterSteradianMicrometer, S10_TO_W_M2_SR_NM,
};
use siderust::optica::data::Provenance;
use siderust::optica::grid::OutOfRange;
use siderust::optica::spectrum::{Interpolation, SampledSpectrum};

use super::extinction::ZodiacalExtinction;
use super::geometry::ZodiacalGeometry;
use super::leinert::{Leinert1998Grid, LEINERT_S10_TO_W_M2_SR_UM};
use super::output::ZodiacalOutputs;
use super::reddening::reddening_factor;

use crate::units::angular::Degrees;
use crate::units::length::{Nanometer, Nanometers};
use crate::units::radiometry::{
    spectral_radiance_to_photon_radiance_ns_nm,
    PhotonPerSquareCentimeterNanosecondSteradian as BandPhotonRadianceUnit,
    PhotonPerSquareCentimeterNanosecondSteradianNanometer as SpectralBandPhotonRadianceUnit,
    PhotonsPerSquareCentimeterNanosecondSteradian as BandPhotonRadiance, S10s as S10,
};

pub(super) const WL_LOW: Nanometers = Nanometers::new(300.0);
pub(super) const WL_HIGH: Nanometers = Nanometers::new(650.0);
pub(super) const B_FILTER: Nanometers = Nanometers::new(445.0);
pub(super) const V_FILTER: Nanometers = Nanometers::new(551.0);

/// Radiance of one S10 as a fraction of the solar irradiance at the same wavelength.
///
/// One S10 is a star of magnitude 10 and solar colour per square degree:
/// `6.61e-12 F☉(λ) sr⁻¹` (Leinert et al. 1998, Sect. 2).
const S10_PER_SOLAR_IRRADIANCE: PerSteradian = PerSteradian::new(6.61e-12);

type FallbackRadiance = Quantity<WattPerSquareMeterSteradianMicrometer>;

type ZodiacalPhotonSpectrum = SampledSpectrum<Nanometer, SpectralBandPhotonRadianceUnit>;

/// Compute scalar zodiacal outputs using the default Leinert brightness source.
pub(super) fn compute_outputs(
    geom: &ZodiacalGeometry,
    solar: &SolarSpectrum,
    extinction: ZodiacalExtinction,
    atmosphere: AtmosphericConditions,
) -> Result<ZodiacalOutputs> {
    let s10_500 = Leinert1998Grid::brightness(geom.beta, geom.delta_lambda, geom.sun_distance)?;
    compute_outputs_with_s10(geom, solar, extinction, atmosphere, s10_500)
}

/// Compute scalar zodiacal outputs from an explicit 500 nm S10 brightness.
///
/// This is used by custom brightness grids so they do not need to be routed
/// through the built-in Leinert lookup.
pub(super) fn compute_outputs_with_s10(
    geom: &ZodiacalGeometry,
    solar: &SolarSpectrum,
    extinction: ZodiacalExtinction,
    atmosphere: AtmosphericConditions,
    s10_500: S10,
) -> Result<ZodiacalOutputs> {
    let (spectrum, b_zl_um, v_zl_um) =
        zodiacal_samples(geom, solar, extinction, atmosphere, s10_500)?;

    let integrated = integrate_photon_spectrum(&spectrum);
    let (b_flux, v_flux) = interpolate_bv(&spectrum, b_zl_um, v_zl_um);

    Ok(ZodiacalOutputs {
        integrated,
        b_flux_s10: b_flux,
        v_flux_s10: v_flux,
    })
}

pub(super) fn compute_band(
    geom: &ZodiacalGeometry,
    solar: &SolarSpectrum,
    extinction: ZodiacalExtinction,
    atmosphere: AtmosphericConditions,
    lower: Nanometers,
    upper: Nanometers,
) -> Result<BandPhotonRadiance> {
    let s10 = Leinert1998Grid::brightness(geom.beta, geom.delta_lambda, geom.sun_distance)?;
    let (spectrum, _, _) = zodiacal_samples(geom, solar, extinction, atmosphere, s10)?;
    Ok(spectrum
        .integrate_range(lower, upper)
        .to::<BandPhotonRadianceUnit>())
}

fn zodiacal_samples(
    geom: &ZodiacalGeometry,
    solar: &SolarSpectrum,
    extinction: ZodiacalExtinction,
    atmosphere: AtmosphericConditions,
    s10_500: S10,
) -> Result<(ZodiacalPhotonSpectrum, FallbackRadiance, FallbackRadiance)> {
    if !s10_500.is_finite() || s10_500.value() < 0.0 {
        return Err(NsbError::OutOfRange(format!(
            "zodiacal 500 nm S10 brightness must be finite and non-negative, got {}",
            s10_500.value()
        )));
    }
    let sunlight_fraction = S10_PER_SOLAR_IRRADIANCE * s10_500.value();
    let zenith = geom.zenith.unwrap_or(Degrees::new(0.0));
    let solar_xs = solar.xs_raw();
    let solar_ys = solar.ys_raw();

    let mut wavelengths_nm = Vec::with_capacity(solar_xs.len());
    let mut photon_radiance = Vec::with_capacity(solar_xs.len());
    let (mut b_zl_um, mut v_zl_um) = (FallbackRadiance::new(0.0), FallbackRadiance::new(0.0));
    let (mut b_dist, mut v_dist) = (
        Nanometers::new(f64::INFINITY),
        Nanometers::new(f64::INFINITY),
    );

    for (&lambda_nm, &solar_flux) in solar_xs.iter().zip(solar_ys.iter()) {
        let wavelength = Nanometers::new(lambda_nm);
        if !wavelength.is_finite() || wavelength < WL_LOW || wavelength > WL_HIGH {
            continue;
        }

        let zl = SolarSpectralIrradiance::new(solar_flux)
            * sunlight_fraction
            * reddening_factor(geom.beta, geom.delta_lambda, wavelength).value();
        let trans = extinction.transmission(
            S10_TO_W_M2_SR_NM * s10_500.value(),
            wavelength,
            zenith,
            atmosphere,
        )?;
        let zl_ext = zl * trans.value();
        let zl_ext_um = zl_ext.to::<WattPerSquareMeterSteradianMicrometer>();

        let b_delta = (wavelength - B_FILTER).abs();
        if b_delta < b_dist {
            b_dist = b_delta;
            b_zl_um = zl_ext_um;
        }

        let v_delta = (wavelength - V_FILTER).abs();
        if v_delta < v_dist {
            v_dist = v_delta;
            v_zl_um = zl_ext_um;
        }

        let density = spectral_radiance_to_photon_radiance_ns_nm(zl_ext, wavelength);
        wavelengths_nm.push(lambda_nm);
        photon_radiance.push(density.value());
    }

    if wavelengths_nm.is_empty() {
        return Err(NsbError::OutOfRange(
            "solar spectrum has no samples in the 300–650 nm zodiacal band".to_string(),
        ));
    }

    let spectrum = ZodiacalPhotonSpectrum::from_raw(
        wavelengths_nm,
        photon_radiance,
        Interpolation::Linear,
        OutOfRange::ClampToEndpoints,
        Some(Provenance::computed("zodiacal")),
    )
    .map_err(|e| NsbError::Interpolation(format!("zodiacal spectrum: {e}")))?;

    Ok((spectrum, b_zl_um, v_zl_um))
}

fn integrate_photon_spectrum(spectrum: &ZodiacalPhotonSpectrum) -> BandPhotonRadiance {
    spectrum
        .integrate_range(WL_LOW, WL_HIGH)
        .to::<BandPhotonRadianceUnit>()
}

fn interpolate_bv(
    spectrum: &ZodiacalPhotonSpectrum,
    b_zl_um: FallbackRadiance,
    v_zl_um: FallbackRadiance,
) -> (S10, S10) {
    let b_s10 = interp_linear_or_nearest(spectrum, B_FILTER, b_zl_um);
    let v_s10 = interp_linear_or_nearest(spectrum, V_FILTER, v_zl_um);
    (b_s10, v_s10)
}

fn interp_linear_or_nearest(
    spectrum: &ZodiacalPhotonSpectrum,
    target: Nanometers,
    fallback_zl_um: FallbackRadiance,
) -> S10 {
    if spectrum.contains(target) {
        if let Ok(density) = spectrum.try_interp_at(target) {
            return s10_for_spectral_photon_radiance(density, target);
        }
    }

    S10::new(fallback_zl_um / LEINERT_S10_TO_W_M2_SR_UM)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::units::radiometry::PhotonPerSquareCentimeterNanosecondSteradianNanometer;

    #[test]
    fn bv_fallback_preserves_physical_radiance_units() {
        // Neither diagnostic wavelength is sampled: exercise the fallback
        // boundary with physical radiances corresponding to 7 and 11 S10.
        let spectrum = ZodiacalPhotonSpectrum::from_raw(
            vec![350.0, 360.0],
            vec![1.0, 1.0],
            Interpolation::Linear,
            OutOfRange::ClampToEndpoints,
            None,
        )
        .unwrap();
        let (b, v) = interpolate_bv(
            &spectrum,
            LEINERT_S10_TO_W_M2_SR_UM * 7.0,
            LEINERT_S10_TO_W_M2_SR_UM * 11.0,
        );
        assert!((b.value() - 7.0).abs() < 1e-12);
        assert!((v.value() - 11.0).abs() < 1e-12);
    }

    #[test]
    fn typed_zodiacal_spectrum_integrates_to_band_photon_radiance() {
        let spectrum = ZodiacalPhotonSpectrum::from_raw(
            vec![300.0, 650.0],
            vec![1.0, 1.0],
            Interpolation::Linear,
            OutOfRange::ClampToEndpoints,
            None,
        )
        .expect("typed spectrum");

        let integrated = integrate_photon_spectrum(&spectrum);
        assert!((integrated.value() - 350.0).abs() < 1.0e-12);
        let midpoint = spectrum.interp_at(Nanometers::new(475.0));
        let _: crate::units::Quantity<PhotonPerSquareCentimeterNanosecondSteradianNanometer> =
            midpoint;
    }

    /// Leinert et al. (1998), Table 19: zodiacal light at 90° from the Sun in the
    /// ecliptic, where it is 202 S10 at 500 nm. The table prints two digits and used an
    /// earlier measurement of the Sun.
    #[test]
    fn published_radiance_at_ninety_degrees_is_reproduced() {
        let geometry = ZodiacalGeometry {
            beta: crate::units::angular::Radians::new(0.0),
            delta_lambda: crate::units::angular::Radians::new(std::f64::consts::FRAC_PI_2),
            sun_distance: siderust::qtty::AstronomicalUnits::new(1.0),
            zenith: None,
        };
        let (spectrum, _, _) = zodiacal_samples(
            &geometry,
            &crate::spectra::solar::load().unwrap(),
            ZodiacalExtinction::None,
            AtmosphericConditions::paranal_average(),
            S10::new(202.0),
        )
        .unwrap();
        for (wavelength, published) in [(300.0, 5.3e-7), (400.0, 2.2e-6), (500.0, 2.6e-6)] {
            let wavelength = Nanometers::new(wavelength);
            let published = FallbackRadiance::new(published);
            let expected = spectral_radiance_to_photon_radiance_ns_nm(published.to(), wavelength);
            let ratio = spectrum.interp_at(wavelength).ratio_to(expected).value();
            assert!((0.95..1.0).contains(&ratio), "{wavelength}: {ratio}");
        }
    }

    #[test]
    fn integration_matches_sampled_domain_when_band_edge_samples_are_missing() {
        let spectrum = ZodiacalPhotonSpectrum::from_raw(
            vec![300.5, 649.0],
            vec![2.0, 4.0],
            Interpolation::Linear,
            OutOfRange::ClampToEndpoints,
            None,
        )
        .expect("edge-missing spectrum");

        let integrated = integrate_photon_spectrum(&spectrum);
        let range_integral = spectrum
            .integrate_range(WL_LOW, WL_HIGH)
            .to::<BandPhotonRadianceUnit>();
        let full_grid_integral = spectrum.integrate().to::<BandPhotonRadianceUnit>();

        assert!((integrated.value() - 1_045.5).abs() < 1.0e-12);
        assert!((integrated.value() - range_integral.value()).abs() < 1.0e-12);
        assert!((integrated.value() - full_grid_integral.value()).abs() < 1.0e-12);
    }
}
