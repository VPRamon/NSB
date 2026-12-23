// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Every component over the whole sky at one instant.

use super::evaluate::{contribution, evaluate_all, resolve, Evaluators, Stop};
use super::worker::Job;
use crate::ephemeris;
use crate::model::{
    total_radiance, Component, ComponentSet, Contribution, Contributions, ModelChoice, Pointing,
    Site,
};
use chrono::{DateTime, Utc};
use nsb::{NsbEvaluator, Target};
use std::sync::Arc;

/// Rings are evaluated a hair above their nominal altitude, so the horizon and
/// the 30° airglow limit are not lost to rounding in the frame transformation.
const ALTITUDE_NUDGE: f64 = 0.01;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Grid {
    rings: usize,
    sectors: usize,
}

impl Grid {
    fn len(self) -> usize {
        (self.rings + 1) * self.sectors
    }

    /// Fast enough to follow a dragged time cursor.
    const COARSE: Self = Self {
        rings: 9,
        sectors: 24,
    };
    const MEDIUM: Self = Self {
        rings: 30,
        sectors: 72,
    };
    /// Still coarser than the bundled star map, whose pixels span 0.5°.
    const FINE: Self = Self {
        rings: 60,
        sectors: 144,
    };

    fn altitude(self, ring: usize) -> f64 {
        90.0 * ring as f64 / self.rings as f64
    }

    fn azimuth(self, sector: usize) -> f64 {
        360.0 * sector as f64 / self.sectors as f64
    }

    fn evaluated_altitude(self, ring: usize) -> f64 {
        (self.altitude(ring) + ALTITUDE_NUDGE).min(90.0 - ALTITUDE_NUDGE)
    }
}

type Layer = Arc<Vec<Option<Contribution>>>;

/// Radiance of each component on an altitude/azimuth grid.
#[derive(Debug, Clone)]
pub struct SkyDome {
    grid: Grid,
    layers: [Layer; Component::COUNT],
}

impl SkyDome {
    /// Number of altitude steps between horizon and zenith.
    pub fn rings(&self) -> usize {
        self.grid.rings
    }

    /// False for the quick preview shown while the full grid is computed.
    pub fn is_fine(&self) -> bool {
        self.grid == Grid::FINE
    }

    pub fn sectors(&self) -> usize {
        self.grid.sectors
    }

    /// Altitude in degrees of ring `0..=rings()`, horizon first.
    pub fn altitude(&self, ring: usize) -> f64 {
        self.grid.altitude(ring)
    }

    pub fn azimuth(&self, sector: usize) -> f64 {
        self.grid.azimuth(sector)
    }

    fn contributions(&self, ring: usize, sector: usize) -> Contributions {
        let index = ring * self.grid.sectors + sector % self.grid.sectors;
        std::array::from_fn(|component| self.layers[component][index])
    }

    /// Total at a grid vertex; `sector` wraps around.
    pub fn total(&self, ring: usize, sector: usize, enabled: ComponentSet) -> Option<f64> {
        total_radiance(&self.contributions(ring, sector), enabled)
    }

    /// Total at any direction, bilinear between vertices.
    pub fn total_at(&self, alt: f64, az: f64, enabled: ComponentSet) -> Option<f64> {
        if !(0.0..=90.0).contains(&alt) {
            return None;
        }
        let y = alt / 90.0 * self.grid.rings as f64;
        let x = az.rem_euclid(360.0) / 360.0 * self.grid.sectors as f64;
        let ring = (y as usize).min(self.grid.rings - 1);
        let sector = x as usize;
        let (fy, fx) = (y - ring as f64, x - sector as f64);
        let low = self.total(ring, sector, enabled)? * (1.0 - fx)
            + self.total(ring, sector + 1, enabled)? * fx;
        let high = self.total(ring + 1, sector, enabled)? * (1.0 - fx)
            + self.total(ring + 1, sector + 1, enabled)? * fx;
        Some(low * (1.0 - fy) + high * fy)
    }

