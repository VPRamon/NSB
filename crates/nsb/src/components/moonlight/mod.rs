// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Scattered moonlight scientific-model selection and implementation.
//!
//! Public callers select a supported scientific model with [`MoonlightModel`]
//! through [`crate::NsbModelConfig`] and evaluate it through
//! [`crate::NsbEvaluator`]. The concrete Jones et al. (2013) spectral and
//! Krisciunas & Schaefer (1991) evaluators are implementation details.
//!
//! [`MoonlightModel::Jones2013Spectral`] is the deterministic default and
//! wavelength-resolved implementation. [`MoonlightModel::KrisciunasSchaefer1991`]
//! remains a deliberately supported published analytic V-band reference model.
//! Site/atmospheric assumptions are selected independently with
//! [`crate::SiteProfile`].

use crate::components::sun::SunPosition;
use crate::error::{NsbError, Result};
use crate::evaluator::{HorizontalTarget, Orientation};
use crate::site::AtmosphericConditions;
use crate::spectra::BandLight;
use crate::units::angular::{Degree, Degrees, Radian, Radians};
use crate::units::length::Nanometers;
use crate::units::radiometry::PhotonsPerSquareCentimeterNanosecondSteradian as BandPhotonRadiance;
use jones_2013_spectral::SpectralMoonlight;
use scattering::ScatteringTable;
use siderust::coordinates::cartesian;
use siderust::coordinates::centers::Geocentric;
use siderust::coordinates::frames::EclipticMeanJ2000;
use siderust::ephemeris::{Ephemeris, Vsop87Ephemeris};
use siderust::qtty::{AstronomicalUnits, IlluminationFractions, Kilometer, Kilometers};
use siderust::time::JulianDate;
use siderust::MoonPhaseGeometry;
use std::sync::Arc;

mod jones_2013_spectral;
mod krisciunas_schaefer1991;
mod scattering;

/// Supported scattered-moonlight scientific models.
#[cfg_attr(
    feature = "python",
    pyo3::pyclass(
        eq,
        frozen,
        rename_all = "SCREAMING_SNAKE_CASE",
        module = "nsb",
        from_py_object
    )
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum MoonlightModel {
    /// Published analytic V-band reference model.
    KrisciunasSchaefer1991,
    /// Wavelength-resolved Jones et al. (2013) model.
    Jones2013Spectral,
}

impl MoonlightModel {
    /// Stable machine-readable scientific model identity.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::KrisciunasSchaefer1991 => "krisciunas-schaefer-1991",
            Self::Jones2013Spectral => "jones-2013-spectral",
        }
    }

    /// Moonlight over a place. A Moon below the horizon needs nothing else.
    pub(crate) fn sky(self, moon: Moon, conditions: AtmosphericConditions) -> Result<MoonlightSky> {
        if moon.is_up()? {
            return self.in_air(conditions)?.sky(moon);
        }
        Ok(MoonlightSky::Dark)
    }

    /// The model in the air of a place. Only the spectral one depends on it.
    pub(crate) fn in_air(self, conditions: AtmosphericConditions) -> Result<Moonlight> {
        Ok(match self {
            Self::KrisciunasSchaefer1991 => Moonlight::KrisciunasSchaefer1991,
            Self::Jones2013Spectral => {
                Moonlight::Jones2013Spectral(ScatteringTable::shared(conditions)?)
            }
        })
    }
}

/// Geocentric position of the Moon in the mean ecliptic of J2000.0.
pub(crate) type MoonPosition = cartesian::Position<Geocentric, EclipticMeanJ2000, Kilometer>;

/// The Moon as an observer sees it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Moon {
    direction: HorizontalTarget,
    phase: MoonPhaseGeometry,
    distance: Kilometers,
}

impl Moon {
    pub(crate) fn at(jd: JulianDate, observer: &Orientation, sun: SunPosition) -> Self {
        Self::from_positions(observer, Vsop87Ephemeris::moon_geocentric(jd), sun)
    }

