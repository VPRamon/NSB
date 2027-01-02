// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Drive the real window contents with pointer and keyboard events.

use super::*;
use crate::model::{Component, ComponentSet, Pointing};
use crate::views::{components as component_views, dome as dome_view, night as night_view};
use crate::widgets::FIELD_MARGIN;
use eframe::egui::{pos2, vec2, Event, Id, Key, Modifiers, PointerButton, Pos2, RawInput, Rect};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Coverage builds make one night series take tens of seconds. Window tests
/// share that work, so they run one at a time.
static WINDOW_TESTS: Mutex<()> = Mutex::new(());

struct Window {
    ctx: egui::Context,
    app: NsbApp,
    time: f64,
    _serial: MutexGuard<'static, ()>,
}

impl Window {
    /// A moonlit night over CTAO South, with its component values on screen.
    fn open() -> Self {
        let serial = WINDOW_TESTS
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let ctx = egui::Context::default();
        let now = "2026-12-24T04:00:00Z".parse().unwrap();
        let app = NsbApp::with_context(&ctx, now);
        let mut window = Self {
            ctx,
            app,
            time: 0.0,
            _serial: serial,
        };
        window.settle();
        window
    }

    fn draw(&mut self, events: Vec<Event>) -> egui::FullOutput {
        self.time += 1.0 / 60.0;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0))),
            time: Some(self.time),
            events,
            ..RawInput::default()
        };
        let app = &mut self.app;
        self.ctx.run_ui(input, |ui| app.draw(ui))
    }

    fn click_label(&mut self, name: &str) {
        // Give centred dialogs and grids two passes to measure and reposition.
        self.frame(vec![]);
        self.frame(vec![]);
        let output = self.draw(vec![]);
        let point = output.shapes.iter().rev().find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text() == name => Some(t.pos + t.galley.size() / 2.),
            _ => None,
        });
        output.drop_without_applying_deltas();
        self.click(point.unwrap_or_else(|| panic!("no button labelled {name}")));
    }

    /// Draw one frame and count its shapes.
    fn frame(&mut self, events: Vec<Event>) -> usize {
        let output = self.draw(events);
        let shapes = output.shapes.len();
        // No window will ever upload these textures.
        output.drop_without_applying_deltas();
        shapes
    }

    /// Wait for a sky and a night series; finer skies and observing windows
    /// take longer and are covered by the engine's own tests.
    fn settle(&mut self) {
        let start = Instant::now();
        self.frame(vec![]);
        while !(self.app.results.sky_is_current(&self.app.scenario)
            && self.app.results.series_is_current(&self.app.scenario))
        {
            let results = &self.app.results;
            if let Some(error) = results.sky_error.as_ref().or(results.night_error.as_ref()) {
                panic!("{error}");
            }
            assert!(start.elapsed() < Duration::from_secs(120), "still waiting");
            std::thread::sleep(Duration::from_millis(5));
            self.frame(vec![]);
        }
        self.frame(vec![]);
    }

    fn rect(&self, id: Id) -> Rect {
        self.ctx
            .read_response(id)
            .unwrap_or_else(|| panic!("{id:?} is not on screen"))
            .rect
    }

    fn pointer(&mut self, at: Pos2, pressed: bool) {
        self.frame(vec![
            Event::PointerMoved(at),
            Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            },
        ]);
    }

    fn click(&mut self, at: Pos2) {
        self.frame(vec![Event::PointerMoved(at)]);
        self.pointer(at, true);
        self.pointer(at, false);
        self.frame(vec![]);
    }

    fn key(&mut self, key: Key) {
        let event = |pressed| Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        self.frame(vec![event(true)]);
        self.frame(vec![event(false)]);
    }

    /// Click a field, type over its contents and confirm with Enter.
    fn enter(&mut self, field: &str, text: &str) {
        let at = self.rect(Id::unique(field)).center();
        self.click(at);
        self.frame(vec![Event::Text(text.into())]);
        self.key(Key::Enter);
    }
}

