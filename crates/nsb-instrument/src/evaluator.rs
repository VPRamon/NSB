// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Photon rates of every pixel for one pointing.

use crate::bandpass::{Bandpass, Bin};
use crate::field::{horizontal, Field, Radiances, StarAir};
use crate::{invalid, optics::Optics, Camera, InstrumentError, Result};
use nsb::units::angular::Degrees;
use nsb::units::{length::Nanometers, qtty::Hertzs};
use nsb::{
    ComponentMask, GroundStarlight, HorizontalTarget, NsbComponentDescriptor, NsbEvaluator,
    PointQuery, StarlightExtinction, TargetDirection,
};
use rayon::prelude::*;
use siderust::event::horizontal::star_horizontal;
use tempoch::{JD, TT};

/// Resolution of the integrals over wavelength and over the sky.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sampling {
    /// Widest spectral bin. The efficiency is averaged inside each bin, so an
    /// airglow line away from the centre is weighted slightly wrong: up to about
    /// 0.3 % of the airglow with the default 5 nm, and 0.005 % with 1 nm.
    pub bin_width: Nanometers,
    /// Distance between the sky directions that are evaluated. Radiance is
    /// interpolated between them. Each takes one evaluation per spectral bin.
    /// The star map is not interpolated: it is read at every ray of the optics.
    pub grid_spacing: Degrees,
}

impl Default for Sampling {
    fn default() -> Self {
        Self {
            bin_width: Nanometers::new(5.0),
            grid_spacing: Degrees::new(1.0),
        }
    }
}

/// Photon rates of one sky component in one pixel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PixelComponent {
    /// Component name, as in `nsb`.
    pub name: &'static str,
    /// Photons that reach the pixel within the limits of the bandpass.
    pub incident: Hertzs,
    /// Photons that are detected, after the efficiency.
    pub detected: Hertzs,
}

/// Photon rates of one pixel.
#[derive(Debug, Clone, PartialEq)]
pub struct PixelSignal {
    /// Sum of [`PixelComponent::incident`] over the selected components.
    pub incident: Hertzs,
    /// Sum of [`PixelComponent::detected`] over the selected components.
    pub detected: Hertzs,
    /// Contribution of each selected component.
    pub components: Vec<PixelComponent>,
}

/// Photon rates of a camera for one pointing.
#[derive(Debug, Clone)]
pub struct CameraSignal {
    /// One entry per pixel, in the order of [`Camera::pixels`].
    pub pixels: Vec<PixelSignal>,
    /// Altitude and azimuth of the telescope axis.
    pub pointing: HorizontalTarget,
    /// Provenance and maturity of the sky components in the band of the bandpass.
    pub sky: Vec<NsbComponentDescriptor>,
}

/// A telescope camera under the sky of an [`NsbEvaluator`].
pub struct InstrumentEvaluator<O> {
    sky: NsbEvaluator,
    /// The same sky without air over the stars, to read the map itself.
    above: NsbEvaluator,
    camera: Camera,
    optics: O,
    bandpass: Bandpass,
    sampling: Sampling,
}

impl<O: Optics> InstrumentEvaluator<O> {
    /// Join a sky model and an instrument, with the default [`Sampling`].
    ///
    /// # Errors
    /// Fails when the bandpass leaves 300–650 nm, where the sky is not known.
    /// [`Bandpass::clipped_to_model`] cuts it and reports the loss.
    pub fn new(sky: NsbEvaluator, camera: Camera, optics: O, bandpass: Bandpass) -> Result<Self> {
        if !bandpass.inside_model() {
            return invalid("the bandpass leaves 300–650 nm; see Bandpass::clipped_to_model");
        }
        let config = sky.config().clone();
        let above = config.with_starlight_extinction(StarlightExtinction::None);
        Ok(Self {
            above: NsbEvaluator::with_config(above)?,
            sky,
            camera,
            optics,
            bandpass,
            sampling: Sampling::default(),
        })
    }

