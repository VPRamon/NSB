// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! The night sky over one place at one instant, in any direction.

use super::metadata::{
    airglow_metadata, moonlight_metadata, starlight_band_metadata, starlight_metadata,
    twilight_metadata, zodiacal_metadata,
};
use super::target::{validate_observer, validate_target_direction, TargetDirection};
use super::types::{ComponentMask, NsbComponent, NsbResult, Observer};
use super::{NsbEvaluator, Orientation, Sight};
use crate::band::{validate_band, RestrictedBandComponent, RestrictedBandResult};
use crate::components::airglow::{
    temporal::is_airglow_night, Airglow, AirglowEvaluationOutcome, AirglowModel, AirglowMoment,
    AirglowZenithDomainDiagnostic, OxygenF107DomainDiagnostic,
};
use crate::components::moonlight::{Moon, MoonlightSky};
use crate::components::starlight::StarlightSky;
use crate::components::sun::SunPosition;
use crate::components::twilight::{self, TwilightSky};
use crate::error::Result;
use crate::site::air_column::AirColumn;
use crate::solar_activity::{resolve_at, ResolvedSolarActivity};
use crate::spectra::{BandLight, BAND};
use crate::time_range::{civil_time, validate_time};
use crate::units::angular::Degrees;
use crate::units::length::Nanometers;
use crate::units::radiometry::PhotonsPerSquareCentimeterNanosecondSteradian as BandPhotonRadiance;
use crate::NsbComponentMetadata;
use std::cell::LazyCell;
use std::fmt;
use std::sync::Arc;
use tempoch::{Time, JD, TT, UTC};

/// The night sky over one place at one instant, to look in many directions.
///
/// The position of the Sun and the Moon, the activity of the Sun and the state of the air
/// are the same for every direction. [`NsbEvaluator::sky`] finds them once. A map or a
/// camera then takes some microseconds per direction, instead of one complete
/// [`NsbEvaluator::evaluate`] with the same result. Threads can share a sky.
///
/// ```
/// use nsb::{ComponentMask, HorizontalTarget, NsbEvaluator, DEG};
///
/// let evaluator = NsbEvaluator::new()?;
/// let site = siderust::catalogs::observatories::EL_PARANAL.geodetic();
/// let time = tempoch::Time::<tempoch::UTC>::from_chrono("2023-09-15T05:00:00Z".parse()?);
/// let sky = evaluator.sky(site, time, ComponentMask::DEFAULT)?;
/// for azimuth in [0.0, 90.0, 180.0, 270.0] {
///     let direction = HorizontalTarget::new(40.0 * DEG, azimuth * DEG);
///     println!("{azimuth}°: {}", sky.radiance(direction)?);
/// }
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[cfg_attr(feature = "python", pyo3::pyclass(frozen, module = "nsb"))]
pub struct Sky {
    evaluator: NsbEvaluator,
    time: Time<UTC>,
    components: ComponentMask,
    orientation: Orientation,
    air: Arc<AirColumn>,
    zodiacal: Option<SunPosition>,
    starlight: Option<StarlightSky>,
    airglow: Option<AirglowSky>,
    moonlight: Option<MoonlightSky>,
    twilight: Option<TwilightSky>,
}

/// Airglow over one place at one instant.
struct AirglowSky {
    model: Airglow,
    now: AirglowMoment,
    solar: ResolvedSolarActivity,
}

impl fmt::Debug for Sky {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Sky")
            .field("observer", self.orientation.observer())
            .field("time", &self.time)
            .field("components", &self.components)
            .finish_non_exhaustive()
    }
}

