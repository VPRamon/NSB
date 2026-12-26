// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
use super::*;
use eframe::egui::{self, pos2, Event, Modifiers, PointerButton, RawInput};

fn world() -> Projection {
    Projection {
        area: Rect::from_min_size(pos2(20.0, 30.0), vec2(640.0, 320.0)),
        view: View::WORLD,
    }
}

fn site(name: &str, longitude: f64, latitude: f64) -> Site {
    Site {
        name: name.into(),
        longitude,
        latitude,
        height_m: 2200.0,
    }
}

/// Draw the map of `sites` in a window of its own; returns what was chosen.
fn click(sites: &[SiteEntry], at: impl Fn(Rect) -> Pos2) -> Option<Site> {
    let ctx = egui::Context::default();
    let current = site("Start", 0.0, 0.0);
    let frame = |events| {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(660.0, 400.0))),
            events,
            ..RawInput::default()
        };
        let mut chosen = None;
        ctx.run_ui(input, |ui| chosen = show(ui, &current, sites))
            .drop_without_applying_deltas();
        chosen
    };
    frame(vec![]);
    let pos = at(ctx.read_response(map_id()).unwrap().rect);
    let button = |pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    assert_eq!(frame(vec![Event::PointerMoved(pos)]), None);
    assert_eq!(frame(vec![button(true)]), None);
    frame(vec![button(false)])
}

#[test]
fn north_is_up_and_east_is_right() {
    let map = world();
    assert_eq!(map.project(-180.0, 90.0), map.area.left_top());
    assert_eq!(map.project(180.0, -90.0), map.area.right_bottom());
    let place = map.unproject(map.project(-17.89, 28.76));
    assert!((place - vec2(-17.89, 28.76)).length() < 1e-4);
}

#[test]
fn zooming_keeps_the_place_under_the_pointer() {
    let pointer = pos2(200.0, 100.0);
    let map = world().zoomed(4.0, pointer);
    assert_eq!(map.view.zoom, 4.0);
    let moved = map.unproject(pointer) - world().unproject(pointer);
    assert!(moved.length() < 1e-3, "{moved}");

    let dragged = map.dragged(vec2(30.0, -20.0));
    let moved = dragged.unproject(pointer + vec2(30.0, -20.0)) - map.unproject(pointer);
    assert!(moved.length() < 1e-3, "{moved}");
}

#[test]
fn the_view_never_leaves_the_world() {
    let corner = world().area.left_top();
    for map in [
        world().zoomed(0.1, corner),
        world().zoomed(1e6, corner),
        world().dragged(vec2(500.0, 500.0)),
        world().zoomed(3.0, corner).dragged(vec2(1e6, -1e6)),
    ] {
        assert!((1.0..=MAX_ZOOM).contains(&map.view.zoom));
        let [start, end] = [map.area.left_top(), map.area.right_bottom()].map(|p| map.unproject(p));
        assert!(start.x >= -180.001 && end.x <= 180.001, "{map:?}");
        assert!(start.y <= 90.001 && end.y >= -90.001, "{map:?}");
    }
}

#[test]
fn a_click_picks_the_observatory_or_the_place() {
    let entry = |site: Site| SiteEntry {
        search: String::new(),
        site,
    };
    let sites = [
        entry(site("La Palma", -17.89, 28.76)),
        entry(site("Paranal", -70.4, -24.63)),
    ];
    let at = |longitude, latitude| {
        move |area| {
            Projection {
                area,
                view: View::WORLD,
            }
            .project(longitude, latitude)
        }
    };
    assert_eq!(
        click(&sites, at(-69.0, -26.0)).as_ref(),
        Some(&sites[1].site)
    );
    let place = click(&sites, at(30.0, 45.0)).unwrap();
    assert_eq!((place.name.as_str(), place.height_m), ("Custom site", 0.0));
    assert!((place.longitude - 30.0).abs() < 0.02 && (place.latitude - 45.0).abs() < 0.02);
}

#[test]
fn places_name_their_hemisphere() {
    assert_eq!(format_place(-17.89, 28.756), "28.76° N, 17.89° W");
    assert_eq!(format_place(70.0, -24.6), "24.60° S, 70.00° E");
}

#[test]
fn the_coastlines_cover_the_world() {
    let points = || coastlines().iter().flatten();
    assert!(coastlines().iter().all(|line| line.len() > 1));
    assert!(points().all(|(x, y)| x.abs() <= 180.0 && y.abs() <= 90.0));
    // Islands with observatories: La Palma, Hawaii and Reunion.
    for (longitude, latitude) in [(-17.9, 28.7), (-155.5, 19.8), (55.5, -21.1)] {
        assert!(points().any(|(x, y)| (x - longitude).hypot(y - latitude) < 0.7));
    }
}
