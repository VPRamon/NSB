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
use crate::error::Result;
use crate::evaluator::{horizontal_position, HorizontalTarget};
use crate::site::{AtmosphericConditions, SiteProfileConfig};
use crate::spectra::solar;
use crate::units::angular::{Degree, Degrees, Radian, Radians};
use crate::units::radiometry::{
    self, spectral_radiance_to_photon_radiance_ns_nm, PhotonsPerSquareCentimeterNanosecondSteradian,
};
use crate::units::MagnitudesPerAirmass;
use crate::NSB_S10_ZP;
use scattering::ScatterGrid;
use siderust::atmosphere::{
    airmass, mie_optical_depth, rayleigh_phase, AtmosphereProfile,
    KrisciunasSchaefer1991 as KrisciunasSchaeferAirmass,
};
use siderust::coordinates::cartesian;
use siderust::coordinates::centers::{Geocentric, Geodetic};
use siderust::coordinates::frames::{EclipticMeanJ2000, ECEF};
use siderust::ephemeris::{Ephemeris, Vsop87Ephemeris};
use siderust::qtty::{AstronomicalUnits, IlluminationFractions, Kilometer, Kilometers, Nanometers};
use siderust::time::JulianDate;
use siderust::{reflected_lunar_spectral_irradiance_jones2013, MoonPhaseGeometry};
use std::sync::OnceLock;

mod jones_2013_spectral;
mod krisciunas_schaefer1991;
mod scattering;

pub(crate) use jones_2013_spectral::{
    bundled_solar_spectrum, mie_grid as mie_phase_grid, Jones2013Spectral,
};
pub(crate) use krisciunas_schaefer1991::KrisciunasSchaefer1991;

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
}

impl Jones2013Spectral {
    pub(crate) fn for_site_profile(
        location: Geodetic<ECEF>,
        site_profile: &SiteProfileConfig,
    ) -> Self {
        Self::new(location, site_profile.atmosphere_at(location))
    }
}

const DEFAULT_K_EXT: MagnitudesPerAirmass = MagnitudesPerAirmass::new(0.172);

const S10_V_TO_INTEGRATED_PH: PhotonsPerSquareCentimeterNanosecondSteradian =
    PhotonsPerSquareCentimeterNanosecondSteradian::new(1.242e-3);
const WL_LOW: Nanometers = Nanometers::new(300.0);
const WL_HIGH: Nanometers = Nanometers::new(650.0);
const B_FILTER: Nanometers = Nanometers::new(445.0);
const V_FILTER: Nanometers = Nanometers::new(551.0);

/// Empirical aerosol-scattering weight applied to the Jones 2013 Mie phase term.
///
/// The coefficient is defined against a Mie table whose integral is 4π,
/// whereas the Rayleigh helper integrates to one. Written with a unit-integral
/// Mie phase function, the equivalent empirical weight is 4π * 0.05 ≈ 0.6283.
/// Normalizing the phase table must preserve that product, not retune it.
/// This is not a physical constant. It is a calibration knob that compensates
/// for the bundled Mie phase grid and the simplified single-scattering path used
/// by this implementation. Site-calibrated profiles should be validated against
/// reference spectra before changing this factor.
const JONES_MIE_WEIGHT: f64 = 0.05;

#[derive(Debug, Clone, Copy)]
struct MoonlightGeometry {
    /// Moon-source angular separation.
    separation: Degrees,
    /// Moon zenith distance.
    moon_zenith: Degrees,
    /// Geocentric lunar phase geometry from siderust.
    phase: MoonPhaseGeometry,
    /// Source zenith distance.
    source_zenith: Degrees,
    /// Topocentric Moon distance.
    moon_distance: Kilometers,
}

