// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Criterion benchmarks for multiple scattering against the number of directions.
//!
//! The directions of a list share one field. One call for each direction costs the time
//! of a single direction as many times as there are directions.

use criterion::{criterion_group, criterion_main, BenchmarkId, Criterion, Throughput};
use nsb::components::starlight::StarlightMap;
use nsb::transport::multiple::starlight::{
    projected_starlight_multiple_scattering_views, ProjectedSettings,
};
use nsb::transport::multiple::{multiple_scattering_views, MultipleScatteringSettings};
use nsb::transport::single::starlight::{
    HealpixSettings, StarlightGeometry, StarlightSky, WavelengthSettings, WithinBinSpectrum,
};
use nsb::transport::single::{AerosolPhase, IncidentSky, SkyCoverage};
use nsb::transport::RadianceOrigin;
use nsb::units::qtty::{Albedos, Degrees, Meters, Nanometers, Quantity, Radian};
use nsb::units::radiometry::PhotonsPerSquareCentimeterNanosecondSteradianNanometer as Radiance;
use nsb::Observer;
use siderust::atmosphere::{AtmosphericOptics, LayeredAtmosphere};
use siderust::coordinates::spherical::direction::Horizontal;
use siderust::optica::phase::HenyeyGreensteinPhaseFunction;
use tempoch::JulianDate;

const DIRECTIONS: [usize; 3] = [1, 16, 256];
/// Synthetic uniform map, the same file that the tests read.
const MAP: &[u8] = include_bytes!("../tests/data/starlight-transport/uniform.json");
const MAP_SHA256: &str = "35058caa944e51096e5d9ff8ca33eb19be08ef0b6c727ec37192758a64bdc24f";

struct SmoothSky;
impl IncidentSky for SmoothSky {
    fn coverage(&self) -> SkyCoverage {
        SkyCoverage {
            identity: "synthetic-smooth-benchmark".into(),
            wavelengths: [Nanometers::new(360.0), Nanometers::new(570.0)],
            full_hemisphere: true,
            origin: RadianceOrigin::TopOfAtmosphere,
        }
    }
    fn radiance(&self, _: Nanometers, direction: Horizontal) -> nsb::Result<Radiance> {
        let height = direction.alt().to::<Radian>().sin();
        Ok(Radiance::new(0.025 * (1.0 + 0.3 * height)))
    }
}

fn atmosphere() -> LayeredAtmosphere {
    let layer = |rayleigh: f64, aerosol: f64| {
        AtmosphericOptics::from_extinction(
            Quantity::new(rayleigh / 1000.0),
            Quantity::new(aerosol / 1000.0),
            Albedos::new(0.95),
            Quantity::new(0.005 / 1000.0),
        )
        .unwrap()
    };
    LayeredAtmosphere::try_new(
        &[2097.0, 3097.0, 4097.0].map(Meters::new),
        [360.0, 570.0].map(Nanometers::new),
        vec![layer(0.12, 0.04), layer(0.06, 0.01)],
    )
    .unwrap()
}

fn phase() -> AerosolPhase {
    AerosolPhase::HenyeyGreenstein(HenyeyGreensteinPhaseFunction::try_new(0.3).unwrap())
}

/// Zenith distances from 0° to 60°, in different azimuths.
fn directions(count: usize) -> Vec<Horizontal> {
    (0..count)
        .map(|i| {
            Horizontal::new(
                Degrees::new(90.0 - 60.0 * i as f64 / count as f64),
                Degrees::new((i * 73 % 360) as f64),
            )
        })
        .collect()
}

fn bench_smooth_sky(c: &mut Criterion) {
    let settings = MultipleScatteringSettings {
        azimuth_nodes: 16,
        cells_per_layer: 4,
        max_orders: 24,
        angular_tolerance: 0.05,
        vertical_tolerance: 0.05,
        ..MultipleScatteringSettings::default()
    };
    let (atmosphere, phase) = (atmosphere(), phase());
    let mut group = c.benchmark_group("multiple_scattering_smooth_sky");
    group.sample_size(20);
    for count in DIRECTIONS {
        group.throughput(Throughput::Elements(count as u64));
        group.bench_with_input(BenchmarkId::from_parameter(count), &count, |b, &count| {
            let views = directions(count);
            b.iter(|| {
                let w = Nanometers::new(450.0);
                let results =
                    multiple_scattering_views(&atmosphere, &phase, &SmoothSky, w, &views, settings)
                        .unwrap();
                assert!(results.iter().all(Result::is_ok));
            });
        });
    }
    group.finish();
}

fn bench_starlight(c: &mut Criterion) {
    let map = StarlightMap::from_json_bytes(MAP, MAP_SHA256).unwrap();
    let sky = StarlightSky::new(
        &map,
        StarlightGeometry {
            observer: Observer::new(
                Degrees::new(-111.59989),
                Degrees::new(31.96403),
                Meters::new(2097.0),
            ),
            tt: JulianDate::new(2459680.8),
            ut1: JulianDate::new(2459680.7992),
        },
        [360.0, 390.0].map(Nanometers::new),
        WithinBinSpectrum::FlatPhotonDensity,
    )
    .unwrap();
    let settings = ProjectedSettings {
        solver: MultipleScatteringSettings {
            cells_per_layer: 2,
            max_orders: 32,
            angular_tolerance: 0.05,
            vertical_tolerance: 0.05,
            ..MultipleScatteringSettings::default()
        },
        boundary: HealpixSettings {
            subdivision: 32,
            refinements: 2,
            ..HealpixSettings::default()
        },
        wavelength: WavelengthSettings {
            refinements: 1,
            ..WavelengthSettings::default()
        },
        kernel_mu: 128,
        kernel_azimuth: 64,
    };
    let (atmosphere, phase) = (atmosphere(), phase());
    let mut group = c.benchmark_group("multiple_scattering_starlight");
    group.sample_size(10);
    for count in DIRECTIONS {
        group.throughput(Throughput::Elements(count as u64));
        group.bench_with_input(BenchmarkId::from_parameter(count), &count, |b, &count| {
            let views = directions(count);
            b.iter(|| {
                let results = projected_starlight_multiple_scattering_views(
                    &atmosphere,
                    &phase,
                    &sky,
                    &views,
                    settings,
                )
                .unwrap();
                assert!(results.iter().all(Result::is_ok));
            });
        });
    }
    group.finish();
}

criterion_group!(benches, bench_smooth_sky, bench_starlight);
criterion_main!(benches);
