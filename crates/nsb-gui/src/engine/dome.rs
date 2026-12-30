// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Every component over the whole sky at one instant.

use super::evaluate::{evaluate_all, ComponentSky, Evaluators, Stop};
use super::stars::{SkyRaster, StarImage};
use super::worker::Job;
use crate::ephemeris;
use crate::model::{Component, ComponentSet, Contributions, ModelChoice, Pointing, Site};
use chrono::{DateTime, Utc};
use rayon::prelude::*;
use std::sync::Arc;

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
    /// Ample for zodiacal light, airglow and moonlight, which vary smoothly.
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
}

type Layer = Arc<Vec<Option<f64>>>;

/// Radiance of each component over the sky.
#[derive(Debug, Clone)]
pub struct SkyDome {
    grid: Grid,
    /// The smooth components, on the altitude/azimuth grid.
    layers: [Option<Layer>; Component::COUNT],
    stars: Option<Arc<StarImage>>,
}

impl SkyDome {
    /// False for the quick preview shown while the full grid is computed.
    pub fn is_fine(&self) -> bool {
        self.grid == Grid::FINE
    }

    /// True when both hold the very same values, not merely equal ones.
    pub fn shares_values_with(&self, other: &Self) -> bool {
        fn same<T>(a: &Option<Arc<T>>, b: &Option<Arc<T>>) -> bool {
            match (a, b) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
        }
        same(&self.stars, &other.stars)
            && self
                .layers
                .iter()
                .zip(&other.layers)
                .all(|(a, b)| same(a, b))
    }

    /// Sum of the enabled smooth components at every grid vertex.
    fn smooth(&self, enabled: ComponentSet) -> SmoothSky {
        let layers: Vec<_> = enabled
            .iter()
            .filter(|component| *component != Component::Starlight)
            .map(|component| self.layers[component.index()].as_deref())
            .collect();
        let vertex = |index: usize| {
            layers.iter().try_fold(0.0, |sum, layer| {
                layer
                    .and_then(|values| values[index])
                    .map(|radiance| sum + radiance)
            })
        };
        SmoothSky {
            grid: self.grid,
            totals: (0..self.grid.len()).map(vertex).collect(),
        }
    }

    /// Lowest altitude at which every enabled component is defined.
    pub fn lowest_altitude(&self, enabled: ComponentSet) -> Option<f64> {
        let smooth = self.smooth(enabled);
        (0..=self.grid.rings)
            .find(|ring| smooth.totals[ring * self.grid.sectors].is_some())
            .map(|ring| self.grid.altitude(ring))
    }

    /// Total in any direction, as drawn.
    pub fn total_at(&self, alt: f64, az: f64, enabled: ComponentSet) -> Option<f64> {
        if enabled.is_empty() || !(0.0..=90.0).contains(&alt) {
            return None;
        }
        let smooth = self.smooth(enabled).at(alt, az)?;
        if !enabled.contains(Component::Starlight) {
            return Some(smooth);
        }
        self.stars.as_ref().map(|stars| smooth + stars.at(alt, az))
    }

    /// Total at every [`SkyRaster`] pixel, row by row; NaN where not defined.
    pub fn picture(&self, enabled: ComponentSet) -> Vec<f32> {
        const SIZE: usize = SkyRaster::SIZE;
        let mut picture = vec![f32::NAN; SIZE * SIZE];
        let with_stars = enabled.contains(Component::Starlight);
        if enabled.is_empty() || (with_stars && self.stars.is_none()) {
            return picture;
        }
        let smooth = self.smooth(enabled);
        let stars = self.stars.as_ref().filter(|_| with_stars);
        picture
            .par_chunks_mut(SIZE)
            .enumerate()
            .for_each(|(row, pixels)| {
                let stars = stars.map(|stars| stars.row(row));
                for (column, pixel) in pixels.iter_mut().enumerate() {
                    let total =
                        SkyRaster::direction(row, column).and_then(|(alt, az)| smooth.at(alt, az));
                    if let Some(total) = total {
                        *pixel = total as f32 + stars.map_or(0.0, |stars| stars[column]);
                    }
                }
            });
        picture
    }
}

struct SmoothSky {
    grid: Grid,
    totals: Vec<Option<f64>>,
}

