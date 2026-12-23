// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Camera signals from the real sky models.

use chrono::{DateTime, Utc};
use nsb::units::{angular::Degrees, area::SquareMeters, length::Meters, length::Nanometers};
use nsb::{ComponentMask, HorizontalTarget, NsbError, NsbEvaluator, PointQuery, Target, DEG};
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

fn query(time: &str, alt: f64, az: f64) -> PointQuery {
    let time = tempoch::Time::<tempoch::UTC>::from_chrono(time.parse::<DateTime<Utc>>().unwrap());
    let target = HorizontalTarget::new(alt * DEG, az * DEG);
    PointQuery::new(EL_PARANAL.geodetic(), time, target).with_components(DARK)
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
    let query = dark_query(35.0, 100.0);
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
        close(default.detected.value(), fine.detected.value(), 3e-4);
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

#[test]
fn components_without_a_ground_spectrum_are_errors() {
    let instrument = instrument(camera(), ideal(100.0), curve());
    let unsupported = |query: PointQuery| {
        matches!(
            instrument.evaluate(&query),
            Err(InstrumentError::Sky(NsbError::Unsupported(_)))
        )
    };
    let stars = dark_query(60.0, 200.0).with_components(DARK | ComponentMask::STARLIGHT);
    assert!(unsupported(stars));
    // Full Moon of 2023-09-29; it is up at Paranal.
    let moon = query("2023-09-29T03:00:00Z", 60.0, 200.0);
    assert!(unsupported(moon.with_components(ComponentMask::MOON)));
    // Below the horizon it gives no light, which is a result and not a gap.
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
