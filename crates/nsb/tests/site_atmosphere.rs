// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Every component takes its air and its aerosol from the profile of the site.

use nsb::site::AtmosphericConditions;
use nsb::{
    AirglowModel, ComponentMask, HorizontalTarget, NsbEvaluator, NsbModelConfig, Observer,
    PointQuery, SiteProfile, SiteProfileTag, StarlightExtinction, StarlightSpectrum,
    ZodiacalExtinction, DEG,
};
use siderust::qtty::{Degrees, Hectopascals, Kilometers, Meters, Nanometers, OpticalDepths};
use tempoch::{Time, UTC};

struct Given;

impl SiteProfileTag for Given {
    const NAME: &'static str = "given";
}

fn config(pressure_hpa: f64, aerosol: f64) -> NsbModelConfig {
    let pressure = Hectopascals::new(pressure_hpa);
    let mut atmosphere = AtmosphericConditions::clear_sky_with_pressure(pressure).unwrap();
    atmosphere.mie_params.tau0 = OpticalDepths::new(aerosol);
    let profile = SiteProfile::<Given>::planning(Kilometers::new(0.0), atmosphere, "Test.");
    NsbModelConfig::generic_clear_sky().with_site_profile(profile.unwrap())
}

/// Radiance of one component between two wavelengths, at an altitude, on a moonlit night.
fn radiance(
    config: NsbModelConfig,
    component: ComponentMask,
    altitude: f64,
    band: [f64; 2],
) -> f64 {
    let place = Observer::new_raw(
        Degrees::new(20.8),
        Degrees::new(-32.4),
        Meters::new(1_800.0),
    );
    let time = Time::<UTC>::from_chrono("2026-03-29T20:00:00Z".parse().unwrap());
    let target = HorizontalTarget::new(altitude * DEG, 200.0 * DEG);
    let query = PointQuery::new(place, time, target).with_components(component);
    let config = config.with_starlight_spectrum(StarlightSpectrum::SolarShape);
    let [lower, upper] = band.map(Nanometers::new);
    NsbEvaluator::with_config(config)
        .unwrap()
        .integrate_band(&query, lower, upper)
        .unwrap()
        .value()
}

const BANDS: [[f64; 2]; 3] = [[300.0, 650.0], [300.0, 400.0], [550.0, 650.0]];

#[test]
fn without_air_the_ground_sees_the_sky_of_space() {
    let no_air = || config(1.0e-9, 0.0);
    for altitude in [85.0, 40.0] {
        for band in BANDS {
            for (component, space) in [
                (
                    ComponentMask::ZODIACAL,
                    no_air().with_zodiacal_extinction(ZodiacalExtinction::None),
                ),
                (
                    ComponentMask::STARLIGHT,
                    no_air().with_starlight_extinction(StarlightExtinction::None),
                ),
            ] {
                let ground = radiance(no_air(), component, altitude, band);
                let above = radiance(space, component, altitude, band);
                assert!(
                    (ground / above - 1.0).abs() < 1.0e-9,
                    "{component:?} {band:?} {ground} {above}"
                );
            }
            let moon = radiance(no_air(), ComponentMask::MOON, altitude, band);
            assert!(moon < 1.0e-9, "{moon}");
        }
    }
    // A thin layer looks brighter away from the zenith by the same factor in every colour.
    let airglow = |altitude, band| {
        let config = no_air().with_airglow_model(AirglowModel::ParanalPalaceV1);
        radiance(config, ComponentMask::AIRGLOW, altitude, band)
    };
    let [all, blue, red] = BANDS.map(|band| airglow(40.0, band) / airglow(90.0, band));
    assert!((blue / all - 1.0).abs() < 1.0e-9 && (red / all - 1.0).abs() < 1.0e-9);
    // Layer at 90 km and an Earth of 6,371 km.
    let path = 6_371.0 / 6_461.0 * 50.0_f64.to_radians().sin();
    assert!(
        (all * (1.0 - path * path).sqrt() - 1.0).abs() < 1.0e-3,
        "{all}"
    );
}

#[test]
fn every_component_changes_with_the_air_and_the_aerosol_of_the_site() {
    for component in [
        ComponentMask::ZODIACAL,
        ComponentMask::STARLIGHT,
        ComponentMask::AIRGLOW,
        ComponentMask::MOON,
    ] {
        let sky =
            |pressure, aerosol| radiance(config(pressure, aerosol), component, 60.0, BANDS[0]);
        let clear = sky(780.0, 0.02);
        for (name, other) in [("air", sky(1_013.0, 0.02)), ("aerosol", sky(780.0, 0.2))] {
            let change = other / clear - 1.0;
            assert!(change.abs() > 1.0e-3, "{component:?} {name}: {change}");
        }
    }
}