    /// Change the resolution of the integrals.
    ///
    /// # Errors
    /// Fails unless the bin width is at least 0.01 nm and the grid spacing is
    /// between 0 and 10 degrees.
    pub fn with_sampling(mut self, sampling: Sampling) -> Result<Self> {
        let (width, spacing) = (sampling.bin_width.value(), sampling.grid_spacing.value());
        if !width.is_finite() || width < 0.01 {
            return invalid("the spectral bin width must be at least 0.01 nm");
        }
        if !(spacing > 0.0 && spacing <= 10.0) {
            return invalid("the grid spacing must be between 0 and 10 degrees");
        }
        self.sampling = sampling;
        Ok(self)
    }

    /// Camera given to [`Self::new`].
    pub fn camera(&self) -> &Camera {
        &self.camera
    }

    /// Photon rates of every pixel with the telescope axis on `query.target`.
    ///
    /// The camera keeps its vertical axis towards the zenith, as on an
    /// altitude-azimuth mount, plus [`Camera::with_rotation`].
    ///
    /// # Errors
    /// Fails when a pixel, or a grid direction around it, reaches the horizon, or
    /// when `nsb` has no spectrum for a selected component. Starlight needs
    /// [`nsb::NsbModelConfig::with_starlight_spectrum`], because its map has no
    /// colour, and [`PointQuery::new`] selects it.
    pub fn evaluate(&self, query: &PointQuery) -> Result<CameraSignal> {
        let mut sky = self
            .sky
            .describe_components(query.observer, query.components)?;
        let axis = pointing(query)?;
        let axis_radians = [axis.alt(), axis.az()].map(|angle| angle.value().to_radians());
        let rays = self
            .camera
            .pixels()
            .iter()
            .map(|pixel| self.optics.rays(&self.camera, pixel))
            .collect::<Result<Vec<_>>>()?;
        let bins = self.bandpass.bins(self.sampling.bin_width.value());
        let spacing = self.sampling.grid_spacing.value().to_radians();
        let field = Field::new(rays, spacing)?;
        let on_sky = |direction| horizontal(axis_radians, direction).map(f64::to_degrees);
        let directions: Vec<_> = field.directions().into_iter().map(on_sky).collect();
        // The horizon is a straight line in the tangent plane, so a pixel is above
        // it when its corners are.
        let pixels = self.camera.pixels().iter();
        let corners = pixels.flat_map(|pixel| self.camera.outline(pixel));
        let lowest = corners
            .map(on_sky)
            .chain(directions.iter().copied())
            .map(|[altitude, _]| altitude)
            .fold(f64::INFINITY, f64::min);
        if lowest <= 0.0 {
            return Err(InstrumentError::BelowHorizon(lowest));
        }
        let (model, above) = (&self.sky, &self.above);
        // A band has its own assumptions, and only an evaluation knows which solar
        // activity it used.
        let (lower, upper) = (bins[0].lower, bins[bins.len() - 1].upper);
        let somewhere = towards(query, directions[0]);
        let band = model.integrate_band_components(&somewhere, lower, upper)?;
        for (described, evaluated) in sky.iter_mut().zip(band.components) {
            described.metadata = evaluated.metadata;
        }
        let stars = query.components.contains(ComponentMask::STARLIGHT);
        let starlight = |bin: &Bin| {
            let (site, time) = (query.observer, query.time);
            let band = model.starlight_band_propagation(site, time, bin.lower, bin.upper)?;
            Ok((band, bin.efficiency))
        };
        let bands = bins.par_iter().filter(|_| stars).map(starlight);
        let bands = bands.collect::<Result<Vec<_>>>()?;
        let air = directions
            .par_iter()
            .filter(|_| stars)
            .map(|&direction| star_air(&bands, direction))
            .collect::<Result<Vec<_>>>()?;
        let smooth = query
            .clone()
            .with_components(without_stars(query.components));
        let radiances = directions
            .par_iter()
            .map(|&direction| radiances(model, &towards(&smooth, direction), &bins))
            .collect::<Result<Vec<_>>>()?;
        let mut signals = field.integrate(&radiances);
        if stars {
            let query = query.clone().with_components(ComponentMask::STARLIGHT);
            let map = |direction| {
                let sky = above.evaluate(&towards(&query, on_sky(direction)))?;
                Ok(sky.integrated.value())
            };
            for (signal, stars) in signals.iter_mut().zip(field.integrate_stars(&air, map)?) {
                // Same order as `nsb`: zodiacal light goes first.
                let place = signal.iter().take_while(|(name, _)| *name == "zodiacal");
                signal.insert(place.count(), ("starlight", stars));
            }
        }
        Ok(CameraSignal {
            pixels: signals.iter().map(pixel_signal).collect(),
            pointing: axis,
            sky,
        })
    }
}

