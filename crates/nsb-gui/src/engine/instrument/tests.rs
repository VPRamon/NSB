// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
use super::*;
use crate::{
    instrument::Layout,
    model::{Component, Pointing, Site},
};

fn example() -> Request {
    let obs = siderust::catalogs::observatories::EL_PARANAL.geodetic();
    Request {
        sky: SkyRequest {
            site: Site {
                name: "El Paranal".into(),
                longitude: obs.lon.value(),
                latitude: obs.lat.value(),
                height_m: obs.height.value(),
            },
            time: "2023-09-22T03:00:00Z".parse().unwrap(),
            pointing: Pointing::Horizontal { alt: 70., az: 180. },
            model: ModelChoice::default(),
        },
        shown: ComponentSet::all_available(),
        instrument: Instrument::synthetic(),
    }
}

#[test]
fn template_reproduces_synthetic_telescope() {
    // Regression against the standalone example's printed MHz, rounded to 0.01.
    let signal = example().evaluate(&mut None).unwrap();
    assert_eq!(signal.pixels.len(), 1801);
    let centre = &signal.pixels[0];
    assert_eq!(centre.components.len(), 4);
    for (component, (name, incident, detected)) in centre.components.iter().zip([
        ("zodiacal", 757.45, 125.61),
        ("starlight", 299.21, 50.86),
        ("airglow", 1607.47, 210.06),
        ("moon", 1887.50, 383.45),
    ]) {
        assert_eq!(component.name, name);
        assert!((component.incident.value() / 1e6 - incident).abs() < 0.005);
        assert!((component.detected.value() / 1e6 - detected).abs() < 0.005);
    }
    let mut rates: Vec<_> = signal
        .pixels
        .iter()
        .map(|p| p.detected.value() / 1e6)
        .collect();
    rates.sort_by(f64::total_cmp);
    assert!((rates[0] - 727.88).abs() < 0.005);
    assert!((rates[1800] - 3191.12).abs() < 0.005);
    for p in &signal.pixels {
        let sum = p.components.iter().map(|c| c.incident.value()).sum::<f64>();
        assert!((p.incident.value() - sum).abs() <= 1e-12 * sum);
    }
}

#[test]
fn changing_area_and_efficiency_invalidates_prepared_optics() {
    let mut request = example();
    request.shown = ComponentSet::only(Component::Airglow);
    request.instrument.layout = Layout::Square { side: 1 };
    let mut cache = None;
    let first = request.evaluate(&mut cache).unwrap().pixels.remove(0);
    assert!(first.incident.value() > 0. && first.detected.value() > 0.);
    request.instrument.area_m2 *= 2.;
    let double = request.evaluate(&mut cache).unwrap().pixels.remove(0);
    assert_eq!(double.incident.value(), 2. * first.incident.value());
    assert_eq!(double.detected.value(), 2. * first.detected.value());
    request.instrument.curve.iter_mut().for_each(|p| p[1] = 0.);
    let blocked = request.evaluate(&mut cache).unwrap().pixels.remove(0);
    assert_eq!(blocked.detected.value(), 0.);
    assert_eq!(blocked.incident, double.incident);
    request.sky.pointing = Pointing::Horizontal { alt: 0., az: 0. };
    assert!(request
        .evaluate(&mut cache)
        .unwrap_err()
        .contains("horizon"));
}

#[test]
fn worker_never_displays_an_old_signal_for_a_new_instant() {
    let mut worker = CameraWorker::new(std::sync::Arc::new(|| {}));
    let mut request = example();
    request.instrument.layout = Layout::Hexagonal { rings: 0 };
    for _ in 0..5 {
        worker.signal(request.clone());
        request.sky.time += chrono::TimeDelta::minutes(1);
    }
    request.shown = ComponentSet::only(Component::Zodiacal);
    let expected = request.evaluate(&mut None).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    loop {
        if let Some(result) = worker.signal(request.clone()) {
            assert_eq!(
                result.unwrap().pixels[0].incident,
                expected.pixels[0].incident
            );
            break;
        }
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}
