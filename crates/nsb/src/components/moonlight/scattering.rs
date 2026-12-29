// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Light of a far-away source that the air of a place scatters toward its ground.
//!
//! Molecules and aerosol scatter it once with their complete phase functions, along paths
//! through air that thins out with height at the rate of each of them. The layers of
//! [`crate::transport::adding`] add the light that is scattered again. Each direction has
//! the airmass of Young (1994) instead of that of a flat atmosphere.
//!
//! Computing this takes too long to do it for each direction. A table for the air of a
//! place holds it as smooth functions of both airmasses, at a few wavelengths.

use crate::error::{NsbError, Result};
use crate::evaluator::HorizontalTarget;
use crate::recent::Recent;
use crate::site::aerosol::{AerosolCurves, AerosolPhase, SCALE_HEIGHT, SCATTERED_SHARE};
use crate::site::AtmosphericConditions;
use crate::spectra::BAND;
use crate::transport::adding::{repeated_scattering, Layer, Slant, ANGLES, MODES, TERMS};
use crate::transport::gauss_unit_interval;
use crate::transport::slant::{airmass_at, polynomials, zenith_nodes};
use crate::units::angular::{Degrees, Radian};
use crate::units::length::Nanometers;
use siderust::qtty::Kilometers;
use std::array::from_fn;
use std::f64::consts::PI;
use std::sync::{Arc, OnceLock};

/// Wavelengths of a table: the nodes of a Chebyshev series over the band.
pub(super) const WAVELENGTHS: usize = 10;

pub(super) fn wavelengths() -> [Nanometers; WAVELENGTHS] {
    cheby::nodes_mapped(BAND[0].value(), BAND[1].value()).map(Nanometers::new)
}

/// The light that the aerosol scatters once, without its phase function, and then the
/// harmonics in azimuth of all the rest. The odd ones are divided by the sines of both
/// zenith angles, because otherwise they are not smooth at the zenith.
const PARTS: usize = 1 + MODES;
/// Each part at each wavelength, for one line of sight, and for each of them.
const VIEW: usize = PARTS * WAVELENGTHS;
const VIEWS: usize = ANGLES * VIEW;

/// Points along a path at which the light is scattered once.
const POINTS: usize = 12;

/// Heights that divide the air for the light that is scattered again.
const LAYERS: [[Kilometers; 2]; 4] = {
    const fn km(height: f64) -> Kilometers {
        Kilometers::new(height)
    }
    [
        [km(6.0), km(f64::INFINITY)],
        [km(2.5), km(6.0)],
        [km(0.9), km(2.5)],
        [km(0.0), km(0.9)],
    ]
};

/// The air above a place at one wavelength.
struct Air {
    molecules: Species,
    aerosol: Species,
    /// Share of the light that the ground reflects.
    ground: f64,
}

/// What molecules, or aerosol, do with light.
struct Species {
    /// Vertical optical depth.
    depth: f64,
    /// Height in which its density falls by a factor e.
    scale_height: Kilometers,
    /// Share of the light it removes that it scatters.
    scattered: f64,
    /// Mean of its phase function times each Legendre polynomial.
    legendre: [f64; TERMS],
}

impl Air {
    fn new(conditions: &AtmosphericConditions, wavelength: Nanometers) -> Self {
        let [molecules, aerosol] = conditions.vertical_depths(wavelength);
        let mut dipole = [0.0; TERMS];
        [dipole[0], dipole[2]] = [1.0, 0.1];
        Self {
            molecules: Species {
                depth: molecules.value(),
                scale_height: conditions.rayleigh_scale_height,
                scattered: 1.0,
                legendre: dipole,
            },
            aerosol: Species {
                depth: aerosol.value(),
                scale_height: SCALE_HEIGHT,
                scattered: SCATTERED_SHARE,
                legendre: AerosolPhase::bundled().legendre(wavelength),
            },
            ground: 0.0,
        }
    }