impl SmoothSky {
    /// Bilinear between vertices; `None` if any of them is not defined.
    fn at(&self, alt: f64, az: f64) -> Option<f64> {
        let Grid { rings, sectors } = self.grid;
        let y = alt / 90.0 * rings as f64;
        let x = az.rem_euclid(360.0) / 360.0 * sectors as f64;
        let ring = (y as usize).min(rings - 1);
        let sector = x as usize;
        let (fy, fx) = (y - ring as f64, x - sector as f64);
        let total = |ring: usize, sector: usize| self.totals[ring * sectors + sector % sectors];
        let low = total(ring, sector)? * (1.0 - fx) + total(ring, sector + 1)? * fx;
        let high = total(ring + 1, sector)? * (1.0 - fx) + total(ring + 1, sector + 1)? * fx;
        Some(low * (1.0 - fy) + high * fy)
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
/// Both are empty outside astronomical night: the application does not use the twilight
/// component, so the sum would not describe the real sky there.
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
    layers: Vec<CachedLayer>,
    /// With the scope of the model it was computed for.
    stars: Option<(ModelChoice, Arc<StarImage>)>,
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
    for grid in [Grid::COARSE, Grid::FINE] {
        if grid == Grid::COARSE && state.is_cached(&request, Grid::FINE) {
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
            self.layers.clear();
            self.stars = None;
            self.instant = Some(instant);
        }
    }

    fn target(&mut self, request: &SkyRequest) -> Result<Contributions, String> {
        let mut values = [None; Component::COUNT];
        if request.pointing.alt_az(&request.site, request.time).0 < 0.0 {
            return Ok(values);
        }
        for component in Component::ALL.into_iter().filter(|c| c.available()) {
            let evaluator = self.evaluators.get(component, &request.model)?;
            let sky = ComponentSky::new(&evaluator, component, &request.site, request.time)?;
            values[component.index()] = sky.contribution(request.pointing.direction())?;
        }
        Ok(values)
    }

    fn is_cached(&self, request: &SkyRequest, grid: Grid) -> bool {
        smooth_components().all(|component| self.cached(component, &request.model, grid).is_some())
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
        let stars = self.stars(request, grid, job)?;
        let mut layers = [const { None }; Component::COUNT];
        for component in smooth_components() {
            layers[component.index()] = Some(match self.cached(component, &request.model, grid) {
                Some(layer) => Arc::clone(layer),
                None => self.compute_layer(component, request, grid, job)?,
            });
        }
        Ok(SkyDome {
            grid,
            layers,
            stars,
        })
    }

    /// The grid only tells whether this is the preview, which has half the
    /// resolution.
    fn stars(
        &mut self,
        request: &SkyRequest,
        grid: Grid,
        job: &Job<'_, SkyRequest, SkyUpdate>,
    ) -> Result<Option<Arc<StarImage>>, Stop> {
        let step = if grid == Grid::COARSE { 2 } else { 1 };
        let scope = request.model.scoped_to(Component::Starlight);
        let reusable = self
            .stars
            .as_ref()
            .filter(|(cached, stars)| *cached == scope && stars.step() <= step);
        if let Some((_, stars)) = reusable {
            return Ok(Some(Arc::clone(stars)));
        }
        if !Component::Starlight.available() {
            return Ok(None);
        }
        let evaluator = self.evaluators.get(Component::Starlight, &request.model)?;
        let superseded = || gives_way(grid, job);
        let image = StarImage::compute(&evaluator, &request.site, request.time, step, &superseded)?;
        let image = Arc::new(image);
        self.stars = Some((scope, Arc::clone(&image)));
        Ok(Some(image))
    }

    fn compute_layer(
        &mut self,
        component: Component,
        request: &SkyRequest,
        grid: Grid,
        job: &Job<'_, SkyRequest, SkyUpdate>,
    ) -> Result<Layer, Stop> {
        let evaluator = self.evaluators.get(component, &request.model)?;
        let sky = ComponentSky::new(&evaluator, component, &request.site, request.time)?;
        let rings = evaluate_all(grid.rings + 1, &|| gives_way(grid, job), |ring| {
            (0..grid.sectors)
                .map(|sector| sky.radiance(grid.altitude(ring), grid.azimuth(sector)))
                .collect::<Result<Vec<_>, _>>()
        })?;
        let layer = Arc::new(rings.concat());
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
}

fn smooth_components() -> impl Iterator<Item = Component> {
    Component::ALL
        .into_iter()
        .filter(|component| *component != Component::Starlight && component.available())
}

/// The preview always completes: while the time cursor is dragged, newer work
/// is waiting all the time and the sky would otherwise freeze.
fn gives_way(grid: Grid, job: &Job<'_, SkyRequest, SkyUpdate>) -> bool {
    grid != Grid::COARSE && job.superseded()
}
