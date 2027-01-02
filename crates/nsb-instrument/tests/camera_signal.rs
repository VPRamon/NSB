// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Camera signals from the real sky models.

use chrono::{DateTime, Utc};
use nsb::units::{angular::Degrees, area::SquareMeters, length::Meters, length::Nanometers};
use nsb::{
    ComponentMask, HorizontalTarget, MoonlightModel, NsbError, NsbEvaluator, NsbModelConfig,
    PointQuery, StarlightSpectrum, Target, DEG,
};
use nsb_instrument::{
    Bandpass, Camera, CameraSignal, IdealOptics, InstrumentError, InstrumentEvaluator, Optics,
    Pixel, PixelSignal, Ray, Sampling,
};
use siderust::catalogs::observatories::EL_PARANAL;

const DARK: ComponentMask = ComponentMask::ZODIACAL.union(ComponentMask::AIRGLOW);

/// Enough to compare signals with each other; tests of accuracy set their own.
const COARSE: Sampling = Sampling {
    bin_width: Nanometers::new(100.0),
    grid_spacing: Degrees::new(2.0),
};

fn moment(time: &str) -> tempoch::Time<tempoch::UTC> {
    tempoch::Time::<tempoch::UTC>::from_chrono(time.parse::<DateTime<Utc>>().unwrap())
}

fn query(time: &str, alt: f64, az: f64) -> PointQuery {
    let target = HorizontalTarget::new(alt * DEG, az * DEG);
    PointQuery::new(EL_PARANAL.geodetic(), moment(time), target).with_components(DARK)
}

fn dark_query(alt: f64, az: f64) -> PointQuery {
    query("2023-09-15T05:00:00Z", alt, az)
}

fn nm(value: f64) -> Nanometers {
    Nanometers::new(value)
}

fn curve() -> Bandpass {
    let points = [
        (300.0, 0.1),
        (380.0, 0.4),
        (450.0, 0.35),
        (550.0, 0.15),
        (650.0, 0.02),
    ];
    Bandpass::new(points.map(|(w, e)| (nm(w), e))).unwrap()
}

fn camera() -> Camera {
    Camera::hexagonal(Meters::new(28.0), 4, Meters::new(0.2)).unwrap()
}

fn instrument<O: Optics>(camera: Camera, optics: O, bandpass: Bandpass) -> InstrumentEvaluator<O> {
    InstrumentEvaluator::new(NsbEvaluator::new().unwrap(), camera, optics, bandpass)
        .and_then(|instrument| instrument.with_sampling(COARSE))
        .unwrap()
}

fn ideal(area: f64) -> IdealOptics {
    IdealOptics::new(SquareMeters::new(area)).unwrap()
}

fn total(signal: &CameraSignal) -> f64 {
    signal
        .pixels
        .iter()
        .map(|pixel| pixel.detected.value())
        .sum()
}

fn close(actual: f64, expected: f64, tolerance: f64) {
    assert!(
        (actual / expected - 1.0).abs() < tolerance,
        "{actual} {expected}"
    );
}

/// By hand: radiance [cm⁻² ns⁻¹ sr⁻¹] × 10⁴ cm²/m² × area × solid angle × 10⁹ ns/s.
#[test]
fn a_small_pixel_sees_the_point_radiance() {
    let camera = Camera::square(Meters::new(28.0), 1, Meters::new(0.01)).unwrap();
    let query = dark_query(60.0, 200.0);
    let signal = instrument(
        camera,
        ideal(100.0),
        Bandpass::flat(nm(300.0), nm(650.0), 0.25).unwrap(),
    )
    .evaluate(&query)
    .unwrap();
    let sky = NsbEvaluator::new().unwrap().evaluate(&query).unwrap();
    let solid_angle = (0.01_f64 / 28.0).powi(2);
    let expected = sky.integrated.value() * 1e4 * 100.0 * solid_angle * 1e9;
    let pixel = &signal.pixels[0];
    close(pixel.incident.value(), expected, 1e-6);
    close(pixel.detected.value(), expected / 4.0, 1e-6);
    for component in &pixel.components {
        let point = sky.components.iter().find(|c| c.name == component.name);
        let share = point.unwrap().integrated / sky.integrated;
        close(component.incident.value(), expected * share, 1e-6);
    }
}