impl NsbEvaluator {
    /// The selected components of the sky over a place at one instant.
    ///
    /// # Errors
    /// Fails when the observer is not finite, the time is beyond the UT1 predictions or a
    /// selected component has no data to work with. [`ComponentMask::TWILIGHT`] also needs
    /// the Sun low enough.
    pub fn sky(
        &self,
        observer: Observer,
        time: Time<UTC>,
        components: ComponentMask,
    ) -> Result<Sky> {
        validate_observer(observer)?;
        validate_time(time)?;
        let has = |component| components.contains(component);
        let jd = time.to::<TT>().to::<JD>();
        let orientation = Orientation::at(observer, jd);
        let air = self.air_column(observer)?;
        let sun = LazyCell::new(|| SunPosition::at(jd));
        let starlight = has(ComponentMask::STARLIGHT).then(|| self.starlight_over(&orientation));
        let airglow = has(ComponentMask::AIRGLOW).then(|| {
            let civil = civil_time(time)?;
            let solar = resolve_at(civil, self.config().solar_activity())?;
            Ok::<_, crate::NsbError>(AirglowSky {
                model: self.airglow_at(observer, &air),
                now: AirglowMoment {
                    civil,
                    solar_radio_flux: solar.value,
                    night: is_airglow_night(sun.seen_from(&orientation)),
                },
                solar,
            })
        });
        let moonlight = has(ComponentMask::MOON).then(|| {
            let moon = Moon::at(jd, &orientation, *sun);
            self.config().moonlight_model().sky(moon, air.conditions)
        });
        let twilight = has(ComponentMask::TWILIGHT).then(|| {
            let pressure = air.conditions.surface_pressure;
            TwilightSky::new(sun.seen_from(&orientation), pressure)
        });
        Ok(Sky {
            evaluator: self.clone(),
            time,
            components,
            zodiacal: has(ComponentMask::ZODIACAL).then(|| *sun),
            starlight: starlight.transpose()?,
            airglow: airglow.transpose()?,
            moonlight: moonlight.transpose()?,
            twilight: twilight.transpose()?,
            orientation,
            air,
        })
    }
}

impl Sky {
    /// Radiance of the selected components together over 300–650 nm.
    ///
    /// It is the sum that [`Self::evaluate`] gives, without the time that describing each
    /// component takes.
    ///
    /// # Errors
    /// As [`Self::evaluate`].
    pub fn radiance(&self, target: impl Into<TargetDirection>) -> Result<BandPhotonRadiance> {
        let sight = self.sight(target)?;
        let mut total = BandPhotonRadiance::new(0.0);
        if let Some(sun) = self.zodiacal {
            let light = self.evaluator.zodiacal().spectrum(sight, sun, &self.air)?;
            total += light.integrated();
        }
        if let Some(starlight) = &self.starlight {
            total += starlight.integrated(sight)?;
        }
        if let Some(AirglowSky { model, now, .. }) = &self.airglow {
            total += model.compute_band(*now, sight.direction.alt(), BAND)?;
        }
        if let Some(moonlight) = &self.moonlight {
            total += moonlight.light(sight.direction)?.integrated;
        }
        if let Some(twilight) = &self.twilight {
            total += twilight.between(sight.direction, BAND)?;
        }
        Ok(total)
    }

    /// The selected components toward a target, as [`NsbEvaluator::evaluate`] gives them.
    ///
    /// # Errors
    /// Fails when the target is not finite, or when a component has no value in that
    /// direction. Other directions of the same sky can still have one.
    pub fn evaluate(&self, target: impl Into<TargetDirection>) -> Result<NsbResult> {
        let sight = self.sight(target)?;
        let components = [
            self.zodiacal(sight)?,
            self.starlight(sight)?,
            self.airglow(sight)?,
            self.moonlight(sight)?,
            self.twilight(sight)?,
        ];
        Ok(NsbResult::of(components.into_iter().flatten().collect()))
    }

    fn zodiacal(&self, sight: Sight) -> Result<Option<NsbComponent>> {
        let Some(sun) = self.zodiacal else {
            return Ok(None);
        };
        let light = self.evaluator.zodiacal().spectrum(sight, sun, &self.air)?;
        let metadata = zodiacal_metadata(&self.evaluator);
        Ok(Some(NsbComponent::new("zodiacal", light.light(), metadata)))
    }

    fn starlight(&self, sight: Sight) -> Result<Option<NsbComponent>> {
        let Some(starlight) = &self.starlight else {
            return Ok(None);
        };
        let light = starlight.light(sight)?;
        let band = BandLight {
            integrated: light.integrated,
            b_flux_s10: light.b_flux_s10,
            v_flux_s10: light.v_flux_s10,
        };
        Ok(Some(NsbComponent {
            bv_diagnostics_available: light.s10_diagnostics_provided,
            relative_uncertainty: light.relative_uncertainty(),
            statistical_uncertainty: light.statistical_uncertainty,
            systematic_uncertainty: light.systematic_uncertainty,
            total_uncertainty: light.total_uncertainty,
            ..NsbComponent::new("starlight", band, starlight_metadata(&self.evaluator))
        }))
    }