#[test]
fn looking_at_the_window_changes_nothing() {
    let mut window = Window::open();
    let before = window.app.scenario().clone();
    for _ in 0..5 {
        window.frame(vec![Event::PointerMoved(pos2(1100.0, 340.0))]);
    }
    assert_eq!(*window.app.scenario(), before);
    assert_eq!(before.model.f107_sfu, None);
    assert!(window.app.results().sky_error.is_none());
    assert!(window.app.results().night_error.is_none());
}

#[test]
fn hiding_and_isolating_components_needs_no_new_model_values() {
    let mut window = Window::open();
    while !window.app.sky_is_settled() {
        std::thread::sleep(Duration::from_millis(5));
        window.frame(vec![]);
    }
    let (sky, series) = (
        window.app.results().sky.clone().unwrap(),
        window.app.results().series.clone().unwrap(),
    );
    let toggle = window.rect(component_views::toggle_id(Component::Moonlight));
    window.click(toggle.center());
    assert!(!window.app.scenario().shown().contains(Component::Moonlight));

    let solo = window.rect(component_views::solo_id(Component::Zodiacal));
    window.click(solo.center());
    assert_eq!(
        window.app.scenario().shown(),
        ComponentSet::only(Component::Zodiacal)
    );
    window.settle();
    assert!(Arc::ptr_eq(
        &sky,
        window.app.results().sky.as_ref().unwrap()
    ));
    assert_eq!(
        window
            .app
            .results()
            .series
            .as_ref()
            .unwrap()
            .samples()
            .next(),
        series.samples().next()
    );
}

#[test]
fn clicking_the_dome_points_there() {
    let mut window = Window::open();
    let area = window.rect(dome_view::dome_id());
    let projection = dome_view::Projection::within(area);
    window.click(projection.project(50.0, 120.0));
    let Pointing::Horizontal { alt, az } = window.app.scenario().pointing else {
        panic!("the frame must not change");
    };
    assert!((alt - 50.0).abs() < 0.2 && (az - 120.0).abs() < 0.4);

    // A click beyond the horizon is not a direction.
    let before = window.app.scenario().pointing;
    window.click(area.left_top() + vec2(3.0, 3.0));
    assert_eq!(window.app.scenario().pointing, before);
}

#[test]
fn dragging_the_night_chart_moves_the_clock() {
    let mut window = Window::open();
    let chart = window.rect(night_view::chart_id());
    let before = window.app.scenario().time();
    let from = pos2(chart.left() + chart.width() * 0.3, chart.top() + 40.0);
    let to = pos2(chart.left() + chart.width() * 0.6, chart.top() + 40.0);
    window.frame(vec![Event::PointerMoved(from)]);
    window.pointer(from, true);
    let first = window.app.scenario().time();
    window.frame(vec![Event::PointerMoved(to)]);
    let second = window.app.scenario().time();
    window.pointer(to, false);
    assert!(first < before && second > first);
    assert_eq!(window.app.scenario().max_radiance, 0.25);
}

#[test]
fn the_limit_is_searched_when_its_line_is_released() {
    let mut window = Window::open();
    let line = window.rect(night_view::threshold_id());
    let to = line.center() - vec2(0.0, 60.0);
    let time = window.app.scenario().time();
    window.frame(vec![Event::PointerMoved(line.center())]);
    window.pointer(line.center(), true);
    window.frame(vec![Event::PointerMoved(to)]);
    window.frame(vec![Event::PointerMoved(to)]);
    assert_eq!(window.app.scenario().max_radiance, 0.25);
    window.pointer(to, false);
    window.frame(vec![]);
    assert!(window.app.scenario().max_radiance > 0.3);
    assert_eq!(window.app.scenario().time(), time);
}

