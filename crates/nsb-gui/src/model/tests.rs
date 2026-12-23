// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
use super::*;

fn paranal() -> Site {
    Site {
        name: "CTAO South".into(),
        longitude: -70.316_344,
        latitude: -24.683_428,
        height_m: 2184.6,
    }
}

fn utc(text: &str) -> DateTime<Utc> {
    text.parse().expect("test instants are valid RFC 3339")
}

fn value(radiance: f64) -> Option<Contribution> {
    Some(Contribution {
        radiance,
        s10: Some((radiance * 100.0, radiance * 200.0)),
    })
}

#[test]
fn a_missing_enabled_component_never_becomes_a_partial_sum() {
    let mut values = [value(1.0), value(2.0), None, value(4.0)];
    let mut enabled = ComponentSet::all_available();
    assert_eq!(total_radiance(&values, enabled), None);

    enabled.toggle(Component::Airglow);
    assert_eq!(total_radiance(&values, enabled), Some(7.0));

    values[Component::Airglow.index()] = value(8.0);
    assert_eq!(
        total_radiance(&values, ComponentSet::only(Component::Airglow)),
        Some(8.0)
    );
}

#[test]
fn nothing_enabled_is_not_a_dark_sky() {
    let values = [value(1.0); Component::COUNT];
    let mut enabled = ComponentSet::only(Component::Zodiacal);
    enabled.toggle(Component::Zodiacal);
    assert_eq!(total_radiance(&values, enabled), None);
    assert_eq!(total_magnitudes(&values, enabled), None);
}

#[test]
fn magnitudes_need_the_diagnostic_of_every_enabled_component() {
    let mut values = [value(1.0); Component::COUNT];
    let enabled = ComponentSet::all_available();
    let (b, v) = total_magnitudes(&values, enabled).unwrap();
    assert!(b.is_finite() && v < b);

    values[Component::Starlight.index()] = Some(Contribution {
        radiance: 1.0,
        s10: None,
    });
    assert_eq!(total_magnitudes(&values, enabled), None);
}

#[test]
fn a_night_is_named_after_its_evening_at_the_site() {
    let site = paranal();
    let evening = NaiveDate::from_ymd_opt(2026, 12, 23).unwrap();
    // 04:00 UTC is just before local midnight in Chile's solar time.
    assert_eq!(site.night_containing(utc("2026-12-24T04:00:00Z")), evening);
    assert_eq!(site.night_containing(utc("2026-12-23T23:30:00Z")), evening);
    let noon = site.noon_before_night(evening);
    assert_eq!(site.night_containing(noon), evening);
    assert_eq!(
        site.night_containing(noon - Duration::seconds(1)),
        evening.pred_opt().unwrap()
    );
}

#[test]
fn changing_frame_keeps_the_instantaneous_direction() {
    let site = paranal();
    let time = utc("2026-12-24T04:00:00Z");
    let horizontal = Pointing::Horizontal {
        alt: 52.0,
        az: 130.0,
    };
    let equatorial = horizontal.in_frame(Frame::Equatorial, &site, time);
    assert_eq!(equatorial.frame(), Frame::Equatorial);
    let (alt, az) = equatorial.alt_az(&site, time);
    // The library resolves Alt/Az geometrically while `alt_az` is apparent, so
    // the round trip agrees to the size of aberration, not to rounding.
    assert!((alt - 52.0).abs() < 0.01, "altitude {alt}");
    assert!((az - 130.0).abs() < 0.02, "azimuth {az}");
}

#[test]
fn a_parameter_only_invalidates_the_components_that_use_it() {
    let base = ModelChoice::default();
    let with_flux = ModelChoice {
        f107_sfu: Some(150.0),
        ..base
    };
    for component in Component::ALL {
        assert_eq!(
            with_flux.scoped_to(component) != base.scoped_to(component),
            component == Component::Airglow
        );
    }
}

#[test]
fn starlight_follows_the_atmosphere_unless_it_is_read_above_it() {
    let base = ModelChoice::default();
    let choice = |starlight_extinction| ModelChoice {
        starlight_extinction,
        ..base
    };
    for (extinction, depends) in [
        (StarlightExtinction::SolarShapeFirstOrder, true),
        (StarlightExtinction::None, false),
    ] {
        let here = choice(extinction);
        let there = ModelChoice {
            atmosphere: Atmosphere::CtaoSouth,
            ..here
        };
        assert_eq!(
            here.scoped_to(Component::Starlight) != there.scoped_to(Component::Starlight),
            depends
        );
    }
}

#[test]
fn only_the_continuum_airglow_model_reaches_the_horizon() {
    let mut model = ModelChoice::default();
    assert_eq!(model.airglow_min_altitude(), Some(30.0));
    model.airglow = Some(AirglowModel::ParanalPalaceV1);
    assert_eq!(model.airglow_min_altitude(), None);
}