    /// Each of the parts, for every line of sight (second index) and source (third index).
    fn scatter(&self, slants: [Slant; ANGLES]) -> Result<[[[f64; ANGLES]; ANGLES]; PARTS]> {
        let layers = LAYERS.map(|heights| {
            let parts = [&self.molecules, &self.aerosol].map(|species| species.between(heights));
            Layer {
                depth: parts[0].depth + parts[1].depth,
                scattering: from_fn(|l| parts[0].scattering[l] + parts[1].scattering[l]),
            }
        });
        let again = repeated_scattering(slants, &layers, self.ground)?;
        let molecules = self.molecules.once(&self.aerosol)?;
        let aerosol = self.aerosol.once(&self.molecules)?;

        let mut parts = [[[0.0; ANGLES]; ANGLES]; PARTS];
        for (i, view) in slants.iter().enumerate() {
            for (j, source) in slants.iter().enumerate() {
                let both = [view.airmass, source.airmass];
                parts[0][i][j] = aerosol(both) / (4.0 * PI);
                // 1 + cos²θ, for the angle θ between both directions.
                let along = view.cosine * source.cosine;
                let across = view.sine() * source.sine();
                let dipole = [
                    1.0 + along * along + 0.5 * across * across,
                    along * across,
                    0.25 * across * across,
                ];
                let once = 3.0 / (16.0 * PI) * molecules(both);
                for m in 0..MODES {
                    parts[1 + m][i][j] = again[m][i][j] + dipole.get(m).map_or(0.0, |d| once * d);
                }
            }
        }
        Ok(parts)
    }
}

impl Species {
    fn between(&self, [low, high]: [Kilometers; 2]) -> Layer {
        let above = |height: Kilometers| (-(height / self.scale_height)).exp();
        let depth = self.depth * (above(low) - above(high));
        Layer {
            depth,
            scattering: self.legendre.map(|mean| depth * self.scattered * mean),
        }
    }

    /// Light that this species scatters once along a line of sight, before its phase
    /// function, for the airmass of the line of sight and that of the source.
    fn once(&self, other: &Self) -> Result<impl Fn([f64; 2]) -> f64> {
        // The points have equal shares of this species between them, so the share of the
        // other one above a point follows from its scale height.
        let rate = self.scale_height / other.scale_height;
        let total = self.depth + other.depth;
        let points: Vec<_> = gauss_unit_interval(POINTS)?
            .into_iter()
            .map(|(share, weight)| {
                let above = self.depth * share + other.depth * share.powf(rate);
                (above, weight)
            })
            .collect();
        let strength = self.scattered * self.depth;
        Ok(move |[view, source]: [f64; 2]| {
            let light = |&(above, weight): &(f64, f64)| {
                weight * (-(above * source + (total - above) * view)).exp()
            };
            strength * view * points.iter().map(light).sum::<f64>()
        })
    }
}

/// Light that the air of a place scatters, from any source toward any line of sight.
#[derive(Debug)]
pub(crate) struct ScatteringTable {
    /// Coefficients of Chebyshev series in the logarithm of the airmass, for the source
    /// (first index) and for the line of sight.
    series: Vec<[f64; VIEWS]>,
}

impl ScatteringTable {
    /// The table of an atmosphere, computed the first time it is seen.
    pub(super) fn shared(conditions: AtmosphericConditions) -> Result<Arc<Self>> {
        static TABLES: Recent<AtmosphericConditions, ScatteringTable> = Recent::new();
        TABLES.get(conditions, || Self::new(&conditions))
    }

    fn new(conditions: &AtmosphericConditions) -> Result<Self> {
        conditions.validate()?;
        let zeniths = zenith_nodes::<ANGLES>();
        let slants = zeniths.map(|zenith| Slant {
            cosine: zenith.cos(),
            airmass: airmass_at(zenith),
        });
        let mut series = vec![[0.0; VIEWS]; ANGLES];
        for (w, wavelength) in wavelengths().into_iter().enumerate() {
            let parts = Air::new(conditions, wavelength).scatter(slants)?;
            for (p, light) in parts.into_iter().enumerate() {
                let odd = p >= 1 && (p - 1) % 2 == 1;
                let smooth: [[f64; ANGLES]; ANGLES] = from_fn(|view| {
                    cheby::fit_coeffs(&from_fn(|source| {
                        let sines = zeniths[view].sin() * zeniths[source].sin();
                        light[view][source] / if odd { sines } else { 1.0 }
                    }))
                });
                for (source, series) in series.iter_mut().enumerate() {
                    let along_view = cheby::fit_coeffs(&smooth.map(|row| row[source]));
                    for (view, coefficient) in along_view.into_iter().enumerate() {
                        series[view * VIEW + p * WAVELENGTHS + w] = coefficient;
                    }
                }
            }
        }
        if series.as_flattened().iter().all(|value| value.is_finite()) {
            return Ok(Self { series });
        }
        Err(NsbError::OutOfRange(
            "this atmosphere has no finite scattered light".into(),
        ))
    }