#[test]
fn components_add_up_and_are_described() {
    let instrument = instrument(camera(), ideal(100.0), curve());
    let both = instrument.evaluate(&dark_query(60.0, 200.0)).unwrap();
    let alone = [ComponentMask::ZODIACAL, ComponentMask::AIRGLOW].map(|mask| {
        let query = dark_query(60.0, 200.0).with_components(mask);
        instrument.evaluate(&query).unwrap()
    });
    assert_eq!(both.pixels.len(), camera().pixels().len());
    for (i, pixel) in both.pixels.iter().enumerate() {
        let sum: f64 = pixel.components.iter().map(|c| c.detected.value()).sum();
        close(pixel.detected.value(), sum, 1e-12);
        let separate: f64 = alone.iter().map(|s| s.pixels[i].detected.value()).sum();
        close(pixel.detected.value(), separate, 1e-12);
        assert!(pixel.detected < pixel.incident);
    }
    let names: Vec<_> = both.sky.iter().map(|component| component.name).collect();
    assert_eq!(names, ["zodiacal", "airglow"]);
}

#[test]
fn the_sky_is_described_as_it_was_evaluated() {
    let camera = Camera::square(Meters::new(28.0), 1, Meters::new(0.05)).unwrap();
    let blue = Bandpass::flat(nm(400.0), nm(450.0), 0.3).unwrap();
    let query = moonlit_query(60.0, 200.0);
    let band = whole_sky().integrate_band_components(&query, nm(400.0), nm(450.0));
    let instrument = InstrumentEvaluator::new(whole_sky(), camera, ideal(100.0), blue).unwrap();
    let sky = instrument.evaluate(&query).unwrap().sky;
    let expected = band.unwrap().components;
    assert_eq!(sky.len(), expected.len());
    for (described, expected) in sky.iter().zip(&expected) {
        assert_eq!(described.name, expected.name);
        let (actual, expected) = (&described.metadata, &expected.metadata);
        // The zenith distance is that of the lowest part of the field.
        let before_zenith = |text: &str| {
            text.split("; airglow_zenith_domain")
                .next()
                .unwrap()
                .to_owned()
        };
        assert_eq!(
            before_zenith(&actual.provenance),
            before_zenith(&expected.provenance)
        );
        assert_eq!(actual.status, expected.status);
        if let Some(domain) = &actual.airglow_zenith_domain {
            let axis = expected.airglow_zenith_domain.as_ref().unwrap();
            let below_axis = domain.zenith_distance_deg - axis.zenith_distance_deg;
            assert!((0.0..1.0).contains(&below_axis), "{below_axis}");
        }
    }
}

#[test]
fn signal_scales_with_area_and_vanishes_without_efficiency() {
    let query = dark_query(60.0, 200.0);
    let signal = |area, bandpass| {
        let signal = instrument(camera(), ideal(area), bandpass).evaluate(&query);
        total(&signal.unwrap())
    };
    close(signal(300.0, curve()), 3.0 * signal(100.0, curve()), 1e-12);
    assert_eq!(signal(0.0, curve()), 0.0);
    let blind = Bandpass::flat(nm(300.0), nm(650.0), 0.0).unwrap();
    assert_eq!(signal(100.0, blind), 0.0);
}

/// Looking at 45°, the sky is brighter in the pixels that look lower.
#[test]
fn rotating_the_camera_moves_the_gradient_across_its_pixels() {
    let camera = Camera::square(Meters::new(10.0), 3, Meters::new(0.5)).unwrap();
    let query = dark_query(45.0, 200.0).with_components(ComponentMask::AIRGLOW);
    let signal = |camera: Camera| {
        let signal = instrument(camera, ideal(100.0), curve()).evaluate(&query);
        let rate = |i: usize| signal.as_ref().unwrap().pixels[i].detected.value();
        // Middle pixel of the bottom, right, top and left sides.
        [1, 5, 7, 3].map(rate)
    };
    let upright = signal(camera.clone());
    assert!(upright[0] > 1.02 * upright[2], "{upright:?}");
    let turned = signal(camera.with_rotation(90.0 * DEG).unwrap());
    // The right side is now at the top and the left side at the bottom.
    close(turned[3], upright[0], 1e-3);
    close(turned[1], upright[2], 1e-3);
}