impl MoonlightGeometry {
    fn validate(&self) -> Result<()> {
        if !self.separation.is_finite()
            || !self.moon_zenith.is_finite()
            || !self.source_zenith.is_finite()
            || !self.phase.phase_angle.is_finite()
            || !self.moon_distance.is_finite()
            || self.moon_distance <= Kilometers::new(0.0)
        {
            return Err(crate::NsbError::OutOfRange(
                "invalid Moonlight geometry".into(),
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub(crate) struct MoonOutputs {
    pub(crate) integrated: radiometry::PhotonsPerSquareCentimeterNanosecondSteradian,
    pub(crate) b_flux_s10: radiometry::S10s,
    pub(crate) v_flux_s10: radiometry::S10s,
}

/// Geocentric position of the Moon in the mean ecliptic of J2000.0.
pub(crate) type MoonPosition = cartesian::Position<Geocentric, EclipticMeanJ2000, Kilometer>;

#[derive(Debug, Clone, Copy)]
pub(crate) struct MoonlightSky {
    direction: HorizontalTarget,
    moon_zenith: Degrees,
    phase: MoonPhaseGeometry,
    distance: Kilometers,
}
impl MoonlightSky {
    pub(crate) fn at(jd: JulianDate, location: Geodetic<ECEF>, sun: SunPosition) -> Self {
        Self::from_positions(jd, location, Vsop87Ephemeris::moon_geocentric(jd), sun)
    }

    /// The Moon seen from a site when both bodies are at these positions.
    pub(crate) fn from_positions(
        jd: JulianDate,
        location: Geodetic<ECEF>,
        moon: MoonPosition,
        sun: SunPosition,
    ) -> Self {
        let seen = horizontal_position(moon, &location, jd);
        let direction = seen.direction();
        Self {
            direction,
            moon_zenith: Degrees::new(90.0) - direction.alt(),
            phase: phase_from_positions(&moon, sun),
            distance: seen.distance,
        }
    }

    /// A line of sight relative to the Moon.
    fn geometry(&self, source: HorizontalTarget) -> MoonlightGeometry {
        MoonlightGeometry {
            source_zenith: Degrees::new(90.0) - source.alt(),
            moon_zenith: self.moon_zenith,
            separation: source.angular_separation(&self.direction),
            phase: self.phase,
            moon_distance: self.distance,
        }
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

fn zero_outputs() -> MoonOutputs {
    MoonOutputs {
        integrated: radiometry::PhotonsPerSquareCentimeterNanosecondSteradian::new(0.0),
        b_flux_s10: radiometry::S10s::new(0.0),
        v_flux_s10: radiometry::S10s::new(0.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::evaluator::Orientation;
    use siderust::coordinates::frames::EquatorialMeanJ2000;
    use siderust::coordinates::spherical::Direction as SphericalDirection;
    use tempoch::{Time, JD, TT, UTC};

    fn seen_from(
        location: Geodetic<ECEF>,
        jd: JulianDate,
        target: SphericalDirection<EquatorialMeanJ2000>,
    ) -> HorizontalTarget {
        Orientation::at(location, jd).sight(target.into()).direction
    }

    fn sky_at(time: Time<UTC>, observer: Geodetic<ECEF>) -> MoonlightSky {
        let jd = time.to::<TT>().to::<JD>();
        MoonlightSky::at(jd, observer, SunPosition::at(jd))
    }

    #[test]
    fn non_finite_lunar_states_are_errors_for_both_models() {
        let time = Time::<UTC>::from_chrono("2026-01-14T01:00:00Z".parse().unwrap());
        let observer = siderust::catalogs::observatories::EL_PARANAL.geodetic();
        let target = crate::Target::new(Degrees::new(83.6331), Degrees::new(22.0145));
        let direction = seen_from(observer, time.to::<TT>().to::<JD>(), target);
        for model in [
            MoonlightModel::Jones2013Spectral,
            MoonlightModel::KrisciunasSchaefer1991,
        ] {
            let evaluator = crate::NsbEvaluator::with_config(
                crate::NsbModelConfig::generic_clear_sky().with_moonlight_model(model),
            )
            .unwrap();
            for field in 0..3 {
                let mut sky = sky_at(time, observer);
                match field {
                    0 => sky.phase.phase_angle = Radians::new(f64::NAN),
                    1 => sky.distance = Kilometers::new(f64::INFINITY),
                    _ => sky.moon_zenith = Degrees::new(f64::NAN),
                }
                assert!(
                    matches!(
                        evaluator.evaluate_moonlight(observer, direction, &sky),
                        Err(crate::NsbError::OutOfRange(_))
                    ),
                    "{model:?} field {field}"
                );
            }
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

    fn lunar_geometry(
        time: Time<UTC>,
        location: Geodetic<ECEF>,
        target: SphericalDirection<EquatorialMeanJ2000>,
    ) -> MoonlightGeometry {
        let jd = time.to::<TT>().to::<JD>();
        let moon_geo_ecliptic = Vsop87Ephemeris::moon_geocentric(jd);
        lunar_geometry_from_position(jd, location, target, moon_geo_ecliptic)
    }

    fn lunar_geometry_from_position(
        jd: JulianDate,
        location: Geodetic<ECEF>,
        target: SphericalDirection<EquatorialMeanJ2000>,
        moon_geo_ecliptic: cartesian::Position<Geocentric, EclipticMeanJ2000, Kilometer>,
    ) -> MoonlightGeometry {
        MoonlightSky::from_positions(jd, location, moon_geo_ecliptic, SunPosition::at(jd))
            .geometry(seen_from(location, jd, target))
    }

    use siderust::astro::apparent::CorrectionPolicy;
    use siderust::event::horizontal::star_horizontal_with_policy;
    use siderust::event::lunar::meeus_ch47::moon_position_meeus_ch47;
    use siderust::qtty::Hectopascals;

    fn approximate_lunar_geometry(
        time: Time<UTC>,
        location: Geodetic<ECEF>,
        target: SphericalDirection<EquatorialMeanJ2000>,
    ) -> MoonlightGeometry {
        let jd = time.to::<TT>().to::<JD>();
        let moon = moon_position_meeus_ch47(jd);
        let source = seen_from(location, jd, target);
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
        let source_altitude = source.alt().to::<Radian>();
        let delta_azimuth =
            (source.az().to::<Radian>() - moon_geocentric.az().to::<Radian>()).value();
        let separation = Degrees::new(
            (source_altitude.sin() * moon_altitude.sin()
                + source_altitude.cos() * moon_altitude.cos() * delta_azimuth.cos())
            .clamp(-1.0, 1.0)
            .acos()
            .to_degrees(),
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
        MoonlightGeometry {
            separation,
            moon_zenith: Degrees::new(90.0 - moon_altitude.to::<Degree>().value()),
            phase: MoonPhaseGeometry {
                phase_angle: Radians::new(phase_angle),
                illuminated_fraction: IlluminationFractions::new(0.5 * (1.0 + phase_angle.cos())),
                elongation: Radians::new(delta_longitude),
                waxing: delta_longitude < std::f64::consts::PI,
            },
            source_zenith: Degrees::new(90.0) - source.alt(),
            moon_distance: moon.dist,
        }
    }
    use chrono::{Duration, TimeZone, Utc};
    use siderust::bodies::Moon;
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

        let sky = sky_at(time, location);
        let direction = seen_from(location, time.to::<TT>().to::<JD>(), target);

        let paranal = Jones2013Spectral::new(location, AtmosphericConditions::paranal_average())
            .compute(direction, &sky)
            .unwrap();
        let cta_s = Jones2013Spectral::for_site_profile(location, &ctao_south_planning())
            .compute(direction, &sky)
            .unwrap();
        let cta_n = Jones2013Spectral::for_site_profile(location, &ctao_north_planning())
            .compute(direction, &sky)
            .unwrap();
        let generic = Jones2013Spectral::for_site_profile(
            location,
            &crate::site::SiteProfile::<crate::GenericClearSky>::generic_clear_sky().erase(),
        )
        .compute(direction, &sky)
        .unwrap();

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

    #[test]
    fn reduced_lunar_geometry_is_bounded_and_exact_path_matches_siderust() {
        let locations = [
            cta_n(),
            Geodetic::new_raw(
                SiderustDegrees::new(-70.3147),
                SiderustDegrees::new(-24.6834),
                Meters::new(2_147.0),
            ),
        ];
        let targets = [
            SphericalDirection::<EquatorialMeanJ2000>::new(
                SiderustDegrees::new(83.6331),
                SiderustDegrees::new(22.0145),
            ),
            SphericalDirection::<EquatorialMeanJ2000>::new(
                SiderustDegrees::new(266.41683),
                SiderustDegrees::new(-29.00781),
            ),
        ];
        let epoch = Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).single().unwrap();
        let mut max_moon_zenith_error: f64 = 0.0;
        let mut max_separation_error: f64 = 0.0;
        let mut max_phase_error: f64 = 0.0;
        let mut max_distance_error: f64 = 0.0;

        for day in (0..365).step_by(7) {
            let time = Time::<UTC>::from_chrono(epoch + Duration::days(day));
            let jd = time.to::<TT>().to::<JD>();
            for location in locations {
                for target in targets {
                    let exact = lunar_geometry(time, location, target);
                    let approximate = approximate_lunar_geometry(time, location, target);
                    // The reference has a longer nutation series: see `horizontal_position`.
                    let reference_moon = Moon::get_horizontal::<Kilometer>(jd, location);
                    let reference_phase = moon_phase_geocentric::<Vsop87Ephemeris>(jd);

                    assert!(
                        (exact.moon_zenith.value()
                            - (90.0 - reference_moon.direction().alt().value()))
                        .abs()
                            < 3.0e-7
                    );
                    assert!(
                        (exact.phase.phase_angle.value() - reference_phase.phase_angle.value())
                            .abs()
                            < 1.0e-12
                    );
                    assert!(
                        (exact.moon_distance.value()
                            - reference_moon.distance.to::<Kilometer>().value())
                        .abs()
                            < 1.0e-4
                    );

                    max_moon_zenith_error = max_moon_zenith_error
                        .max((approximate.moon_zenith - exact.moon_zenith).abs().value());
                    max_separation_error = max_separation_error
                        .max((approximate.separation - exact.separation).abs().value());
                    max_phase_error = max_phase_error.max(
                        (approximate.phase.phase_angle - exact.phase.phase_angle)
                            .abs()
                            .to::<Degree>()
                            .value(),
                    );
                    max_distance_error = max_distance_error.max(
                        (approximate.moon_distance - exact.moon_distance)
                            .abs()
                            .value(),
                    );
                }
            }
        }

        eprintln!(
            "reduced lunar max errors: zenith={max_moon_zenith_error:.6}deg separation={max_separation_error:.6}deg phase={max_phase_error:.6}deg distance={max_distance_error:.3}km"
        );
        // These are discovery-model envelopes, not accepted output tolerances.
        // Exact samples classify every smooth interval and refine every crossing.
        assert!(max_moon_zenith_error < 2.1);
        assert!(max_separation_error < 2.2);
        assert!(max_phase_error < 0.3);
        assert!(max_distance_error < 7_000.0);
    }
}