fn without_stars(components: ComponentMask) -> ComponentMask {
    [
        ComponentMask::ZODIACAL,
        ComponentMask::AIRGLOW,
        ComponentMask::MOON,
    ]
    .into_iter()
    .filter(|&component| components.contains(component))
    .fold(ComponentMask::empty(), ComponentMask::union)
}

fn towards(query: &PointQuery, [alt, az]: [f64; 2]) -> PointQuery {
    let mut query = query.clone();
    query.target = HorizontalTarget::new(Degrees::new(alt), Degrees::new(az)).into();
    query
}

/// What the air and the efficiency of each band do to starlight seen in one direction.
fn star_air(bands: &[(GroundStarlight, f64)], [alt, az]: [f64; 2]) -> Result<StarAir> {
    let direction = HorizontalTarget::new(Degrees::new(alt), Degrees::new(az));
    let mut air = StarAir::default();
    for (band, efficiency) in bands {
        let band = band.towards(direction)?;
        for (i, efficiency) in [1.0, *efficiency].into_iter().enumerate() {
            air.direct[i] += band.direct.value() * efficiency;
            air.scattered[i] += band.scattered.value() * efficiency;
        }
    }
    Ok(air)
}

/// Radiance of each component in one direction, before and after detection.
fn radiances(sky: &NsbEvaluator, query: &PointQuery, bins: &[Bin]) -> Result<Radiances> {
    let mut totals = Radiances::new();
    for bin in bins {
        let band = sky.integrate_band_components(query, bin.lower, bin.upper)?;
        if totals.is_empty() {
            totals = band.components.iter().map(|c| (c.name, [0.0; 2])).collect();
        }
        for ((_, total), component) in totals.iter_mut().zip(&band.components) {
            let radiance = component.integrated.value();
            total[0] += radiance;
            total[1] += radiance * bin.efficiency;
        }
    }
    Ok(totals)
}

/// Convert photons per nanosecond into rates and add the components.
fn pixel_signal(total: &Radiances) -> PixelSignal {
    let components: Vec<_> = total
        .iter()
        .map(|&(name, per_ns)| {
            let [incident, detected] = per_ns.map(|rate| Hertzs::new(rate * 1e9));
            PixelComponent {
                name,
                incident,
                detected,
            }
        })
        .collect();
    let sum = |rate: fn(&PixelComponent) -> Hertzs| {
        Hertzs::new(components.iter().map(|c| rate(c).value()).sum())
    };
    PixelSignal {
        incident: sum(|c| c.incident),
        detected: sum(|c| c.detected),
        components,
    }
}

fn pointing(query: &PointQuery) -> Result<HorizontalTarget> {
    match query.target {
        TargetDirection::Horizontal(direction) => Ok(direction),
        TargetDirection::Equatorial(_) => {
            // `nsb` checks the coordinates and the time; `star_horizontal` does not.
            let target = query.target.resolve(query.observer, query.time)?;
            Ok(star_horizontal(
                target.ra(),
                target.dec(),
                &query.observer,
                query.time.to::<TT>().to::<JD>(),
            ))
        }
        _ => invalid("this kind of target has no known direction in the camera"),
    }
}