#[test]
fn narrow_bins_converge_and_the_default_is_close() {
    let query = dark_query(35.0, 100.0);
    let one_pixel = Camera::hexagonal(Meters::new(28.0), 0, Meters::new(0.2)).unwrap();
    let [fine, narrow, default] = [0.5, 1.0, 5.0].map(|bin_width| {
        let sampling = Sampling {
            bin_width: nm(bin_width),
            ..Sampling::default()
        };
        let instrument = instrument(one_pixel.clone(), ideal(100.0), curve());
        let instrument = instrument.with_sampling(sampling).unwrap();
        instrument.evaluate(&query).unwrap().pixels.remove(0)
    });
    assert_eq!(Sampling::default().bin_width, nm(5.0));
    for (i, fine) in fine.components.iter().enumerate() {
        let detected = |pixel: &PixelSignal| pixel.components[i].detected.value();
        close(detected(&narrow), fine.detected.value(), 2e-4);
        close(detected(&default), fine.detected.value(), 5e-3);
        close(
            default.components[i].incident.value(),
            fine.incident.value(),
            1e-9,
        );
    }
}

#[test]
fn the_default_grid_is_fine_enough() {
    let dark = dark_query(35.0, 100.0);
    // Ten degrees below the full Moon, whose light changes fast around it. The
    // tabulated phase function has kinks there.
    let moon = moonlit_query(49.0, 43.0).with_components(ComponentMask::MOON);
    for (query, tolerance) in [(dark, 3e-4), (moon, 2e-3)] {
        let signal = |grid_spacing| {
            let sampling = Sampling {
                grid_spacing: grid_spacing * DEG,
                ..COARSE
            };
            let instrument = instrument(camera(), ideal(100.0), curve());
            let instrument = instrument.with_sampling(sampling).unwrap();
            instrument.evaluate(&query).unwrap().pixels
        };
        let default = signal(Sampling::default().grid_spacing.value());
        for (default, fine) in default.iter().zip(&signal(0.25)) {
            close(default.detected.value(), fine.detected.value(), tolerance);
        }
    }
}

#[test]
fn equatorial_and_horizontal_pointings_agree() {
    let instrument = instrument(camera(), ideal(100.0), curve());
    let mut query = dark_query(60.0, 200.0);
    query.target = Target::new(10.0 * DEG, -20.0 * DEG).into();
    let fixed_star = instrument.evaluate(&query).unwrap();
    query.target = fixed_star.pointing.into();
    let same_place = instrument.evaluate(&query).unwrap();
    close(total(&fixed_star), total(&same_place), 1e-12);
    let axis = instrument_axis(&query);
    close(fixed_star.pixels[0].incident.value(), axis, 1e-3);
}

/// Incident rate of the central pixel for the star itself, from `nsb` alone.
fn instrument_axis(query: &PointQuery) -> f64 {
    let mut query = query.clone();
    query.target = Target::new(10.0 * DEG, -20.0 * DEG).into();
    let radiance = NsbEvaluator::new().unwrap().evaluate(&query).unwrap();
    let solid_angle = 0.75_f64.sqrt() * (0.2_f64 / 28.0).powi(2);
    radiance.integrated.value() * 1e13 * 100.0 * solid_angle
}

/// Everything in the sky, once the solar colour of the stars is accepted.
fn whole_sky() -> NsbEvaluator {
    let config = NsbModelConfig::generic_clear_sky();
    NsbEvaluator::with_config(config.with_starlight_spectrum(StarlightSpectrum::SolarShape))
        .unwrap()
}

/// Full Moon of 2023-09-29; it is up at Paranal.
fn moonlit_query(alt: f64, az: f64) -> PointQuery {
    let all = DARK | ComponentMask::STARLIGHT | ComponentMask::MOON;
    query("2023-09-29T03:00:00Z", alt, az).with_components(all)
}

/// The whole sky at one point, against `nsb` alone.
#[test]
fn all_four_components_reach_a_small_pixel() {
    let camera = Camera::square(Meters::new(28.0), 1, Meters::new(0.001)).unwrap();
    let flat = Bandpass::flat(nm(300.0), nm(650.0), 0.25).unwrap();
    let query = moonlit_query(60.0, 200.0);
    let instrument = InstrumentEvaluator::new(whole_sky(), camera, ideal(100.0), flat).unwrap();
    let signal = instrument.evaluate(&query).unwrap();
    let point = whole_sky().evaluate(&query).unwrap();
    let etendue = 1e4 * 100.0 * (0.001_f64 / 28.0).powi(2) * 1e9;
    let pixel = &signal.pixels[0];
    assert_eq!(pixel.components.len(), 4);
    for (component, point) in pixel.components.iter().zip(&point.components) {
        assert_eq!(component.name, point.name);
        let expected = point.integrated.value() * etendue;
        assert!(expected > 0.0, "{}", point.name);
        close(component.incident.value(), expected, 1e-6);
        close(component.detected.value(), expected / 4.0, 1e-6);
    }
    close(
        pixel.incident.value(),
        point.integrated.value() * etendue,
        1e-6,
    );
}