#[test]
fn typed_values_are_applied_and_mistakes_are_kept_for_correction() {
    let mut window = Window::open();
    window.enter("time", "02:30");
    assert_eq!(
        window.app.scenario().time().to_rfc3339(),
        "2026-12-24T02:30:00+00:00"
    );
    let before = window.app.scenario().clone();
    window.enter("time", "late");
    assert_eq!(*window.app.scenario(), before);
    // Correcting the same field works, and arrows are free again afterwards.
    window.enter("time", "03:00");
    window.key(Key::ArrowRight);
    assert_eq!(
        window.app.scenario().time().to_rfc3339(),
        "2026-12-24T03:05:00+00:00"
    );
    window.enter("target-horizontal", "20 45");
    window.settle();
    let sky = window.app.results().sky.as_ref().unwrap();
    assert!(sky.target[Component::Airglow.index()].is_some());
    assert!(sky.target[Component::Zodiacal.index()].is_some());
}

#[test]
fn times_are_read_in_the_zone_of_the_menu() {
    let mut window = Window::open();
    let time = window.app.scenario().time();
    let menu = window.rect(Id::unique("time")).right_center() + vec2(24.0, 0.0);
    window.click(menu);
    window.enter("zone-offset", "-3");
    assert_eq!(window.app.scenario().clock(), "01:00 UTC-03:00");
    assert_eq!(window.app.scenario().time(), time);
    window.enter("time", "23:30");
    assert_eq!(
        window.app.scenario().time().to_rfc3339(),
        "2026-12-24T02:30:00+00:00"
    );
}

#[test]
fn the_sun_limit_stays_within_astronomical_night() {
    let mut window = Window::open();
    assert_eq!(window.app.scenario().max_sun_altitude, -18.0);
    window.enter("max-sun-altitude", "-20.5");
    assert_eq!(window.app.scenario().max_sun_altitude, -20.5);
    window.enter("max-sun-altitude", "-12");
    assert_eq!(window.app.scenario().max_sun_altitude, -20.5);
}

#[test]
fn the_time_fits_in_its_field() {
    let window = Window::open();
    let font = egui::TextStyle::Monospace.resolve(&window.ctx.global_style());
    let text = window.ctx.fonts_mut(|fonts| {
        fonts
            .layout_no_wrap("00:00".into(), font, egui::Color32::WHITE)
            .size()
    });
    let field = window.rect(Id::unique("time"));
    assert!(field.width() >= text.x + 2.0 * FIELD_MARGIN.x);
}

#[test]
fn both_themes_draw() {
    let mut window = Window::open();
    for theme in [egui::Theme::Dark, egui::Theme::Light] {
        window.ctx.set_theme(theme);
        assert!(window.frame(vec![]) > 100);
    }
}

#[test]
fn instrument_edits_follow_the_selected_camera_and_persist() {
    use crate::instrument::{Layout, Library};
    let mut window = Window::open();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("instruments.json");
    window.app.instruments.load(Ok(path.clone()));
    let initial = window.app.scenario().clone();
    window.click_label("Instruments");
    assert!(window.app.instruments.visible);
    window.click_label("Duplicate");
    window.click_label("Square");
    window.click_label("Constant");
    window.click_label("Save");
    let items = Library::load(&path).unwrap().instruments;
    assert_eq!(items.len(), 2);
    assert_eq!(items[1].layout, Layout::Square { side: 7 });
    assert_eq!(items[1].curve.len(), 2);
    assert_eq!(window.app.picture.footprint.len(), 28);
    window.click_label("Edit");
    window.click_label("Hexagonal");
    window.click_label("Cancel");
    assert_eq!(Library::load(&path).unwrap().instruments, items);
    window.click_label("Delete");
    window.click_label("Delete");
    assert_eq!(Library::load(&path).unwrap().instruments, items[..1]);
    window.click_label("Sky");
    window.click_label("Field of view");
    assert!(window.app.picture.footprint.is_empty());
    assert_eq!(window.app.scenario(), &initial);
}