    /// The Moon when both bodies are at these positions.
    pub(crate) fn from_positions(
        observer: &Orientation,
        moon: MoonPosition,
        sun: SunPosition,
    ) -> Self {
        let seen = observer.position_of(moon);
        Self {
            direction: seen.direction(),
            phase: phase_from_positions(&moon, sun),
            distance: seen.distance,
        }
    }

    /// Whether it is above the horizon. A place that is not finite is an error.
    pub(crate) fn is_up(&self) -> Result<bool> {
        let finite = self.direction.alt().is_finite()
            && self.direction.az().is_finite()
            && self.phase.phase_angle.is_finite()
            && self.distance.is_finite();
        if finite && self.distance > Kilometers::new(0.0) {
            return Ok(self.direction.alt() > Degrees::new(0.0));
        }
        Err(NsbError::OutOfRange("invalid Moonlight geometry".into()))
    }
}

/// A moonlight model in the air of a place.
#[derive(Debug, Clone)]
pub(crate) enum Moonlight {
    KrisciunasSchaefer1991,
    Jones2013Spectral(Arc<ScatteringTable>),
}

impl Moonlight {
    pub(crate) fn sky(&self, moon: Moon) -> Result<MoonlightSky> {
        Ok(if !moon.is_up()? {
            MoonlightSky::Dark
        } else {
            match self {
                Self::KrisciunasSchaefer1991 => MoonlightSky::KrisciunasSchaefer1991(moon),
                Self::Jones2013Spectral(table) => {
                    MoonlightSky::Jones2013Spectral(Box::new(SpectralMoonlight::new(table, &moon)))
                }
            }
        })
    }
}

/// Moonlight over a place at one instant.
#[derive(Debug)]
pub(crate) enum MoonlightSky {
    /// The Moon is below the horizon.
    Dark,
    KrisciunasSchaefer1991(Moon),
    Jones2013Spectral(Box<SpectralMoonlight>),
}

impl MoonlightSky {
    /// Moonlight toward a direction.
    pub(crate) fn light(&self, direction: HorizontalTarget) -> Result<BandLight> {
        match self {
            _ if direction.alt() <= Degrees::new(0.0) => Ok(BandLight::NONE),
            Self::Dark => Ok(BandLight::NONE),
            Self::KrisciunasSchaefer1991(moon) => {
                let zenith = |place: HorizontalTarget| Degrees::new(90.0) - place.alt();
                krisciunas_schaefer1991::v_band_moonlight(
                    moon.phase.phase_angle,
                    direction.angular_separation(&moon.direction),
                    zenith(moon.direction),
                    zenith(direction),
                )
            }
            Self::Jones2013Spectral(moonlight) => moonlight.light(direction),
        }
    }

    /// Moonlight between two wavelengths.
    pub(crate) fn between(
        &self,
        direction: HorizontalTarget,
        band: [Nanometers; 2],
    ) -> Result<BandPhotonRadiance> {
        if let Self::Jones2013Spectral(moonlight) = self {
            if direction.alt() > Degrees::new(0.0) {
                return moonlight.between(direction, band);
            }
        }
        // Without light there is nothing to divide among wavelengths.
        let whole = self.light(direction)?.integrated;
        if whole.value() == 0.0 {
            return Ok(whole);
        }
        Err(NsbError::Unsupported(
            "the Krisciunas & Schaefer moonlight model has no spectrum for a sub-band; use Jones2013Spectral".into(),
        ))
    }
}