/// The coarse grid must not blur the star map: compare with one evaluation of
/// `nsb` per ray, towards the Milky Way.
#[test]
fn starlight_follows_the_map_and_not_the_grid() {
    let mut query = dark_query(60.0, 200.0).with_components(ComponentMask::STARLIGHT);
    query.time = moment("2023-09-15T00:00:00Z");
    query.target = Target::new(270.0 * DEG, -30.0 * DEG).into();
    let flat = Bandpass::flat(nm(300.0), nm(650.0), 0.5).unwrap();
    let camera = Camera::hexagonal(Meters::new(28.0), 3, Meters::new(0.3)).unwrap();
    let instrument = InstrumentEvaluator::new(whole_sky(), camera, ideal(1.0), flat)
        .and_then(|instrument| instrument.with_sampling(COARSE))
        .unwrap();
    let signal = instrument.evaluate(&query).unwrap();
    let axis = [signal.pointing.alt(), signal.pointing.az()].map(|a| a.value().to_radians());
    let sky = whole_sky();
    let mut rates = Vec::new();
    for (pixel, signal) in instrument.camera().pixels().iter().zip(&signal.pixels) {
        let rays = ideal(1.0).rays(instrument.camera(), pixel).unwrap();
        let expected: f64 = rays
            .iter()
            .map(|ray| {
                let [x, y] = ray.direction;
                let (sin, cos) = axis[0].sin_cos();
                let (forward, up) = (cos - y * sin, sin + y * cos);
                let alt = up.atan2(forward.hypot(x)).to_degrees();
                let az = (axis[1] + x.atan2(forward)).to_degrees();
                query.target = HorizontalTarget::new(alt * DEG, az * DEG).into();
                let radiance = sky.evaluate(&query).unwrap().integrated.value();
                radiance * ray.solid_angle.value() * 1e13
            })
            .sum();
        close(signal.incident.value(), expected, 1e-4);
        rates.push(expected);
    }
    // The field has structure, so a blurred map would have failed above.
    let highest = rates.iter().copied().fold(0.0, f64::max);
    let lowest = rates.iter().copied().fold(f64::INFINITY, f64::min);
    assert!(highest > 1.3 * lowest, "{lowest} {highest}");
}

#[test]
fn components_without_a_ground_spectrum_are_errors() {
    let unsupported = |sky: NsbEvaluator, mask| {
        let instrument = InstrumentEvaluator::new(sky, camera(), ideal(100.0), curve())
            .and_then(|instrument| instrument.with_sampling(COARSE))
            .unwrap();
        matches!(
            instrument.evaluate(&moonlit_query(60.0, 200.0).with_components(mask)),
            Err(InstrumentError::Sky(NsbError::Unsupported(_)))
        )
    };
    // The colour of the stars is not known until the caller accepts one.
    let stars = DARK | ComponentMask::STARLIGHT;
    assert!(unsupported(NsbEvaluator::new().unwrap(), stars));
    assert!(!unsupported(whole_sky(), stars));
    let v_band = NsbModelConfig::generic_clear_sky()
        .with_moonlight_model(MoonlightModel::KrisciunasSchaefer1991);
    let v_band = NsbEvaluator::with_config(v_band).unwrap();
    assert!(unsupported(v_band, ComponentMask::MOON));
    // Below the horizon it gives no light, which is a result and not a gap.
    let instrument = instrument(camera(), ideal(100.0), curve());
    let no_moon = dark_query(60.0, 200.0).with_components(ComponentMask::MOON);
    assert_eq!(total(&instrument.evaluate(&no_moon).unwrap()), 0.0);
}

#[test]
fn the_field_must_stay_above_the_horizon_and_inside_the_known_band() {
    let instrument = instrument(camera(), ideal(100.0), curve());
    let low = dark_query(1.0, 200.0).with_components(ComponentMask::ZODIACAL);
    assert!(matches!(
        instrument.evaluate(&low),
        Err(InstrumentError::BelowHorizon(alt)) if alt <= 0.0
    ));
    let wide = Bandpass::flat(nm(280.0), nm(700.0), 0.3).unwrap();
    let build = |bandpass| {
        let sky = NsbEvaluator::new().unwrap();
        InstrumentEvaluator::new(sky, camera(), ideal(1.0), bandpass)
    };
    assert!(build(wide.clone()).is_err());
    let cut = wide.clipped_to_model().unwrap();
    close(cut.lost_fraction, 70.0 / 420.0, 1e-12);
    assert!(build(cut.bandpass).is_ok());
}