    /// Every evaluable total, in increasing order.
    pub fn sorted_totals(&self, enabled: ComponentSet) -> Vec<f64> {
        let mut totals: Vec<f64> = (0..=self.grid.rings)
            .flat_map(|ring| (0..self.grid.sectors).map(move |sector| (ring, sector)))
            .filter_map(|(ring, sector)| self.total(ring, sector, enabled))
            .collect();
        totals.sort_by(f64::total_cmp);
        totals
    }
}

/// What the sky worker is asked to show.
#[derive(Debug, Clone, PartialEq)]
pub struct SkyRequest {
    pub site: Site,
    pub time: DateTime<Utc>,
    pub pointing: Pointing,
    pub model: ModelChoice,
}

/// The sky and the exact target values for one request.
///
/// Both are empty outside astronomical night: the library has no twilight or
/// daylight component, so its sum would not describe the real sky there.
#[derive(Debug, Clone)]
pub struct SkyView {
    pub request: SkyRequest,
    pub target: Contributions,
    pub dome: Option<SkyDome>,
}

#[derive(Debug, Clone)]
pub enum SkyUpdate {
    View(Arc<SkyView>),
    Failed(String),
}

#[derive(Default)]
pub struct SkyState {
    evaluators: Evaluators,
    instant: Option<(Site, DateTime<Utc>)>,
    directions: Vec<(Grid, Arc<Vec<Target>>)>,
    layers: Vec<CachedLayer>,
}

struct CachedLayer {
    component: Component,
    scope: ModelChoice,
    grid: Grid,
    layer: Layer,
}

pub fn run(
    state: &mut SkyState,
    request: SkyRequest,
    job: &Job<'_, SkyRequest, SkyUpdate>,
) -> Result<(), String> {
    match show(state, request, job) {
        Ok(()) | Err(Stop::Superseded) => Ok(()),
        Err(Stop::Failed(message)) => Err(message),
    }
}

fn show(
    state: &mut SkyState,
    request: SkyRequest,
    job: &Job<'_, SkyRequest, SkyUpdate>,
) -> Result<(), Stop> {
    let publish = |target, dome| {
        job.publish(SkyUpdate::View(Arc::new(SkyView {
            request: request.clone(),
            target,
            dome,
        })));
    };
    if !ephemeris::is_astronomical_night(&request.site, request.time) {
        publish([None; Component::COUNT], None);
        return Ok(());
    }
    state.enter_instant(&request);
    let target = state.target(&request)?;
    for grid in [Grid::COARSE, Grid::MEDIUM, Grid::FINE] {
        if grid != Grid::FINE && state.is_cached(&request, Grid::FINE) {
            continue;
        }
        publish(target, Some(state.dome(&request, grid, job)?));
    }
    Ok(())
}

impl SkyState {
    /// Everything cached here is valid for a single place and instant.
    fn enter_instant(&mut self, request: &SkyRequest) {
        let instant = (request.site.clone(), request.time);
        if self.instant.as_ref() != Some(&instant) {
            self.directions.clear();
            self.layers.clear();
            self.instant = Some(instant);
        }
    }

    fn target(&mut self, request: &SkyRequest) -> Result<Contributions, String> {
        let mut values = [None; Component::COUNT];
        if request.pointing.alt_az(&request.site, request.time).0 < 0.0 {
            return Ok(values);
        }
        let target = resolve(request.pointing.direction(), &request.site, request.time)?;
        for component in Component::ALL.into_iter().filter(|c| c.available()) {
            let evaluator = self.evaluators.get(component, &request.model)?;
            values[component.index()] =
                contribution(&evaluator, component, &request.site, request.time, target)?;
        }
        Ok(values)
    }

    fn is_cached(&self, request: &SkyRequest, grid: Grid) -> bool {
        Component::ALL
            .into_iter()
            .all(|component| self.cached(component, &request.model, grid).is_some())
    }