/// Geocentric J2000 Sun–Moon–Earth triangle, matching Siderust 0.14
/// `moon_phase_geocentric`. Its public API cannot accept the Moon position
/// already computed for topocentric geometry, nor the Sun shared with the other
/// components. The Vincenty separation, law of cosines, eastward elongation and
/// waxing convention follow that pinned implementation.
fn phase_from_positions(moon: &MoonPosition, sun: SunPosition) -> MoonPhaseGeometry {
    let moon_spherical = moon.to_spherical();
    let moon_lon = moon_spherical.azimuth.to::<Radian>();
    let moon_lat = moon_spherical.polar.to::<Radian>();
    let sun_distance_au = sun.distance.value();

    let delta_lon = (moon_lon - sun.longitude).value();
    let (sin_moon_lat, cos_moon_lat) = moon_lat.sin_cos();
    let (sin_delta_lon, cos_delta_lon) = delta_lon.sin_cos();
    let cross = (sin_moon_lat * sin_moon_lat
        + cos_moon_lat * cos_moon_lat * sin_delta_lon * sin_delta_lon)
        .sqrt();
    let dot = cos_moon_lat * cos_delta_lon;
    let elongation_angle = cross.atan2(dot);
    let signed_elongation = delta_lon.rem_euclid(std::f64::consts::TAU);

    // Same division as the upstream triangle kernel, with Qtty providing
    // the exact AU scale rather than copying a physical conversion factor.
    let moon_distance_au = moon_spherical.distance / AstronomicalUnits::new(1.0).to::<Kilometer>();
    let sun_moon_distance = (sun_distance_au * sun_distance_au
        + moon_distance_au * moon_distance_au
        - 2.0 * sun_distance_au * moon_distance_au * elongation_angle.cos())
    .max(0.0)
    .sqrt();
    let phase_angle = if sun_moon_distance < 1.0e-15 {
        0.0
    } else {
        ((sun_moon_distance * sun_moon_distance + moon_distance_au * moon_distance_au
            - sun_distance_au * sun_distance_au)
            / (2.0 * sun_moon_distance * moon_distance_au))
            .clamp(-1.0, 1.0)
            .acos()
    };

    MoonPhaseGeometry {
        phase_angle: Radians::new(phase_angle),
        illuminated_fraction: IlluminationFractions::new(0.5 * (1.0 + phase_angle.cos())),
        elongation: Radians::new(signed_elongation),
        waxing: signed_elongation > 0.0 && signed_elongation < std::f64::consts::PI,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::site::{AtmosphericConditions, SiteProfileConfig};
    use siderust::coordinates::centers::Geodetic;
    use siderust::coordinates::frames::{EquatorialMeanJ2000, ECEF};
    use siderust::coordinates::spherical::Direction as SphericalDirection;
    use tempoch::{Time, JD, TT, UTC};

    fn seen_from(
        location: Geodetic<ECEF>,
        jd: JulianDate,
        target: SphericalDirection<EquatorialMeanJ2000>,
    ) -> HorizontalTarget {
        Orientation::at(location, jd).sight(target.into()).direction
    }

    fn moon_at(time: Time<UTC>, observer: Geodetic<ECEF>) -> Moon {
        let jd = time.to::<TT>().to::<JD>();
        Moon::at(jd, &Orientation::at(observer, jd), SunPosition::at(jd))
    }

    #[test]
    fn non_finite_lunar_states_are_errors_for_both_models() {
        let time = Time::<UTC>::from_chrono("2026-01-14T01:00:00Z".parse().unwrap());
        let observer = siderust::catalogs::observatories::EL_PARANAL.geodetic();
        let conditions = AtmosphericConditions::generic_clear_sky(observer);
        for model in [
            MoonlightModel::Jones2013Spectral,
            MoonlightModel::KrisciunasSchaefer1991,
        ] {
            for field in 0..4 {
                let mut moon = moon_at(time, observer);
                let (altitude, azimuth) = (moon.direction.alt(), moon.direction.az());
                let nan = Degrees::new(f64::NAN);
                match field {
                    0 => moon.phase.phase_angle = Radians::new(f64::NAN),
                    1 => moon.distance = Kilometers::new(f64::INFINITY),
                    2 => moon.direction = HorizontalTarget::new_unchecked(nan, azimuth),
                    _ => moon.direction = HorizontalTarget::new_unchecked(altitude, nan),
                }
                for sky in [
                    model.sky(moon, conditions),
                    model.in_air(conditions).unwrap().sky(moon),
                ] {
                    assert!(
                        matches!(sky, Err(NsbError::OutOfRange(_))),
                        "{model:?} field {field}"
                    );
                }
            }
        }
    }

    #[test]
    fn there_is_no_moonlight_below_the_horizon() {
        let observer = siderust::catalogs::observatories::EL_PARANAL.geodetic();
        let time = Time::<UTC>::from_chrono("2026-01-14T01:00:00Z".parse().unwrap());
        let place =
            |altitude: f64| HorizontalTarget::new(Degrees::new(altitude), Degrees::new(50.0));
        let band = [400.0, 500.0].map(Nanometers::new);
        let conditions = AtmosphericConditions::generic_clear_sky(observer);
        for model in [
            MoonlightModel::Jones2013Spectral,
            MoonlightModel::KrisciunasSchaefer1991,
        ] {
            let light = |moon_altitude: f64, altitude: f64| {
                let moon = Moon {
                    direction: place(moon_altitude),
                    ..moon_at(time, observer)
                };
                let sky = model.in_air(conditions).unwrap().sky(moon).unwrap();
                let light = sky.light(place(altitude)).unwrap();
                if light.integrated.value() == 0.0 {
                    assert_eq!(light.v_flux_s10.value(), 0.0);
                    assert_eq!(sky.between(place(altitude), band).unwrap().value(), 0.0);
                }
                light.integrated.value()
            };
            for (moon, target) in [(-1.0, 40.0), (0.0, 40.0), (30.0, 0.0), (30.0, -5.0)] {
                assert_eq!(light(moon, target), 0.0, "{model:?} {moon} {target}");
            }
            assert!(light(0.1, 40.0) > 0.0);
            assert!(light(30.0, 0.1) > 0.0);
        }
    }

    #[test]
    fn reused_geocentric_phase_matches_upstream_through_a_full_lunation() {
        let start = Time::<UTC>::from_chrono("2026-01-01T00:00:00Z".parse().unwrap());
        let mut phase_range = (f64::INFINITY, f64::NEG_INFINITY);
        let mut waxing = [false; 2];
        for hour in 0..=31 * 24 {
            let jd = (start
                + siderust::qtty::Hours::new(hour as f64).to::<siderust::qtty::unit::Second>())
            .to::<TT>()
            .to::<JD>();
            let position = Vsop87Ephemeris::moon_geocentric(jd);
            let actual = phase_from_positions(&position, SunPosition::at(jd));
            let expected = siderust::moon_phase_geocentric::<Vsop87Ephemeris>(jd);
            assert!((actual.phase_angle - expected.phase_angle).abs() < Radians::new(1e-12));
            assert!(
                (actual.illuminated_fraction - expected.illuminated_fraction)
                    .value()
                    .abs()
                    < 1e-12
            );
            assert_eq!(actual.elongation, expected.elongation);
            assert_eq!(actual.waxing, expected.waxing);
            phase_range.0 = phase_range.0.min(actual.phase_angle.value());
            phase_range.1 = phase_range.1.max(actual.phase_angle.value());
            waxing[usize::from(actual.waxing)] = true;
        }
        assert!(phase_range.0 < 0.1 && phase_range.1 > 3.0);
        assert_eq!(waxing, [true, true]);
    }

    use siderust::astro::apparent::CorrectionPolicy;
    use siderust::event::horizontal::star_horizontal_with_policy;
    use siderust::event::lunar::meeus_ch47::moon_position_meeus_ch47;
    use siderust::qtty::Hectopascals;

    fn approximate_moon(time: Time<UTC>, location: Geodetic<ECEF>) -> Moon {
        let jd = time.to::<TT>().to::<JD>();
        let moon = moon_position_meeus_ch47(jd);
        let moon_geocentric = star_horizontal_with_policy(
            moon.ra.to::<Degree>(),
            moon.dec.to::<Degree>(),
            &location,
            jd,
            CorrectionPolicy::GEOMETRIC,
        );
        let horizontal_parallax = (6_378.137 / moon.dist.value()).clamp(-1.0, 1.0).asin();
        let moon_altitude = Radians::new(
            moon_geocentric.alt().to::<Radian>().value()
                - horizontal_parallax * moon_geocentric.alt().cos(),
        );

        let days = jd.raw().value() - 2_451_545.0;
        let mean_longitude = (280.466_46 + 0.985_647_36 * days).to_radians();
        let mean_anomaly = (357.529_11 + 0.985_600_28 * days).to_radians();
        let sun_longitude = mean_longitude
            + 1.914_602_f64.to_radians() * mean_anomaly.sin()
            + 0.019_993_f64.to_radians() * (2.0 * mean_anomaly).sin()
            + 0.000_289_f64.to_radians() * (3.0 * mean_anomaly).sin();
        let delta_longitude =
            (moon.ecl_lon.value() - sun_longitude).rem_euclid(std::f64::consts::TAU);
        let elongation = (moon.ecl_lat.cos() * delta_longitude.cos())
            .clamp(-1.0, 1.0)
            .acos();
        let moon_distance_au = moon.dist.value() / 149_597_870.7;
        let sun_moon_distance = (1.0 + moon_distance_au * moon_distance_au
            - 2.0 * moon_distance_au * elongation.cos())
        .sqrt();
        let phase_angle =
            ((sun_moon_distance * sun_moon_distance + moon_distance_au * moon_distance_au - 1.0)
                / (2.0 * sun_moon_distance * moon_distance_au))
                .clamp(-1.0, 1.0)
                .acos();
        Moon {
            direction: HorizontalTarget::new(moon_altitude.to::<Degree>(), moon_geocentric.az()),
            phase: MoonPhaseGeometry {
                phase_angle: Radians::new(phase_angle),
                illuminated_fraction: IlluminationFractions::new(0.5 * (1.0 + phase_angle.cos())),
                elongation: Radians::new(delta_longitude),
                waxing: delta_longitude < std::f64::consts::PI,
            },
            distance: moon.dist - Kilometers::new(6_378.137 * moon_altitude.sin()),
        }
    }
    use chrono::{Duration, TimeZone, Utc};
    use siderust::event::lunar::phase::moon_phase_geocentric;
    use siderust::qtty::{Degrees as SiderustDegrees, Meters};

    fn cta_n() -> Geodetic<ECEF> {
        Geodetic::new_raw(
            SiderustDegrees::new(-17.892),
            SiderustDegrees::new(28.762),
            Meters::new(2_200.0),
        )
    }

    struct CtaNorth;
    impl crate::site::SiteProfileTag for CtaNorth {
        const NAME: &'static str = "ctao-north-planning";
    }

    struct CtaSouth;
    impl crate::site::SiteProfileTag for CtaSouth {
        const NAME: &'static str = "ctao-south-planning";
    }

    fn ctao_north_planning() -> SiteProfileConfig {
        crate::site::SiteProfile::<CtaNorth>::planning(
            Kilometers::new(2.2),
            AtmosphericConditions::clear_sky_with_pressure(Hectopascals::new(770.0)).unwrap(),
            "CTAO-North planning preset (test helper)",
        )
        .unwrap()
        .erase()
    }

    fn ctao_south_planning() -> SiteProfileConfig {
        crate::site::SiteProfile::<CtaSouth>::planning(
            Kilometers::new(2.1),
            AtmosphericConditions::paranal_average(),
            "CTAO-South planning preset (test helper)",
        )
        .unwrap()
        .erase()
    }

    #[test]
    fn cta_n_moonlight_profile_changes_atmospheric_conditions() {
        let location = cta_n();
        let generic = AtmosphericConditions::generic_clear_sky(location);
        let profile = ctao_north_planning().resolve(location);

        assert_ne!(
            generic.surface_pressure,
            profile.atmosphere.surface_pressure
        );
        assert_eq!(profile.atmosphere.surface_pressure.value(), 770.0);
    }

    #[test]
    fn jones_site_profiles_preserve_atmospheric_dispatch_behavior() {
        let location = Geodetic::new_raw(
            SiderustDegrees::new(-70.4044),
            SiderustDegrees::new(-24.6275),
            Meters::new(2_635.0),
        );
        let target = SphericalDirection::<EquatorialMeanJ2000>::new(
            SiderustDegrees::new(270.0),
            SiderustDegrees::new(-30.0),
        );
        let time = Time::<UTC>::from_chrono(
            chrono::DateTime::parse_from_rfc3339("2023-09-29T03:00:00Z")
                .unwrap()
                .with_timezone(&chrono::Utc),
        );

        let moon = moon_at(time, location);
        let direction = seen_from(location, time.to::<TT>().to::<JD>(), target);

        let light = |conditions| {
            let sky = MoonlightModel::Jones2013Spectral.sky(moon, conditions);
            sky.unwrap().light(direction).unwrap()
        };
        let generic = crate::site::SiteProfile::<crate::GenericClearSky>::generic_clear_sky();
        let paranal = light(AtmosphericConditions::paranal_average());
        let cta_s = light(ctao_south_planning().atmosphere_at(location));
        let cta_n = light(ctao_north_planning().atmosphere_at(location));
        let generic = light(generic.erase().atmosphere_at(location));

        for output in [&paranal, &cta_s, &cta_n, &generic] {
            assert!(output.integrated.value().is_finite());
            assert!(output.b_flux_s10.value().is_finite());
            assert!(output.v_flux_s10.value().is_finite());
            assert!(output.integrated.value() >= 0.0);
        }
        assert_eq!(
            paranal.integrated.value().to_bits(),
            cta_s.integrated.value().to_bits(),
            "CTA-S currently aliases the explicit Paranal-like atmosphere"
        );
        assert_ne!(
            cta_n.integrated.value(),
            cta_s.integrated.value(),
            "CTA-N planning atmosphere must change scattered moonlight vs CTA-S/Paranal"
        );
    }

    /// A lunar series with a precision of 0.3°, a simple parallax and the low-precision Sun
    /// of the Astronomical Almanac share no code with the geometry of the model.
    #[test]
    fn the_moon_agrees_with_a_low_precision_almanac() {
        let south = siderust::catalogs::observatories::EL_PARANAL.geodetic();
        let epoch = Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).single().unwrap();
        for day in (0..365).step_by(7) {
            let time = Time::<UTC>::from_chrono(epoch + Duration::days(day));
            let jd = time.to::<TT>().to::<JD>();
            for location in [cta_n(), south] {
                let exact = moon_at(time, location);
                let rough = approximate_moon(time, location);
                let error = rough.direction.angular_separation(&exact.direction);
                assert!(error < Degrees::new(0.35), "{time}: direction {error}");
                let error = (rough.phase.phase_angle - exact.phase.phase_angle).abs();
                let error = error.to::<Degree>();
                assert!(error < Degrees::new(0.3), "{time}: phase {error}");
                let error = (rough.distance - exact.distance).abs();
                assert!(error < Kilometers::new(800.0), "{time}: distance {error}");
                let upstream = moon_phase_geocentric::<Vsop87Ephemeris>(jd);
                let error = (exact.phase.phase_angle - upstream.phase_angle).abs();
                assert!(error < Radians::new(1.0e-12), "{time}: {error}");
            }
        }
    }
}
