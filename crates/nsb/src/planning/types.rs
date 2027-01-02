// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
use crate::components::airglow;
use crate::components::moonlight::Moonlight;
use crate::components::starlight::StarlightPlace;
use crate::evaluator::{ComponentMask, NsbEvaluator, Observer, TargetDirection};
use crate::site::air_column::AirColumn;
use crate::units::angular::Degrees;
use crate::units::radiometry::PhotonsPerSquareCentimeterNanosecondSteradian as BandPhotonRadiance;
use siderust::time::{Interval as TimePeriod, ModifiedJulianDate};
use std::sync::Arc;
use tempoch::{Period, UTC};

#[cfg_attr(feature = "python", pyo3::pyclass(frozen, module = "nsb"))]
#[derive(Debug, Clone)]
/// Inputs for a below-threshold observing-window search.
///
/// Construct with [`Self::new`] and the `with_*` builders. The struct is
/// `#[non_exhaustive]` so additional filters can be added without breaking
/// external struct literals.
#[non_exhaustive]
pub struct ThresholdQuery {
    /// Ground observer.
    pub observer: Observer,
    /// Target direction. Equatorial targets keep a fixed celestial footprint;
    /// horizontal targets keep fixed Alt/Az and resolve per sample time.
    pub target: TargetDirection,
    /// Inclusive search extent in UTC.
    pub window: Period<UTC>,
    /// Maximum accepted integrated radiance.
    pub threshold: BandPhotonRadiance,
    /// Components to compose.
    pub components: ComponentMask,
    /// Optional maximum Sun altitude pre-filter.
    pub sun_altitude_ceiling: Option<Degrees>,
    /// Optional minimum target altitude pre-filter.
    pub target_altitude_floor: Option<Degrees>,
}

impl ThresholdQuery {
    /// Default astronomical-night Sun-altitude ceiling.
    pub const DEFAULT_SUN_ALTITUDE_CEILING: Degrees = Degrees::new(-18.0);
    /// Default target-above-horizon altitude floor.
    pub const DEFAULT_TARGET_ALTITUDE_FLOOR: Degrees = Degrees::new(0.0);

    /// Window search with production-safe default components and night/horizon filters.
    ///
    /// `target` accepts a mean-J2000 [`crate::Target`], a geometric
    /// [`crate::HorizontalTarget`], or a [`TargetDirection`].
    pub fn new(
        observer: Observer,
        target: impl Into<TargetDirection>,
        window: Period<UTC>,
        threshold: BandPhotonRadiance,
    ) -> Self {
        Self {
            observer,
            target: target.into(),
            window,
            threshold,
            components: ComponentMask::ALL,
            sun_altitude_ceiling: Some(Self::DEFAULT_SUN_ALTITUDE_CEILING),
            target_altitude_floor: Some(Self::DEFAULT_TARGET_ALTITUDE_FLOOR),
        }
    }

    /// Whether this search can look where airglow is extrapolated: airglow is selected
    /// and the target floor, if any, lies below 30° of altitude.
    ///
    /// It says nothing about the periods that a search finds. See
    /// [`AirglowZenithDomainDiagnostic`](crate::components::airglow::AirglowZenithDomainDiagnostic).
    pub fn may_extrapolate_airglow(&self) -> bool {
        let lowest_fitted =
            Degrees::new(90.0) - airglow::AirglowZenithDomainDiagnostic::FIT_MAX_ZENITH_DISTANCE;
        self.components.contains(ComponentMask::AIRGLOW)
            && self
                .target_altitude_floor
                .is_none_or(|floor| floor < lowest_fitted)
    }

    /// Restrict or expand the composed contributors.
    pub fn with_components(mut self, components: ComponentMask) -> Self {
        self.components = components;
        self
    }

    /// Replace or clear the optional Sun-altitude pre-filter.
    pub fn with_sun_altitude_ceiling(mut self, sun_altitude_ceiling: Option<Degrees>) -> Self {
        self.sun_altitude_ceiling = sun_altitude_ceiling;
        self
    }

    /// Replace or clear the optional target-altitude pre-filter.
    pub fn with_target_altitude_floor(mut self, target_altitude_floor: Option<Degrees>) -> Self {
        self.target_altitude_floor = target_altitude_floor;
        self
    }
}

