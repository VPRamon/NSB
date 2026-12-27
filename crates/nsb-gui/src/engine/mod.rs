// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Background evaluation of the night and of the whole sky.
//!
//! Four workers keep the interface responsive: the *sky* worker answers for
//! one instant and must keep up with a dragged time cursor, the *night* worker
//! computes the component series, and the *windows* worker runs the slow
//! observing-window search. The instrument worker evaluates a camera on demand.

mod dome;
mod evaluate;
pub(crate) mod instrument;
mod night;
mod stars;
mod windows;
mod worker;

pub use dome::{SkyDome, SkyRequest, SkyUpdate, SkyView};
pub use evaluate::{ComponentInfo, SolarFlux};
pub use night::{NightFrame, NightSeries, NightUpdate, SeriesKey, Span, TrackPoint};
pub use stars::SkyRaster;
pub use windows::{effective_min_altitude, ObservingWindows, WindowsKey, WindowsUpdate};
pub use worker::Worker;

use std::sync::Arc;

pub type Wake = Arc<dyn Fn() + Send + Sync>;

pub fn spawn_sky(wake: Wake) -> Worker<SkyRequest, SkyUpdate> {
    Worker::spawn(
        "nsb-sky",
        wake,
        dome::SkyState::default,
        dome::run,
        SkyUpdate::Failed,
    )
}

pub fn spawn_night(wake: Wake) -> Worker<SeriesKey, NightUpdate> {
    Worker::spawn(
        "nsb-night",
        wake,
        night::NightState::default,
        night::run,
        NightUpdate::Failed,
    )
}

pub fn spawn_windows(wake: Wake) -> Worker<WindowsKey, WindowsUpdate> {
    Worker::spawn(
        "nsb-windows",
        wake,
        windows::WindowsState::default,
        windows::run,
        Err,
    )
}

#[cfg(test)]
mod tests;