    fn airglow(&self, sight: Sight) -> Result<Option<NsbComponent>> {
        let Some(AirglowSky { model, now, solar }) = &self.airglow else {
            return Ok(None);
        };
        let altitude = sight.direction.alt();
        let light = model.compute(*now, altitude)?;
        let band = BandLight {
            integrated: light.integrated,
            b_flux_s10: light.b_flux_s10,
            v_flux_s10: light.v_flux_s10,
        };
        let evaluated = Some((solar, now.outcome(altitude)));
        let mut metadata = airglow_metadata(&self.evaluator, self.observer(), evaluated);
        if self.evaluator.airglow_resolved().model == AirglowModel::ParanalPalaceOxygenV1 {
            let continuum = &self.evaluator.airglow_emission().continuum;
            let domain = OxygenF107DomainDiagnostic::from_resolved(solar, continuum);
            let provenance = metadata.provenance.to_mut();
            provenance.push_str("; ");
            provenance.push_str(&domain.provenance_fragment());
            metadata.oxygen_f107_domain = Some(domain);
        }
        record_zenith_domain(&mut metadata, now, altitude);
        Ok(Some(NsbComponent {
            relative_uncertainty: light.relative_uncertainty,
            ..NsbComponent::new("airglow", band, metadata)
        }))
    }

    fn moonlight(&self, sight: Sight) -> Result<Option<NsbComponent>> {
        let Some(moonlight) = &self.moonlight else {
            return Ok(None);
        };
        let light = moonlight.light(sight.direction)?;
        let metadata = moonlight_metadata(&self.evaluator, self.observer());
        Ok(Some(NsbComponent::new("moon", light, metadata)))
    }

    fn twilight(&self, sight: Sight) -> Result<Option<NsbComponent>> {
        let Some(twilight) = &self.twilight else {
            return Ok(None);
        };
        let light = twilight.light(sight.direction)?;
        let metadata = twilight_metadata(&self.evaluator, self.observer());
        Ok(Some(NsbComponent {
            relative_uncertainty: Some(twilight::RELATIVE_UNCERTAINTY),
            ..NsbComponent::new("twilight", light, metadata)
        }))
    }

    /// Radiance between two wavelengths, as [`NsbEvaluator::integrate_band`] gives it.
    ///
    /// # Errors
    /// As that method, for this direction.
    pub fn integrate_band(
        &self,
        target: impl Into<TargetDirection>,
        lower: Nanometers,
        upper: Nanometers,
    ) -> Result<BandPhotonRadiance> {
        let parts = self.between(self.sight(target)?, lower, upper)?;
        Ok(total(parts.into_iter().flatten()))
    }

    /// The components of [`Self::integrate_band`], as
    /// [`NsbEvaluator::integrate_band_components`] gives them.
    ///
    /// # Errors
    /// As that method, for this direction.
    pub fn integrate_band_components(
        &self,
        target: impl Into<TargetDirection>,
        lower: Nanometers,
        upper: Nanometers,
    ) -> Result<RestrictedBandResult> {
        let sight = self.sight(target)?;
        let [zodiacal, starlight, airglow, moonlight, twilight] =
            self.between(sight, lower, upper)?;
        let evaluator = &self.evaluator;
        let part = |name, integrated, metadata| RestrictedBandComponent {
            name,
            integrated,
            metadata,
            statistical_uncertainty: None,
            systematic_uncertainty: None,
        };
        let parts = [
            zodiacal.map(|light| part("zodiacal", light, zodiacal_metadata(evaluator))),
            starlight.map(|light| part("starlight", light, starlight_band_metadata(evaluator))),
            airglow.zip(self.airglow.as_ref()).map(|(light, sky)| {
                let altitude = sight.direction.alt();
                let evaluated = Some((&sky.solar, sky.now.outcome(altitude)));
                let mut metadata = airglow_metadata(evaluator, self.observer(), evaluated);
                record_zenith_domain(&mut metadata, &sky.now, altitude);
                part("airglow", light, metadata)
            }),
            moonlight.map(|light| {
                let metadata = moonlight_metadata(evaluator, self.observer());
                part("moon", light, metadata)
            }),
            twilight.map(|light| {
                let metadata = twilight_metadata(evaluator, self.observer());
                part("twilight", light, metadata)
            }),
        ];
        let components: Vec<_> = parts.into_iter().flatten().collect();
        Ok(RestrictedBandResult {
            lower,
            upper,
            integrated: total(components.iter().map(|part| part.integrated)),
            components,
        })
    }