    fn cached(&self, component: Component, model: &ModelChoice, grid: Grid) -> Option<&Layer> {
        let scope = model.scoped_to(component);
        self.layers
            .iter()
            .find(|c| c.component == component && c.grid == grid && c.scope == scope)
            .map(|c| &c.layer)
    }

    fn dome(
        &mut self,
        request: &SkyRequest,
        grid: Grid,
        job: &Job<'_, SkyRequest, SkyUpdate>,
    ) -> Result<SkyDome, Stop> {
        let mut layers = Vec::with_capacity(Component::COUNT);
        for component in Component::ALL {
            layers.push(match self.cached(component, &request.model, grid) {
                Some(layer) => Arc::clone(layer),
                None => self.compute_layer(component, request, grid, job)?,
            });
        }
        let layers = layers
            .try_into()
            .expect("one layer was pushed for every component");
        Ok(SkyDome { grid, layers })
    }

    fn compute_layer(
        &mut self,
        component: Component,
        request: &SkyRequest,
        grid: Grid,
        job: &Job<'_, SkyRequest, SkyUpdate>,
    ) -> Result<Layer, Stop> {
        let layer = if component.available() {
            let evaluator = self.evaluators.get(component, &request.model)?;
            let directions = self.directions(request, grid, job)?;
            evaluate_layer(&evaluator, component, request, grid, &directions, job)?
        } else {
            vec![None; grid.len()]
        };
        let layer = Arc::new(layer);
        // A slider drag must not accumulate one layer per intermediate value.
        self.layers
            .retain(|c| c.component != component || c.grid != grid);
        self.layers.push(CachedLayer {
            component,
            scope: request.model.scoped_to(component),
            grid,
            layer: Arc::clone(&layer),
        });
        Ok(layer)
    }

    fn directions(
        &mut self,
        request: &SkyRequest,
        grid: Grid,
        job: &Job<'_, SkyRequest, SkyUpdate>,
    ) -> Result<Arc<Vec<Target>>, Stop> {
        if let Some((_, directions)) = self.directions.iter().find(|(cached, _)| *cached == grid) {
            return Ok(Arc::clone(directions));
        }
        let directions = evaluate_all(grid.len(), &|| gives_way(grid, job), |index| {
            let pointing = Pointing::Horizontal {
                alt: grid.evaluated_altitude(index / grid.sectors),
                az: grid.azimuth(index % grid.sectors),
            };
            resolve(pointing.direction(), &request.site, request.time)
        })?;
        let directions = Arc::new(directions);
        self.directions.push((grid, Arc::clone(&directions)));
        Ok(directions)
    }
}

/// The preview always completes: while the time cursor is dragged, newer work
/// is waiting all the time and the sky would otherwise freeze.
fn gives_way(grid: Grid, job: &Job<'_, SkyRequest, SkyUpdate>) -> bool {
    grid != Grid::COARSE && job.superseded()
}

fn evaluate_layer(
    evaluator: &NsbEvaluator,
    component: Component,
    request: &SkyRequest,
    grid: Grid,
    directions: &[Target],
    job: &Job<'_, SkyRequest, SkyUpdate>,
) -> Result<Vec<Option<Contribution>>, Stop> {
    let evaluate = |index: usize| {
        contribution(
            evaluator,
            component,
            &request.site,
            request.time,
            directions[index],
        )
    };
    if component == Component::Airglow {
        // Airglow depends on the zenith angle alone at a fixed place and
        // instant, and costs far more than the others: one azimuth is enough.
        let rings = evaluate_all(grid.rings + 1, &|| gives_way(grid, job), |ring| {
            evaluate(ring * grid.sectors)
        })?;
        return Ok(rings
            .into_iter()
            .flat_map(|value| std::iter::repeat_n(value, grid.sectors))
            .collect());
    }
    evaluate_all(grid.len(), &|| gives_way(grid, job), evaluate)
}
