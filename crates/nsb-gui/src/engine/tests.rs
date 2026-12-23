// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
use super::evaluate::{contribution, Evaluators};
use super::*;
use crate::ephemeris;
use crate::model::{
    library_time, total_radiance, Component, ComponentSet, ModelChoice, Pointing, Site,
};
use chrono::{DateTime, NaiveDate, Utc};
use nsb::{NsbEvaluator, PointQuery};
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
    for ring in 0..=dome.rings() {
        assert_eq!(
            dome.total(ring, 0, airglow).is_some(),
            dome.altitude(ring) >= ModelChoice::OXYGEN_MIN_ALTITUDE,
            "altitude {}",
            dome.altitude(ring)
        );
    }
    let mut rest = ComponentSet::all_available();
    rest.toggle(Component::Airglow);
    assert!(dome.total(0, 0, rest).is_some());

    // Interpolation between vertices agrees with the exact target value.
    let all = ComponentSet::all_available();
    let zenith = dome.total_at(90.0, 0.0, all).unwrap();
    let exact = total_radiance(&view.target, all).unwrap();
    assert!((zenith / exact - 1.0).abs() < 1e-3, "{zenith} {exact}");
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