    /// Zodiacal light, starlight, airglow, moonlight and twilight between two wavelengths.
    fn between(
        &self,
        sight: Sight,
        lower: Nanometers,
        upper: Nanometers,
    ) -> Result<[Option<BandPhotonRadiance>; 5]> {
        validate_band(lower, upper)?;
        let band = [lower, upper];
        let zodiacal = |sun| {
            let light = self.evaluator.zodiacal().spectrum(sight, sun, &self.air)?;
            Ok::<_, crate::NsbError>(light.between(band))
        };
        let starlight = |starlight: &StarlightSky| {
            self.evaluator.check_starlight_sub_bands()?;
            starlight.between(sight, band)
        };
        let airglow = |AirglowSky { model, now, .. }: &AirglowSky| {
            model.compute_band(*now, sight.direction.alt(), band)
        };
        let moonlight = |moonlight: &MoonlightSky| moonlight.between(sight.direction, band);
        let twilight = |twilight: &TwilightSky| twilight.between(sight.direction, band);
        Ok([
            self.zodiacal.map(zodiacal).transpose()?,
            self.starlight.as_ref().map(starlight).transpose()?,
            self.airglow.as_ref().map(airglow).transpose()?,
            self.moonlight.as_ref().map(moonlight).transpose()?,
            self.twilight.as_ref().map(twilight).transpose()?,
        ])
    }

    fn sight(&self, target: impl Into<TargetDirection>) -> Result<Sight> {
        let target = target.into();
        validate_target_direction(self.observer(), target)?;
        Ok(self.orientation.sight(target))
    }

    fn observer(&self) -> Observer {
        *self.orientation.observer()
    }
}

/// Say where an evaluated airglow direction lies against its scattering fit.
fn record_zenith_domain(
    metadata: &mut NsbComponentMetadata,
    now: &AirglowMoment,
    altitude: Degrees,
) {
    if now.outcome(altitude) != AirglowEvaluationOutcome::EVALUATED {
        return;
    }
    let domain = AirglowZenithDomainDiagnostic::at_altitude(altitude);
    let provenance = metadata.provenance.to_mut();
    provenance.push_str("; ");
    provenance.push_str(&domain.provenance_fragment());
    metadata.airglow_zenith_domain = Some(domain);
}