    /// The light of one source above the horizon.
    pub(super) fn lit_from(&self, source: HorizontalTarget) -> ScatteredLight {
        ScatteredLight {
            source,
            series: at_zenith(zenith_of(source), &self.series),
        }
    }
}

/// Light of one source that the air of a place scatters toward any line of sight.
#[derive(Debug)]
pub(super) struct ScatteredLight {
    source: HorizontalTarget,
    series: [f64; VIEWS],
}

impl ScatteredLight {
    /// Radiance toward a direction above the horizon at each of the [`wavelengths`], in
    /// sr⁻¹ for a source with an irradiance of one above the atmosphere.
    pub(super) fn toward(&self, direction: HorizontalTarget) -> [f64; WAVELENGTHS] {
        let [view, source] = [direction, self.source].map(zenith_of);
        let parts = at_zenith(view, self.series.as_chunks::<VIEW>().0);
        let [once, harmonics @ ..] = parts.as_chunks::<WAVELENGTHS>().0 else {
            unreachable!("a view has all the parts")
        };
        let phase = aerosol_curves().toward(direction.angular_separation(&self.source));
        let mut light: [f64; WAVELENGTHS] = from_fn(|w| once[w] * phase[w]);

        let sines = view.sin() * source.sin();
        let azimuth = (direction.az() - self.source.az()).cos();
        let (mut before, mut now) = (azimuth, 1.0);
        for (m, harmonic) in harmonics.iter().enumerate() {
            let sides = if m == 0 { 1.0 } else { 2.0 };
            let factor = sides * now * if m % 2 == 1 { sines } else { 1.0 };
            for (light, harmonic) in light.iter_mut().zip(harmonic) {
                *light += factor * harmonic;
            }
            (before, now) = (now, 2.0 * azimuth * now - before);
        }
        light
    }
}

fn aerosol_curves() -> &'static AerosolCurves<WAVELENGTHS> {
    static CURVES: OnceLock<AerosolCurves<WAVELENGTHS>> = OnceLock::new();
    CURVES.get_or_init(|| AerosolPhase::bundled().at(wavelengths()))
}

fn zenith_of(direction: HorizontalTarget) -> f64 {
    (Degrees::new(90.0) - direction.alt())
        .to::<Radian>()
        .value()
}

