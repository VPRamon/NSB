// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! One night at one site: its frame and the component series.

use super::evaluate::{
    contribution, evaluate_all, resolve, ComponentInfo, Evaluators, SolarFlux, Stop,
};
use super::worker::Job;
use crate::ephemeris;
use crate::model::{
    library_time, total_radiance, Component, ComponentSet, Contribution, Contributions,
    ModelChoice, Pointing, Site,
};
use chrono::{DateTime, Duration, NaiveDate, Utc};
use nsb::units::angular::Degrees;
use nsb::NsbEvaluator;
use siderust::bodies::Sun;
use siderust::event::altitude::{AltitudeEventsExt, SearchOpts};
use siderust::time::{Interval, ModifiedJulianDate};
use std::sync::Arc;
use tempoch::{Time, MJD, TT, UTC};

const SAMPLE_STEP_MINUTES: i64 = 5;
const TRACK_STEP_MINUTES: i64 = 10;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Span {
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
}

impl Span {
    pub fn contains(self, time: DateTime<Utc>) -> bool {
        self.start <= time && time <= self.end
    }

    pub fn duration(self) -> Duration {
        self.end - self.start
    }

    /// Start, then every multiple of `minutes`, then the end.
    fn steps(self, minutes: i64) -> Vec<DateTime<Utc>> {
        let step = minutes * 60;
        let mut times = vec![self.start];
        let mut next = (self.start.timestamp().div_euclid(step) + 1) * step;
        while next < self.end.timestamp() {
            times.extend(DateTime::from_timestamp(next, 0));
            next += step;
        }
        times.push(self.end);
        times
    }
}

/// Altitude and azimuth in degrees at one instant.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrackPoint {
    pub time: DateTime<Utc>,
    pub alt: f64,
    pub az: f64,
}

/// Sun and Moon circumstances, independent of target and model.
#[derive(Debug, Clone)]
pub struct NightFrame {
    pub site: Site,
    pub date: NaiveDate,
    /// The interval worth plotting: sunset to sunrise plus a small margin.
    pub display: Span,
    pub sun_below_horizon: Vec<Span>,
    pub astronomical: Vec<Span>,
    pub moon: Vec<TrackPoint>,
    /// Illuminated fraction at the middle of the displayed interval.
    pub moon_illumination: f64,
}

impl NightFrame {
    pub fn compute(site: &Site, date: NaiveDate) -> Result<Self, String> {
        let whole = whole_day(site, date);
        let below = |altitude: f64| -> Result<Vec<Span>, String> {
            Sun.below_threshold(
                &site.observer(),
                Interval::new(to_mjd(whole.start), to_mjd(whole.end)),
                Degrees::new(altitude),
                SearchOpts::default(),
            )
            .iter()
            .map(|period| {
                Ok(Span {
                    start: to_utc(Time::<TT>::from(period.start).to::<UTC>())?,
                    end: to_utc(Time::<TT>::from(period.end).to::<UTC>())?,
                })
            })
            .collect()
        };
        let sun_below_horizon = below(0.0)?;
        let margin = Duration::minutes(10);
        let display = match (sun_below_horizon.first(), sun_below_horizon.last()) {
            (Some(first), Some(last)) => Span {
                start: (first.start - margin).max(whole.start),
                end: (last.end + margin).min(whole.end),
            },
            _ => whole,
        };
        let moon = display
            .steps(TRACK_STEP_MINUTES)
            .into_iter()
            .map(|time| {
                let (alt, az) = ephemeris::moon_alt_az(site, time);
                TrackPoint { time, alt, az }
            })
            .collect();
        Ok(Self {
            site: site.clone(),
            date,
            display,
            sun_below_horizon,
            astronomical: below(ephemeris::ASTRONOMICAL_NIGHT)?,
            moon,
            moon_illumination: ephemeris::moon_illumination(display.start + display.duration() / 2),
        })
    }

    pub fn is_astronomical_night(&self, time: DateTime<Utc>) -> bool {
        self.astronomical.iter().any(|span| span.contains(time))
    }

    /// Middle of the longest dark period, or of the plotted interval.
    pub fn middle(&self) -> DateTime<Utc> {
        let span = self
            .astronomical
            .iter()
            .copied()
            .max_by_key(|span| span.duration())
            .unwrap_or(self.display);
        span.start + span.duration() / 2
    }
}