/// Reusable target-independent preparation for searches at one site and time window.
///
/// Create this with [`NsbEvaluator::prepare_site_window_context`](crate::NsbEvaluator::prepare_site_window_context)
/// and reuse it for queries that differ only in target, target-altitude floor,
/// or radiance threshold. The evaluator that made it and its clones accept it.
/// Another evaluator, or other site/window/component settings, is an error.
/// Recreate the context after refreshing Tempoch time data. The active time-data
/// bundle must remain fixed during a query; observed changes fail explicitly.
#[derive(Clone)]
pub struct SiteWindowContext {
    pub(crate) evaluator: NsbEvaluator,
    pub(crate) time_data: tempoch::TimeDataStatus,
    pub(crate) ephemeris: Arc<super::ephemeris::WindowEphemeris>,
    pub(crate) observer: Observer,
    pub(crate) window: Period<UTC>,
    pub(crate) components: ComponentMask,
    pub(crate) sun_altitude_ceiling: Option<Degrees>,
    pub(crate) tt_window: TimePeriod<ModifiedJulianDate>,
    pub(crate) sun_filter_periods: Arc<[TimePeriod<ModifiedJulianDate>]>,
    /// Nights with airglow, whose edges cut the search. `None` when no airglow is
    /// selected, or when the ceiling of the Sun leaves only nights.
    pub(crate) night_periods: Option<Arc<[TimePeriod<ModifiedJulianDate>]>>,
    pub(crate) air: Arc<AirColumn>,
    pub(crate) airglow_model: Option<airglow::Airglow>,
    pub(crate) solar_activity_cache: Option<crate::solar_activity::SolarActivityValueCache>,
    pub(crate) moonlight: Option<Moonlight>,
    /// When the Moon is up, for moonlight. Its edges cut the search.
    pub(crate) moon_visible_periods: Option<Arc<[TimePeriod<ModifiedJulianDate>]>>,
}

impl std::fmt::Debug for SiteWindowContext {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SiteWindowContext")
            .field("observer", &self.observer)
            .field("window", &self.window)
            .field("components", &self.components)
            .field("sun_altitude_ceiling", &self.sun_altitude_ceiling)
            .field("sun_filter_periods", &self.sun_filter_periods.len())
            .field(
                "night_periods",
                &self.night_periods.as_ref().map(|p| p.len()),
            )
            .field(
                "moon_visible_periods",
                &self.moon_visible_periods.as_ref().map(|p| p.len()),
            )
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone)]
/// Result of a below-threshold window search.
#[non_exhaustive]
pub struct ThresholdQueryResult {
    /// Threshold used by the search.
    pub threshold: BandPhotonRadiance,
    /// UTC periods satisfying the filters and the selected search contract.
    /// Adaptive methods assume the piecewise physical signal is numerically
    /// resolved; certified methods require interval certificates for all time.
    pub periods: Vec<Period<UTC>>,
}

/// Starlight contribution prepared for threshold sampling.
///
/// Equatorial targets keep a constant Galactic HEALPix footprint, so the map is
/// read once. Without atmospheric propagation that value is the contribution;
/// with it, the contribution follows the target's altitude. Horizontal targets
/// sweep the map as Earth rotates; radiance must be looked up after resolving
/// the instantaneous equatorial direction. Certified search only admits the
/// constant case.
#[derive(Debug, Clone)]
pub(crate) enum PreparedStarlight {
    /// Component not selected.
    Disabled,
    /// Fixed celestial target without propagation — one scalar for the whole search.
    Constant(BandPhotonRadiance),
    /// Fixed celestial target — one map value, propagated at each sample time.
    Propagated {
        source: BandPhotonRadiance,
        place: StarlightPlace,
    },
    /// Fixed horizontal pointing — resolve and look up at each sample time, and
    /// propagate when there is air.
    Dynamic { place: Option<StarlightPlace> },
}

#[derive(Debug, Clone)]
pub(crate) struct PreparedThresholdQuery {
    pub(crate) ephemeris: Arc<super::ephemeris::WindowEphemeris>,
    pub(crate) observer: Observer,
    pub(crate) target: TargetDirection,
    pub(crate) components: ComponentMask,
    pub(crate) starlight: PreparedStarlight,
    pub(crate) tt_window: TimePeriod<ModifiedJulianDate>,
    pub(crate) night_periods: Option<Arc<[TimePeriod<ModifiedJulianDate>]>>,
    pub(crate) candidate_windows: Vec<TimePeriod<ModifiedJulianDate>>,
    pub(crate) air: Arc<AirColumn>,
    pub(crate) airglow_model: Option<airglow::Airglow>,
    pub(crate) solar_activity_cache: Option<crate::solar_activity::SolarActivityValueCache>,
    pub(crate) moonlight: Option<Moonlight>,
    pub(crate) moon_visible_periods: Option<Arc<[TimePeriod<ModifiedJulianDate>]>>,
}