fn total(parts: impl Iterator<Item = BandPhotonRadiance>) -> BandPhotonRadiance {
    parts.fold(BandPhotonRadiance::new(0.0), |sum, part| sum + part)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::evaluator::types::test_support::without_starlight_product;
    use crate::{
        HorizontalTarget, MoonlightModel, NsbError, NsbModelConfig, PointQuery,
        StarlightExtinction, StarlightSpectrum, Target, ZodiacalExtinction, DEG,
    };
    use siderust::catalogs::observatories::EL_PARANAL;

    fn utc(text: &str) -> Time<UTC> {
        Time::<UTC>::from_chrono(text.parse().unwrap())
    }

    /// Text that compares every digit of a result and the message of an error.
    fn text<T: fmt::Debug, E: fmt::Debug>(result: std::result::Result<T, E>) -> String {
        format!("{result:?}")
    }

    #[test]
    fn a_sky_repeats_separate_evaluations_in_any_order() {
        fn shared_by_threads<T: Send + Sync>(_: &T) {}
        let generic = NsbModelConfig::generic_clear_sky;
        let configurations = [
            generic().with_starlight_spectrum(StarlightSpectrum::SolarShape),
            generic()
                .with_zodiacal_extinction(ZodiacalExtinction::DirectRayleighMie)
                .with_airglow_model(AirglowModel::ParanalPalaceV1)
                .with_moonlight_model(MoonlightModel::KrisciunasSchaefer1991),
            generic()
                .with_starlight_extinction(StarlightExtinction::None)
                .with_starlight_spectrum(StarlightSpectrum::SolarShape),
        ];
        let stars = [[10.0, -20.0], [90.0, -60.0]]
            .map(|[ra, dec]| TargetDirection::from(Target::new(ra * DEG, dec * DEG)));
        // The default airglow has no value for the last two.
        let pointings = [[60.0, 130.0], [20.0, 250.0], [-5.0, 10.0]]
            .map(|[altitude, azimuth]| HorizontalTarget::new(altitude * DEG, azimuth * DEG).into());
        let (site, time) = (EL_PARANAL.geodetic(), utc("2023-09-29T04:00:00Z"));
        let (lower, upper) = (Nanometers::new(401.5), Nanometers::new(480.0));
        for config in configurations {
            let evaluator = NsbEvaluator::with_config(config).unwrap();
            for components in [1, 2, 4, 8, 16, 31].map(ComponentMask::from_bits_truncate) {
                let sky = evaluator.sky(site, time, components).unwrap();
                shared_by_threads(&sky);
                assert!(format!("{sky:?}").starts_with("Sky {"));
                for target in pointings.into_iter().chain(stars) {
                    let query = PointQuery::new(site, time, target).with_components(components);
                    let alone = evaluator.evaluate(&query);
                    assert_eq!(text(sky.evaluate(target)), text(alone.as_ref()));
                    let total = alone.map(|result| result.integrated);
                    assert_eq!(text(sky.radiance(target)), text(total));

                    let alone = evaluator.integrate_band_components(&query, lower, upper);
                    let parts = sky.integrate_band_components(target, lower, upper);
                    assert_eq!(text(parts), text(alone.as_ref()));
                    let total = alone.map(|result| result.integrated);
                    assert_eq!(text(sky.integrate_band(target, lower, upper)), text(total));
                }
            }
        }
    }

    #[test]
    fn concurrent_airglow_skies_match_fresh_point_queries() {
        let evaluator = NsbEvaluator::with_config(
            NsbModelConfig::generic_clear_sky().with_airglow_model(AirglowModel::ParanalPalaceV1),
        )
        .unwrap();
        let paranal = EL_PARANAL.geodetic();
        let greenwich = Observer::new_raw(0.0 * DEG, 51.48 * DEG, siderust::qtty::Meters::new(0.0));
        let directions = [(35.0, 0.0), (50.0, 140.0), (70.0, 260.0)]
            .map(|(alt, az)| HorizontalTarget::new(alt * DEG, az * DEG));
        let [lower, upper] = [400.0, 450.0].map(Nanometers::new);
        let components = ComponentMask::AIRGLOW;

        // Sample both sides of the -10° solar-altitude cutoff at each site.
        // The same instant also has airglow at Paranal and daylight at Greenwich.
        let cases = [
            (paranal, "2023-03-20T09:45:00Z", true),
            (paranal, "2023-03-20T10:15:00Z", false),
            (greenwich, "2023-03-20T05:00:00Z", true),
            (greenwich, "2023-03-20T06:00:00Z", false),
            (greenwich, "2023-03-20T09:45:00Z", false),
        ]
        .map(|(observer, timestamp, airglow)| {
            let time = utc(timestamp);
            let expected = directions.map(|direction| {
                let query = PointQuery::new(observer, time, direction).with_components(components);
                let value = evaluator
                    .integrate_band(&query, lower, upper)
                    .unwrap()
                    .value();
                if airglow {
                    assert!(value > 0.0, "expected airglow at {observer:?}, {timestamp}");
                } else {
                    assert_eq!(value, 0.0, "expected zero at {observer:?}, {timestamp}");
                }
                value
            });
            (evaluator.sky(observer, time, components).unwrap(), expected)
        });

        const THREADS: usize = 4;
        let start = std::sync::Barrier::new(THREADS);
        std::thread::scope(|scope| {
            let cases = &cases;
            let start = &start;
            for offset in 0..THREADS {
                scope.spawn(move || {
                    start.wait();
                    for index in 0..2 * cases.len() {
                        let (sky, expected) = &cases[(index + offset) % cases.len()];
                        for (direction, expected) in directions.into_iter().zip(expected) {
                            let actual =
                                sky.integrate_band(direction, lower, upper).unwrap().value();
                            assert_eq!(actual, *expected, "{sky:?}, {direction:?}");
                        }
                    }
                });
            }
        });
    }

    #[test]
    fn a_sky_needs_a_place_a_date_and_data() {
        let (site, time) = (EL_PARANAL.geodetic(), utc("2023-09-29T04:00:00Z"));
        let evaluator = without_starlight_product(NsbModelConfig::generic_clear_sky());
        let evaluator = NsbEvaluator::with_config(evaluator).unwrap();
        let sky = |site, time, component| evaluator.sky(site, time, component).map(|_| ());
        let zodiacal = ComponentMask::ZODIACAL;
        assert!(sky(site, time, zodiacal).is_ok());
        let nowhere = Observer::new_raw(site.lon, f64::NAN * DEG, site.height);
        assert!(matches!(
            sky(nowhere, time, zodiacal),
            Err(NsbError::OutOfRange(_))
        ));
        let too_late = utc("2040-01-01T00:00:00Z");
        assert!(matches!(
            sky(site, too_late, zodiacal),
            Err(NsbError::OutOfRange(_))
        ));
        let starlight = sky(site, time, ComponentMask::STARLIGHT);
        assert!(matches!(starlight, Err(NsbError::Unsupported(_))));
    }
}