/// Everything the component series depends on.
#[derive(Debug, Clone, PartialEq)]
pub struct SeriesKey {
    pub site: Site,
    pub date: NaiveDate,
    pub pointing: Pointing,
    pub model: ModelChoice,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sample {
    pub time: DateTime<Utc>,
    pub values: Contributions,
}

/// Component radiances towards the target during astronomical night.
#[derive(Debug, Clone)]
pub struct NightSeries {
    pub key: SeriesKey,
    /// One run of samples per uninterrupted astronomical night.
    pub runs: Vec<Vec<Sample>>,
    /// Target path over the whole plotted interval.
    pub track: Vec<TrackPoint>,
    pub info: [Option<ComponentInfo>; Component::COUNT],
    /// F10.7 at the middle of the night, or why it is unavailable.
    pub solar_flux: Result<SolarFlux, String>,
}

impl NightSeries {
    pub fn samples(&self) -> impl Iterator<Item = &Sample> {
        self.runs.iter().flatten()
    }

    /// Values at `time`, linear between samples; `None` outside the runs.
    pub fn at(&self, time: DateTime<Utc>) -> Option<Contributions> {
        let run = self.runs.iter().find(|run| {
            run.first().is_some_and(|first| first.time <= time)
                && run.last().is_some_and(|last| time <= last.time)
        })?;
        let after = run.partition_point(|sample| sample.time < time);
        let high = run[after];
        if high.time == time {
            return Some(high.values);
        }
        let low = run[after - 1];
        let width = (high.time - low.time).num_milliseconds();
        let fraction = if width == 0 {
            1.0
        } else {
            (time - low.time).num_milliseconds() as f64 / width as f64
        };
        let mix = |a: f64, b: f64| a + (b - a) * fraction;
        Some(std::array::from_fn(|index| {
            let (a, b) = (low.values[index]?, high.values[index]?);
            Some(Contribution {
                radiance: mix(a.radiance, b.radiance),
                s10: a
                    .s10
                    .zip(b.s10)
                    .map(|(a, b)| (mix(a.0, b.0), mix(a.1, b.1))),
            })
        }))
    }