/// Values of many series at once.
fn at_zenith<const N: usize>(zenith: f64, series: &[[f64; N]]) -> [f64; N] {
    let polynomials = polynomials::<ANGLES>(airmass_at(zenith));
    let series: &[[f64; N]; ANGLES] = series.try_into().expect("one row for each polynomial");
    from_fn(|i| (0..ANGLES).fold(0.0, |sum, n| sum + polynomials[n] * series[n][i]))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::units::dimensionless::OpticalDepths;
    use serde::Deserialize;
    use siderust::atmosphere::MieParams;
    use siderust::qtty::Hectopascals;

    /// Solutions of the equation of radiative transfer by discrete ordinates, with other
    /// software. `scripts/generate-moonlight-scattering-reference.py` computes them.
    #[derive(Deserialize)]
    pub(in crate::components::moonlight) struct Reference {
        pub(in crate::components::moonlight) wavelengths_nm: Vec<f64>,
        source_zeniths_deg: Vec<f64>,
        view_zeniths_deg: Vec<f64>,
        azimuths_deg: Vec<f64>,
        pub(in crate::components::moonlight) cases: Vec<Case>,
    }

    #[derive(Deserialize)]
    pub(in crate::components::moonlight) struct Case {
        surface_pressure_hpa: f64,
        aerosol_optical_depth_550nm: f64,
        angstrom_exponent: f64,
        pub(in crate::components::moonlight) ground_albedo: f64,
        /// By wavelength, source, line of sight and azimuth between both.
        radiance_per_irradiance_sr: Vec<Vec<Vec<Vec<f64>>>>,
    }

    pub(in crate::components::moonlight) fn reference() -> Reference {
        let text = include_str!("../../../tests/data/moonlight-scattering-reference.json");
        serde_json::from_str(text).unwrap()
    }

    impl Reference {
        /// Calls `check` with the source, the line of sight and the radiance of each value.
        pub(in crate::components::moonlight) fn for_each(
            &self,
            case: &Case,
            wavelength: usize,
            mut check: impl FnMut(HorizontalTarget, HorizontalTarget, f64),
        ) {
            let place = |zenith: f64, azimuth: f64| {
                HorizontalTarget::new(Degrees::new(90.0 - zenith), Degrees::new(azimuth))
            };
            let by_source = &case.radiance_per_irradiance_sr[wavelength];
            for (source, by_view) in self.source_zeniths_deg.iter().zip(by_source) {
                for (view, by_azimuth) in self.view_zeniths_deg.iter().zip(by_view) {
                    for (azimuth, radiance) in self.azimuths_deg.iter().zip(by_azimuth) {
                        check(
                            place(*source, 100.0),
                            place(*view, 100.0 + azimuth),
                            *radiance,
                        );
                    }
                }
            }
        }
    }

    impl Case {
        pub(in crate::components::moonlight) fn conditions(&self) -> AtmosphericConditions {
            let pressure = Hectopascals::new(self.surface_pressure_hpa);
            let mut air = AtmosphericConditions::clear_sky_with_pressure(pressure).unwrap();
            air.mie_params = MieParams {
                tau0: OpticalDepths::new(self.aerosol_optical_depth_550nm),
                alpha: -self.angstrom_exponent,
                lambda_ref: Nanometers::new(550.0),
            };
            air
        }
    }

    fn air(pressure: f64, aerosol: f64, exponent: f64) -> AtmosphericConditions {
        let pressure = Hectopascals::new(pressure);
        AtmosphericConditions {
            mie_params: MieParams {
                tau0: OpticalDepths::new(aerosol),
                alpha: -exponent,
                lambda_ref: Nanometers::new(550.0),
            },
            ..AtmosphericConditions::clear_sky_with_pressure(pressure).unwrap()
        }
    }

    fn place(altitude: f64, azimuth: f64) -> HorizontalTarget {
        HorizontalTarget::new(Degrees::new(altitude), Degrees::new(azimuth))
    }

    /// Places at some zenith angles, and the light between them without a table.
    struct Direct {
        zeniths: [f64; ANGLES],
        parts: [[[f64; ANGLES]; ANGLES]; PARTS],
        wavelength: Nanometers,
    }

    impl Direct {
        fn new(
            air: &Air,
            wavelength: Nanometers,
            zeniths: [f64; ANGLES],
            airmass: fn(f64) -> f64,
        ) -> Self {
            let slants = zeniths.map(|zenith| Slant {
                cosine: zenith.to_radians().cos(),
                airmass: airmass(zenith.to_radians()),
            });
            let parts = air.scatter(slants).unwrap();
            Self {
                zeniths,
                parts,
                wavelength,
            }
        }

        fn light(&self, view: HorizontalTarget, source: HorizontalTarget) -> f64 {
            let [i, j] = [view, source].map(|place| {
                let zenith = 90.0 - place.alt().value();
                let mut zeniths = self.zeniths.iter();
                zeniths.position(|z| (z - zenith).abs() < 1.0e-9).unwrap()
            });
            let separation = view.angular_separation(&source);
            let azimuth = (view.az() - source.az()).to::<Radian>().value();
            let once = AerosolPhase::bundled().lookup(separation, self.wavelength);
            (0..MODES).fold(once * self.parts[0][i][j], |sum, m| {
                let sides = if m == 0 { 1.0 } else { 2.0 };
                sum + sides * self.parts[1 + m][i][j] * (m as f64 * azimuth).cos()
            })
        }
    }

    #[test]
    fn a_flat_atmosphere_agrees_with_discrete_ordinates() {
        let reference = reference();
        // The angles of the reference, and then any others.
        let angles = [
            &reference.view_zeniths_deg[..],
            &reference.source_zeniths_deg,
        ]
        .concat();
        let zeniths = from_fn(|i| angles.get(i).map_or(i as f64, |&zenith| zenith));
        for case in &reference.cases {
            for (w, &wavelength) in reference.wavelengths_nm.iter().enumerate() {
                let wavelength = Nanometers::new(wavelength);
                let mut air = Air::new(&case.conditions(), wavelength);
                air.ground = case.ground_albedo;
                let flat = Direct::new(&air, wavelength, zeniths, |zenith| zenith.cos().recip());
                reference.for_each(case, w, |source, view, expected| {
                    let error = flat.light(view, source) / expected - 1.0;
                    assert!(
                        error.abs() < 2.0e-3,
                        "{wavelength} {source} {view}: {error}"
                    );
                });
            }
        }
    }

    #[test]
    fn a_table_repeats_the_air_between_its_nodes() {
        let zeniths = from_fn(|i| 4.0 + 7.5 * i as f64);
        for (conditions, tolerance) in [
            (air(550.0, 0.0, 0.0), 5.0e-4),
            (air(744.0, 0.0273, 1.38), 3.0e-3),
            (air(1_013.25, 0.3, 1.2), 7.0e-3),
            (air(1_013.25, 1.0, 1.2), 9.0e-3),
        ] {
            let table = ScatteringTable::new(&conditions).unwrap();
            for (w, wavelength) in wavelengths().into_iter().enumerate() {
                let direct = Direct::new(
                    &Air::new(&conditions, wavelength),
                    wavelength,
                    zeniths,
                    airmass_at,
                );
                for source in zeniths.map(|zenith| place(90.0 - zenith, 0.0)) {
                    let table = table.lit_from(source);
                    for zenith in zeniths {
                        for view in [5.0, 50.0, 100.0, 180.0].map(|az| place(90.0 - zenith, az)) {
                            let error = table.toward(view)[w] / direct.light(view, source) - 1.0;
                            assert!(
                                error.abs() < tolerance,
                                "{wavelength} {source} {view}: {error}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn thin_air_scatters_light_once() {
        let conditions = air(1.0, 1.0e-3, 0.0);
        let source = place(50.0, 10.0);
        let light = ScatteringTable::new(&conditions).unwrap().lit_from(source);
        for view in [place(90.0, 0.0), place(50.0, 14.0), place(20.0, 160.0)] {
            let angle = view.angular_separation(&source);
            let airmass = airmass_at(zenith_of(view));
            for (light, wavelength) in light.toward(view).into_iter().zip(wavelengths()) {
                let [molecules, aerosol] =
                    conditions.vertical_depths(wavelength).map(|d| d.value());
                let dipole = 0.75 * (1.0 + angle.cos().powi(2));
                let aureole = AerosolPhase::bundled().lookup(angle, wavelength);
                let scattered = molecules * dipole + 0.97 * aerosol * aureole;
                let expected = airmass * scattered / (4.0 * PI);
                assert!(
                    (light / expected - 1.0).abs() < 1.0e-2,
                    "{wavelength} {view}: {light} {expected}"
                );
            }
        }
    }

    /// The limits that a site profile accepts.
    #[test]
    fn thick_air_has_finite_light() {
        for (aerosol, exponent) in [(10.0, 4.0), (10.0, -1.0), (3.0, 1.0)] {
            let table = ScatteringTable::new(&air(1_100.0, aerosol, exponent)).unwrap();
            for source in (1..=90).step_by(8) {
                let light = table.lit_from(place(f64::from(source), 0.0));
                for view in (1..=90).step_by(8) {
                    for azimuth in [0.0, 60.0, 120.0, 180.0] {
                        let light = light.toward(place(f64::from(view), azimuth));
                        assert!(light.iter().all(|light| light.is_finite() && *light > 0.0));
                    }
                }
            }
        }
    }

    #[test]
    fn the_zenith_has_no_azimuth() {
        let table = ScatteringTable::new(&air(744.0, 0.0273, 1.38)).unwrap();
        let light = |source, view| table.lit_from(source).toward(view)[3];
        let other = place(35.0, 70.0);
        // Only as far as the table is exact.
        for azimuth in (80..430).step_by(10) {
            let [zenith, turned] = [70.0, f64::from(azimuth)].map(|azimuth| place(90.0, azimuth));
            let errors = [
                light(other, turned) / light(other, zenith) - 1.0,
                light(turned, other) / light(zenith, other) - 1.0,
            ];
            assert!(errors.iter().all(|error| error.abs() < 3.0e-4));
        }
    }
}
