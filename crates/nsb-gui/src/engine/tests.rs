// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
use super::evaluate::{contribution, Evaluators};
use super::stars::{HorizontalAxes, StarImage};
use super::*;
use crate::ephemeris;
use crate::model::{
    library_time, total_radiance, Atmosphere, Component, ComponentSet, ModelChoice, Pointing, Site,
};
use chrono::{DateTime, NaiveDate, Utc};
use nsb::{NsbEvaluator, PointQuery, StarlightExtinction};
use std::sync::mpsc;
use std::time::Duration;

const PATIENCE: Duration = Duration::from_secs(120);

fn site() -> Site {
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

fn moonlit_sky(pointing: Pointing) -> SkyRequest {
    SkyRequest {
        site: site(),
        time: utc("2026-12-24T04:00:00Z"),
        pointing,
        model: ModelChoice::default(),
    }
}

fn windows_request(pointing: Pointing, max_radiance: f64) -> WindowsKey {
    WindowsKey {
        series: SeriesKey {
            site: site(),
            date: NaiveDate::from_ymd_opt(2026, 12, 10).unwrap(),
            pointing,
            model: ModelChoice::default(),
        },
        enabled: ComponentSet::all_available(),
        max_radiance,
        min_altitude: 0.0,
        max_sun_altitude: ephemeris::ASTRONOMICAL_NIGHT,
    }
}

fn silent() -> Wake {
    Arc::new(|| {})
}

/// First view for one request; every grid holds the same exact target values.
fn first_view(request: SkyRequest) -> Arc<SkyView> {
    let worker = spawn_sky(silent());
    worker.submit(request);
    match worker.recv_timeout(PATIENCE).expect("the worker answers") {
        SkyUpdate::View(view) => view,
        SkyUpdate::Failed(message) => panic!("{message}"),
    }
}

fn night(request: SeriesKey) -> (Arc<NightFrame>, Arc<NightSeries>) {
    let worker = spawn_night(silent());
    worker.submit(request);
    let mut frame = None;
    loop {
        match worker.recv_timeout(PATIENCE).expect("the worker answers") {
            NightUpdate::Frame(value) => frame = Some(value),
            NightUpdate::Series(series) => return (frame.unwrap(), series),
            NightUpdate::Failed(message) => panic!("{message}"),
        }
    }
}

#[test]
fn component_values_add_up_to_the_library_total() {
    let request = moonlit_sky(Pointing::Horizontal {
        alt: 55.0,
        az: 40.0,
    });
    let view = first_view(request.clone());
    let whole = NsbEvaluator::with_config(request.model.config())
        .unwrap()
        .evaluate(&PointQuery::new(
            request.site.observer(),
            library_time(request.time),
            request.pointing.direction(),
        ))
        .unwrap()
        .integrated
        .value();
    let summed = total_radiance(&view.target, ComponentSet::all_available()).unwrap();
    assert!((summed - whole).abs() < 1e-12 * whole, "{summed} {whole}");
}

#[test]
fn a_low_target_only_loses_airglow() {
    let view = first_view(moonlit_sky(Pointing::Horizontal {
        alt: 20.0,
        az: 40.0,
    }));
    for component in Component::ALL.into_iter().filter(|c| c.available()) {
        assert_eq!(
            view.target[component.index()].is_none(),
            component == Component::Airglow,
            "{component:?}"
        );
    }
    assert_eq!(
        total_radiance(&view.target, ComponentSet::all_available()),
        None
    );
}

#[test]
fn the_dome_is_undefined_exactly_below_the_airglow_limit() {
    let view = first_view(moonlit_sky(Pointing::Horizontal { alt: 90.0, az: 0.0 }));
    let dome = view.dome.as_ref().unwrap();
    let airglow = ComponentSet::only(Component::Airglow);
    for altitude in [0.0, 12.0, 29.9, 30.1, 48.0, 90.0] {
        assert_eq!(
            dome.total_at(altitude, 10.0, airglow).is_some(),
            altitude >= ModelChoice::OXYGEN_MIN_ALTITUDE,
            "altitude {altitude}"
        );
    }
    let limit = Some(ModelChoice::OXYGEN_MIN_ALTITUDE);
    assert_eq!(dome.lowest_altitude(airglow), limit);
    let mut rest = ComponentSet::all_available();
    rest.toggle(Component::Airglow);
    assert!(dome.total_at(0.0, 0.0, rest).is_some());

    // Interpolation between vertices agrees with the exact target value.
    let all = ComponentSet::all_available();
    let zenith = dome.total_at(90.0, 0.0, all).unwrap();
    let exact = total_radiance(&view.target, all).unwrap();
    assert!((zenith / exact - 1.0).abs() < 1e-3, "{zenith} {exact}");
}

/// The three axes stand in for the library's own transformation.
#[test]
fn rotated_axes_agree_with_the_library_everywhere() {
    let time = utc("2026-12-24T04:00:00Z");
    let axes = HorizontalAxes::new(&site(), time).unwrap();
    for step in 0..60 {
        let (alt, az) = (1.5 * f64::from(step), 47.0 * f64::from(step) % 360.0);
        let exact = Pointing::Horizontal { alt, az }
            .direction()
            .resolve(site().observer(), library_time(time))
            .unwrap();
        let rotated = axes.target(alt, az);
        let dec = (exact.dec().value() - rotated.dec().value()) * 3600.0;
        let turn = (exact.ra().value() - rotated.ra().value() + 180.0).rem_euclid(360.0) - 180.0;
        let ra = turn * 3600.0 * exact.dec().value().to_radians().cos();
        assert!(ra.hypot(dec) < 0.1, "{alt} {az}: {ra}\" {dec}\"");
    }
}

#[test]
fn every_pixel_shows_the_starlight_of_its_direction() {
    let (site, time) = (site(), utc("2026-12-24T04:00:00Z"));
    let evaluator = NsbEvaluator::with_config(ModelChoice::default().config()).unwrap();
    for step in [1, 2] {
        let image = StarImage::compute(&evaluator, &site, time, step, &|| false);
        let Ok(image) = image else {
            panic!("the bundled map covers the whole sky");
        };
        for (row, column) in [(360, 360), (100, 300), (400, 80), (610, 500), (332, 640)] {
            let (alt, az) = SkyRaster::direction(row, column).unwrap();
            assert_eq!(SkyRaster::pixel(alt, az), (row, column));
            let exact = contribution(
                &evaluator,
                Component::Starlight,
                &site,
                time,
                Pointing::Horizontal { alt, az }.direction(),
            );
            let exact = exact.unwrap().unwrap().radiance as f32;
            // The library sees each star shifted by aberration, up to 20″.
            let shown = image.row(row)[column];
            assert!(
                (shown / exact - 1.0).abs() < 1e-3,
                "{alt} {az}: {shown} {exact}"
            );
        }
    }
}

/// The picture of the stars is kept between requests, but not for another air.
#[test]
fn changing_the_atmosphere_redraws_the_stars() {
    let worker = spawn_sky(silent());
    let zenith = |request: SkyRequest| {
        worker.submit(request.clone());
        loop {
            match worker.recv_timeout(PATIENCE).expect("the worker answers") {
                SkyUpdate::View(view) if view.request == request => {
                    let stars = ComponentSet::only(Component::Starlight);
                    let dome = view.dome.as_ref().unwrap();
                    return dome.total_at(90.0, 0.0, stars).unwrap();
                }
                SkyUpdate::View(_) => {}
                SkyUpdate::Failed(message) => panic!("{message}"),
            }
        }
    };
    let high = moonlit_sky(Pointing::Horizontal { alt: 90.0, az: 0.0 });
    let mut other = high.clone();
    other.model.atmosphere = Atmosphere::CtaoNorth;
    let mut above = high.clone();
    above.model.starlight_extinction = StarlightExtinction::None;
    let [first, elsewhere, source, again] =
        [&high, &other, &above, &high].map(|request| zenith(request.clone()));
    assert_ne!(first, elsewhere);
    assert!(source > first && source > elsewhere);
    assert_eq!(first, again);
}

/// The dome evaluates airglow at one azimuth per ring; this is why it may.
#[test]
fn airglow_does_not_depend_on_azimuth() {
    let model = ModelChoice::default();
    let evaluator = Evaluators::default()
        .get(Component::Airglow, &model)
        .unwrap();
    let radiance = |az| {
        contribution(
            &evaluator,
            Component::Airglow,
            &site(),
            utc("2026-12-24T04:00:00Z"),
            Pointing::Horizontal { alt: 48.0, az }.direction(),
        )
        .unwrap()
        .unwrap()
        .radiance
    };
    let north = radiance(0.0);
    for az in [77.0, 180.0, 291.0] {
        let other = radiance(az);
        assert!((other / north - 1.0).abs() < 1e-4, "{az}: {other} {north}");
    }
}

#[test]
fn daytime_has_no_sky_and_no_values() {
    let worker = spawn_sky(silent());
    worker.submit(SkyRequest {
        time: utc("2026-12-23T17:00:00Z"),
        ..moonlit_sky(Pointing::Horizontal { alt: 60.0, az: 0.0 })
    });
    let Some(SkyUpdate::View(view)) = worker.recv_timeout(PATIENCE) else {
        panic!("expected an empty view");
    };
    assert!(view.dome.is_none());
    assert!(view.target.iter().all(Option::is_none));
}

#[test]
fn exact_night_sample_survives_an_undefined_previous_sample() {
    let start = utc("2026-12-10T03:00:00Z");
    let end = start + chrono::Duration::minutes(5);
    let values = [Some(crate::model::Contribution {
        radiance: 0.125,
        s10: Some((1.0, 2.0)),
    }); Component::COUNT];
    let series = NightSeries {
        key: windows_request(Pointing::Horizontal { alt: 45.0, az: 0.0 }, 0.4).series,
        runs: vec![vec![
            night::Sample {
                time: start,
                values: [None; Component::COUNT],
            },
            night::Sample { time: end, values },
        ]],
        track: vec![],
        info: std::array::from_fn(|_| None),
        solar_flux: Err("unavailable".into()),
    };
    assert_eq!(series.at(end), Some(values));
    let between = series.at(end - chrono::Duration::seconds(1)).unwrap();
    assert_eq!(
        total_radiance(&between, ComponentSet::all_available()),
        None
    );
}

#[test]
fn the_darkest_moment_is_always_inside_astronomical_night() {
    let (frame, series) =
        night(windows_request(Pointing::Horizontal { alt: 90.0, az: 0.0 }, 0.2).series);
    let all = ComponentSet::all_available();
    assert!(series.samples().count() > 50);
    assert!(series
        .samples()
        .all(|sample| frame.is_astronomical_night(sample.time)
            && ephemeris::is_astronomical_night(&frame.site, sample.time)));
    let (time, radiance) = series.darkest(all).unwrap();
    assert!(frame.is_astronomical_night(time));
    assert_eq!(
        total_radiance(&series.at(time).unwrap(), all),
        Some(radiance)
    );
    assert_eq!(series.at(frame.display.start), None);
}

/// The Crab rises and sets through 30°, which used to fail the whole request.
#[test]
fn windows_respect_the_airglow_limit_and_the_threshold() {
    let request = windows_request(
        Pointing::Equatorial {
            ra: 83.633_1,
            dec: 22.014_5,
        },
        0.4,
    );
    let (_, series) = night(request.series.clone());
    let worker = spawn_windows(silent());
    worker.submit(request.clone());
    let windows = worker.recv_timeout(PATIENCE).unwrap().unwrap();
    assert_eq!(windows.key, request);
    assert_eq!(request.effective_min_altitude(), 30.0);
    let periods = windows.periods.as_ref().unwrap();
    assert!(!periods.is_empty());
    for period in periods {
        for time in [period.start, period.end] {
            let altitude = request.series.pointing.alt_az(&site(), time).0;
            assert!(altitude > 29.99, "{altitude}");
        }
        let inside = period.start + period.duration() / 2;
        let total =
            total_radiance(&series.at(inside).unwrap(), ComponentSet::all_available()).unwrap();
        assert!(total <= 0.4, "{total}");
    }
}

#[test]
fn windows_start_and_end_at_the_sun_limit() {
    let mut request = windows_request(Pointing::Horizontal { alt: 90.0, az: 0.0 }, 5.0);
    let worker = spawn_windows(silent());
    for limit in [ephemeris::ASTRONOMICAL_NIGHT, -25.0] {
        request.max_sun_altitude = limit;
        worker.submit(request.clone());
        let windows = worker.recv_timeout(PATIENCE).unwrap().unwrap();
        let periods = windows.periods.as_ref().unwrap();
        assert_eq!(periods.len(), 1);
        for time in [periods[0].start, periods[0].end] {
            let altitude = ephemeris::sun_alt_az(&site(), time).0;
            assert!((altitude - limit).abs() < 0.01, "{altitude}, {limit}");
        }
    }
}

#[test]
fn only_the_newest_waiting_request_is_run() {
    let (updates_tx, started) = mpsc::channel::<()>();
    let updates_tx = std::sync::Mutex::new(updates_tx);
    let wake: Wake = Arc::new(move || {
        let _ = updates_tx.lock().unwrap().send(());
    });
    let worker: Worker<u32, Result<u32, String>> = Worker::spawn(
        "test-latest",
        wake,
        || (),
        |(), request, job| {
            job.publish(Ok(request));
            while request == 0 && !job.superseded() {
                std::thread::yield_now();
            }
            Ok(())
        },
        Err,
    );
    worker.submit(0);
    started.recv_timeout(PATIENCE).unwrap();
    {
        // Job 0 spins until it sees a newer request; both of these land in the
        // single slot, so 1 may only run if 2 had not been submitted yet.
        worker.submit(1);
        worker.submit(2);
    }
    let mut seen = vec![];
    while seen.last() != Some(&2) {
        seen.push(worker.recv_timeout(PATIENCE).unwrap().unwrap());
    }
    assert!(seen == [0, 2] || seen == [0, 1, 2], "{seen:?}");
    assert!(worker.recv_timeout(Duration::from_millis(50)).is_none());
}

#[test]
fn a_panic_is_reported_and_the_worker_keeps_working() {
    let worker: Worker<u32, Result<u32, String>> = Worker::spawn(
        "test-panic",
        silent(),
        || 0_u32,
        |calls, request, job| {
            *calls += 1;
            assert!(request != 13, "simulated model bug");
            job.publish(Ok(*calls));
            Ok(())
        },
        Err,
    );
    worker.submit(1);
    assert_eq!(worker.recv_timeout(PATIENCE), Some(Ok(1)));
    worker.submit(13);
    assert!(matches!(worker.recv_timeout(PATIENCE), Some(Err(_))));
    worker.submit(1);
    // The state was rebuilt, so the count starts again.
    assert_eq!(worker.recv_timeout(PATIENCE), Some(Ok(1)));
}