    /// Darkest sampled instant for the enabled components.
    pub fn darkest(&self, enabled: ComponentSet) -> Option<(DateTime<Utc>, f64)> {
        self.samples()
            .filter_map(|sample| Some((sample.time, total_radiance(&sample.values, enabled)?)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
    }
}

#[derive(Debug, Clone)]
pub enum NightUpdate {
    Frame(Arc<NightFrame>),
    Series(Arc<NightSeries>),
    Failed(String),
}

#[derive(Default)]
pub struct NightState {
    evaluators: Evaluators,
    frame: Option<Arc<NightFrame>>,
    grid: Option<SampleGrid>,
    columns: [Option<(ModelChoice, Column)>; Component::COUNT],
}

type Column = Vec<Option<Contribution>>;

/// Sample instants with the target already resolved, valid for one pointing.
struct SampleGrid {
    site: Site,
    date: NaiveDate,
    pointing: Pointing,
    /// Run index, instant and direction; no direction below the horizon.
    points: Vec<(usize, DateTime<Utc>, Option<nsb::Target>)>,
    track: Vec<TrackPoint>,
}

pub fn run(
    state: &mut NightState,
    request: SeriesKey,
    job: &Job<'_, SeriesKey, NightUpdate>,
) -> Result<(), String> {
    let frame = state.frame(&request)?;
    job.publish(NightUpdate::Frame(Arc::clone(&frame)));
    if job.superseded() {
        return Ok(());
    }
    let series = match state.series(&request, &frame, job) {
        Ok(series) => series,
        Err(Stop::Superseded) => return Ok(()),
        Err(Stop::Failed(message)) => return Err(message),
    };
    job.publish(NightUpdate::Series(Arc::new(series)));
    Ok(())
}

impl NightState {
    fn frame(&mut self, key: &SeriesKey) -> Result<Arc<NightFrame>, String> {
        if let Some(frame) = &self.frame {
            if frame.site == key.site && frame.date == key.date {
                return Ok(Arc::clone(frame));
            }
        }
        let frame = Arc::new(NightFrame::compute(&key.site, key.date)?);
        self.frame = Some(Arc::clone(&frame));
        Ok(frame)
    }

    fn series(
        &mut self,
        key: &SeriesKey,
        frame: &NightFrame,
        job: &Job<'_, SeriesKey, NightUpdate>,
    ) -> Result<NightSeries, Stop> {
        self.prepare_grid(key, frame)?;
        let mut info = [const { None }; Component::COUNT];
        for component in Component::ALL.into_iter().filter(|c| c.available()) {
            let evaluator = self.evaluators.get(component, &key.model)?;
            info[component.index()] =
                Some(ComponentInfo::describe(&evaluator, component, &key.site)?);
            self.prepare_column(component, key, &evaluator, job)?;
        }

        let grid = self.grid.as_ref().expect("the grid was just prepared");
        let mut runs: Vec<Vec<Sample>> = vec![Vec::new(); frame.astronomical.len()];
        for (index, (run, time, _)) in grid.points.iter().enumerate() {
            runs[*run].push(Sample {
                time: *time,
                values: std::array::from_fn(|c| {
                    self.columns[c]
                        .as_ref()
                        .and_then(|(_, column)| column[index])
                }),
            });
        }
        let airglow = self.evaluators.get(Component::Airglow, &key.model)?;
        Ok(NightSeries {
            key: key.clone(),
            runs,
            track: grid.track.clone(),
            info,
            solar_flux: SolarFlux::resolve(&airglow, &key.site, frame.middle()),
        })
    }

    fn prepare_grid(&mut self, key: &SeriesKey, frame: &NightFrame) -> Result<(), String> {
        if self.grid.as_ref().is_some_and(|grid| {
            grid.site == key.site && grid.date == key.date && grid.pointing == key.pointing
        }) {
            return Ok(());
        }
        self.columns = [const { None }; Component::COUNT];
        self.grid = None;
        let at = |time| {
            let (alt, az) = key.pointing.alt_az(&key.site, time);
            TrackPoint { time, alt, az }
        };
        // One second inside, so boundary rounding cannot select daytime.
        let inset = Duration::seconds(1);
        let points = frame
            .astronomical
            .iter()
            .enumerate()
            .filter(|(_, span)| span.duration() > inset * 4)
            .flat_map(|(run, span)| {
                Span {
                    start: span.start + inset,
                    end: span.end - inset,
                }
                .steps(SAMPLE_STEP_MINUTES)
                .into_iter()
                .map(move |time| (run, time))
            })
            .map(|(run, time)| {
                let target = (at(time).alt >= 0.0)
                    .then(|| resolve(key.pointing.direction(), &key.site, time))
                    .transpose()?;
                Ok((run, time, target))
            })
            .collect::<Result<_, String>>()?;
        self.grid = Some(SampleGrid {
            site: key.site.clone(),
            date: key.date,
            pointing: key.pointing,
            points,
            track: frame
                .display
                .steps(TRACK_STEP_MINUTES)
                .into_iter()
                .map(at)
                .collect(),
        });
        Ok(())
    }

    fn prepare_column(
        &mut self,
        component: Component,
        key: &SeriesKey,
        evaluator: &NsbEvaluator,
        job: &Job<'_, SeriesKey, NightUpdate>,
    ) -> Result<(), Stop> {
        let scope = key.model.scoped_to(component);
        let slot = &mut self.columns[component.index()];
        if slot.as_ref().is_some_and(|(cached, _)| *cached == scope) {
            return Ok(());
        }
        let grid = self.grid.as_ref().expect("the grid was just prepared");
        let points = &grid.points;
        let column = evaluate_all(points.len(), &|| job.superseded(), |index| {
            let (_, time, target) = points[index];
            target.map_or(Ok(None), |target| {
                contribution(evaluator, component, &key.site, time, target)
            })
        })?;
        *slot = Some((scope, column));
        Ok(())
    }
}

pub(super) fn whole_day(site: &Site, date: NaiveDate) -> Span {
    let start = site.noon_before_night(date);
    Span {
        start,
        end: start + Duration::hours(24),
    }
}

fn to_mjd(time: DateTime<Utc>) -> ModifiedJulianDate {
    ModifiedJulianDate::from(library_time(time).to::<TT>().to::<MJD>())
}

pub(super) fn to_utc(time: Time<UTC>) -> Result<DateTime<Utc>, String> {
    time.to_chrono()
        .ok_or_else(|| "a period boundary cannot be shown as a calendar date".into())
}