/// The rays of a large pixel stay inside it. Here all of them are above the
/// horizon, and the lower corners are at atan(tan 2.5° − 0.05) = −0.36°.
#[test]
fn a_pixel_with_a_corner_below_the_horizon_is_an_error() {
    let camera = Camera::square(Meters::new(10.0), 1, Meters::new(1.0)).unwrap();
    let rays = ideal(1.0).rays(&camera, &camera.pixels()[0]).unwrap();
    let horizon = -2.5_f64.to_radians().tan();
    assert!(rays.iter().all(|ray| ray.direction[1] > horizon));
    let sampling = Sampling {
        grid_spacing: Degrees::new(0.5),
        ..COARSE
    };
    let instrument = instrument(camera, ideal(1.0), curve());
    let instrument = instrument.with_sampling(sampling).unwrap();
    let low = dark_query(2.5, 200.0).with_components(ComponentMask::ZODIACAL);
    assert!(matches!(
        instrument.evaluate(&low),
        Err(InstrumentError::BelowHorizon(alt)) if (alt + 0.36).abs() < 0.01
    ));
}

#[test]
fn times_without_earth_rotation_data_are_errors() {
    let instrument = instrument(camera(), ideal(1.0), curve());
    let mut query = query("2099-09-15T05:00:00Z", 60.0, 200.0);
    for target in [query.target, Target::new(10.0 * DEG, -20.0 * DEG).into()] {
        query.target = target;
        assert!(matches!(
            instrument.evaluate(&query),
            Err(InstrumentError::Sky(NsbError::OutOfRange(_)))
        ));
    }
}

#[test]
fn unusable_sampling_is_rejected() {
    for (bin_width, grid_spacing) in [
        (0.0, 1.0),
        (f64::NAN, 1.0),
        (5.0, 0.0),
        (5.0, 11.0),
        (5.0, f64::NAN),
    ] {
        let sampling = Sampling {
            bin_width: nm(bin_width),
            grid_spacing: grid_spacing * DEG,
        };
        let instrument = instrument(camera(), ideal(1.0), curve());
        assert!(instrument.with_sampling(sampling).is_err(), "{sampling:?}");
    }
}

/// Loses light away from the axis, as a real telescope does.
struct Vignetted(IdealOptics);

impl Optics for Vignetted {
    fn rays(&self, camera: &Camera, pixel: &Pixel) -> nsb_instrument::Result<Vec<Ray>> {
        let mut rays = self.0.rays(camera, pixel)?;
        for ray in &mut rays {
            let [x, y] = ray.direction;
            ray.area *= 1.0 - 50.0 * (x * x + y * y);
        }
        Ok(rays)
    }
}

#[test]
fn other_optics_can_be_plugged_in() {
    let query = dark_query(60.0, 200.0);
    let sharp = instrument(camera(), ideal(100.0), curve());
    let dim = instrument(camera(), Vignetted(ideal(100.0)), curve());
    let (sharp, dim) = (sharp.evaluate(&query), dim.evaluate(&query));
    let (sharp, dim) = (sharp.unwrap().pixels, dim.unwrap().pixels);
    let kept = |i: usize| dim[i].detected / sharp[i].detected;
    // Fourth ring: 4 × 0.2 m from the axis at 28 m.
    let expected = 1.0 - 50.0 * (0.8_f64 / 28.0).powi(2);
    close(kept(0), 1.0, 1e-3);
    let last = camera().pixels().len() - 1;
    let [x, y] = camera().pixels()[last].position().map(|v| v.value());
    let last_expected = 1.0 - 50.0 * (x.hypot(y) / 28.0).powi(2);
    assert!(last_expected >= expected - 1e-12);
    close(kept(last), last_expected, 1e-3);
}

/// The grid that is evaluated lies inside the pixels, so their edges reach lower.
#[test]
fn a_pixel_edge_beyond_the_airglow_fit_is_recorded() {
    let camera = Camera::square(Meters::new(10.0), 1, Meters::new(1.0)).unwrap();
    let instrument = instrument(camera, ideal(100.0), curve());
    // The corners of the pixel reach an altitude of about 29.6°.
    let signal = instrument.evaluate(&dark_query(32.5, 200.0)).unwrap();
    let airglow = signal.sky.iter().find(|c| c.name == "airglow").unwrap();
    let domain = airglow.metadata.airglow_zenith_domain.as_ref().unwrap();
    assert!(domain.extrapolated(), "{}", domain.zenith_distance_deg);
}
