// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
use super::*;

#[test]
fn library_round_trips_and_rejects_unreadable_versions() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("nsb/instruments.json");
    let mut library = Library::load(&path).unwrap();
    let mut second = Instrument::synthetic();
    second.name = "Second".into();
    second.layout = Layout::Square { side: 3 };
    second.curve = vec![[300., 0.4], [550., 0.4]];
    library.instruments.push(second);
    library.save(&path).unwrap();
    assert_eq!(
        Library::load(&path).unwrap().instruments,
        library.instruments
    );
    library.instruments.clear();
    library.save(&path).unwrap();
    assert!(Library::load(&path).unwrap().instruments.is_empty());
    fs::write(&path, r#"{"version":2,"instruments":[]}"#).unwrap();
    assert!(Library::load(&path).is_err());
    fs::write(&path, b"{").unwrap();
    assert!(Library::load(&path).is_err());
}

#[test]
fn invalid_inputs_are_rejected_before_submission() {
    let mut item = Instrument::synthetic();
    item.layout = Layout::Hexagonal { rings: u16::MAX };
    assert!(item.validate().is_err());
    item.layout = Layout::Square { side: 0 };
    assert!(item.validate().is_err());
    item.layout = Layout::Square { side: 100 };
    assert!(item.validate().is_ok());
    item.area_m2 = 0.;
    assert!(item.validate().is_err());
    item.area_m2 = 1.;
    for point in [[299., 0.1], [320., 0.1], [300., 1.1], [300., f64::NAN]] {
        item.curve[0] = point;
        assert!(item.validate().is_err());
    }
}
