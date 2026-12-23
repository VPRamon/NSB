// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Typed description of what the user is looking at.
//!
//! These types are plain values: they compare, copy and hash into cache keys,
//! and convert to the library's query types at the engine boundary.

use chrono::{DateTime, Duration, NaiveDate, Utc};
use nsb::units::SolarFluxUnits;
use nsb::{
    AirglowModel, ComponentMask, HorizontalTarget, MoonlightModel, NsbModelConfig, Observer,
    StarlightExtinction, Target, TargetDirection, ZodiacalExtinction, DEG,
};
use nsb_presets::site_profiles;
use siderust::coordinates::centers::Geodetic;
use siderust::coordinates::frames::ECEF;
use siderust::qtty::{Degrees, Meters};
use tempoch::{Time, UTC};

/// One additive contributor to the night-sky background.
///
/// Declaration order is the stacking order of the night chart, bottom first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Component {
    Starlight,
    Zodiacal,
    Airglow,
    Moonlight,
}

impl Component {
    pub const COUNT: usize = 4;
    pub const ALL: [Self; Self::COUNT] = [
        Self::Starlight,
        Self::Zodiacal,
        Self::Airglow,
        Self::Moonlight,
    ];

    pub const fn index(self) -> usize {
        self as usize
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Starlight => "Starlight",
            Self::Zodiacal => "Zodiacal light",
            Self::Airglow => "Airglow",
            Self::Moonlight => "Moonlight",
        }
    }

    pub const fn mask(self) -> ComponentMask {
        match self {
            Self::Starlight => ComponentMask::STARLIGHT,
            Self::Zodiacal => ComponentMask::ZODIACAL,
            Self::Airglow => ComponentMask::AIRGLOW,
            Self::Moonlight => ComponentMask::MOON,
        }
    }

    /// Whether this build can evaluate the component at all.
    pub fn available(self) -> bool {
        ComponentMask::ALL.contains(self.mask())
    }
}

/// The contributors currently summed into totals.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ComponentSet([bool; Component::COUNT]);

impl ComponentSet {
    pub fn all_available() -> Self {
        Self(Component::ALL.map(Component::available))
    }

    pub fn only(component: Component) -> Self {
        let mut set = Self([false; Component::COUNT]);
        set.0[component.index()] = true;
        set
    }

    pub fn contains(self, component: Component) -> bool {
        self.0[component.index()]
    }

    pub fn toggle(&mut self, component: Component) {
        self.0[component.index()] ^= true;
    }

    pub fn iter(self) -> impl Iterator<Item = Component> {
        Component::ALL
            .into_iter()
            .filter(move |component| self.contains(*component))
    }

    pub fn is_empty(self) -> bool {
        self.iter().next().is_none()
    }

    pub fn mask(self) -> ComponentMask {
        self.iter()
            .fold(ComponentMask::empty(), |mask, c| mask | c.mask())
    }
}

/// Radiance and B/V diagnostics of one component at one direction and instant.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Contribution {
    /// Integrated 300–650 nm photon radiance, ph cm⁻² ns⁻¹ sr⁻¹.
    pub radiance: f64,
    /// B and V reference S10 fluxes, when the component provides them.
    pub s10: Option<(f64, f64)>,
}

/// All contributions at one direction and instant; `None` is "not evaluable".
pub type Contributions = [Option<Contribution>; Component::COUNT];

/// Sum of the enabled components, or `None` if any of them is not evaluable.
///
/// A partial sum would understate the background, so it is never returned.
pub fn total_radiance(values: &Contributions, enabled: ComponentSet) -> Option<f64> {
    if enabled.is_empty() {
        return None;
    }
    enabled.iter().try_fold(0.0, |sum, component| {
        values[component.index()].map(|value| sum + value.radiance)
    })
}

/// B and V surface-brightness proxies, mag arcsec⁻².
///
/// `None` as soon as one enabled component lacks the diagnostic.
pub fn total_magnitudes(values: &Contributions, enabled: ComponentSet) -> Option<(f64, f64)> {
    use nsb::units::photometry::s10_to_surface_brightness;
    use nsb::units::radiometry::S10s;

    if enabled.is_empty() {
        return None;
    }
    let (b, v) = enabled
        .iter()
        .try_fold((0.0, 0.0), |(b_sum, v_sum), component| {
            let (b, v) = values[component.index()]?.s10?;
            Some((b_sum + b, v_sum + v))
        })?;
    if b <= 0.0 || v <= 0.0 {
        return None;
    }
    let zero_point = nsb::BandDiagnostic::MONOCHROMATIC_S10_PROXY
        .zero_point
        .value();
    Some((
        s10_to_surface_brightness(S10s::new(b), zero_point).value(),
        s10_to_surface_brightness(S10s::new(v), zero_point).value(),
    ))
}

/// Observer position plus the name shown for it.
#[derive(Debug, Clone, PartialEq)]
pub struct Site {
    pub name: String,
    pub longitude: f64,
    pub latitude: f64,
    pub height_m: f64,
}

impl Site {
    pub fn observer(&self) -> Observer {
        Geodetic::<ECEF>::new_raw(
            Degrees::new(self.longitude),
            Degrees::new(self.latitude),
            Meters::new(self.height_m),
        )
    }

    /// Local mean solar noon that opens the night of `date`.
    pub fn noon_before_night(&self, date: NaiveDate) -> DateTime<Utc> {
        let noon = date
            .and_hms_opt(12, 0, 0)
            .expect("12:00:00 is a valid time")
            .and_utc();
        noon - Duration::seconds((self.longitude * 240.0).round() as i64)
    }

    /// The night in progress at `now`, or the next one if the Sun is up.
    pub fn night_to_observe(&self, now: DateTime<Utc>) -> NaiveDate {
        let night = self.night_containing(now);
        let past_midnight = now - self.noon_before_night(night) > Duration::hours(12);
        if past_midnight && !crate::ephemeris::is_astronomical_night(self, now) {
            night.succ_opt().unwrap_or(night)
        } else {
            night
        }
    }

    /// The night (named after its evening) that contains `time`.
    pub fn night_containing(&self, time: DateTime<Utc>) -> NaiveDate {
        let solar = time + Duration::seconds((self.longitude * 240.0).round() as i64);
        (solar - Duration::hours(12)).date_naive()
    }
}

/// Coordinate frame in which the pointing stays fixed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Frame {
    Equatorial,
    Horizontal,
}

/// Fixed pointing, degrees.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Pointing {
    /// Fixed celestial direction, ICRS/J2000.
    Equatorial { ra: f64, dec: f64 },
    /// Fixed local direction; azimuth from North through East.
    Horizontal { alt: f64, az: f64 },
}

impl Pointing {
    pub const fn frame(self) -> Frame {
        match self {
            Self::Equatorial { .. } => Frame::Equatorial,
            Self::Horizontal { .. } => Frame::Horizontal,
        }
    }

    pub fn direction(self) -> TargetDirection {
        match self {
            Self::Equatorial { ra, dec } => Target::new(ra * DEG, dec * DEG).into(),
            Self::Horizontal { alt, az } => HorizontalTarget::new(alt * DEG, az * DEG).into(),
        }
    }

    /// Altitude and azimuth in degrees for `site` at `time`.
    pub fn alt_az(self, site: &Site, time: DateTime<Utc>) -> (f64, f64) {
        match self {
            Self::Horizontal { alt, az } => (alt, az),
            Self::Equatorial { ra, dec } => {
                let direction = siderust::event::horizontal::star_horizontal(
                    ra * DEG,
                    dec * DEG,
                    &site.observer(),
                    crate::ephemeris::julian_date(time),
                );
                (direction.alt().value(), direction.az().value())
            }
        }
    }

    /// The same instantaneous direction, held fixed in another frame.
    pub fn in_frame(self, frame: Frame, site: &Site, time: DateTime<Utc>) -> Self {
        match (self, frame) {
            (Self::Equatorial { .. }, Frame::Horizontal) => {
                let (alt, az) = self.alt_az(site, time);
                Self::Horizontal { alt, az }
            }
            (Self::Horizontal { .. }, Frame::Equatorial) => self
                .direction()
                .resolve(site.observer(), library_time(time))
                .map_or(self, |target| Self::Equatorial {
                    ra: target.ra().value().rem_euclid(360.0),
                    dec: target.dec().value(),
                }),
            _ => self,
        }
    }
}

/// Scientific site assumptions offered by the application layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Atmosphere {
    GenericClearSky,
    CtaoNorth,
    CtaoSouth,
}

impl Atmosphere {
    pub const ALL: [Self; 3] = [Self::GenericClearSky, Self::CtaoNorth, Self::CtaoSouth];

    pub const fn label(self) -> &'static str {
        match self {
            Self::GenericClearSky => "Generic clear sky",
            Self::CtaoNorth => "CTAO North preset",
            Self::CtaoSouth => "CTAO South preset",
        }
    }

    const fn token(self) -> &'static str {
        match self {
            Self::GenericClearSky => site_profiles::GENERIC_CLEAR_SKY,
            Self::CtaoNorth => site_profiles::CTA_NORTH,
            Self::CtaoSouth => site_profiles::CTA_SOUTH,
        }
    }
}

/// Which scientific models and parameters to evaluate.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModelChoice {
    pub moonlight: MoonlightModel,
    /// `None` follows the library's automatic selection.
    pub airglow: Option<AirglowModel>,
    pub zodiacal_extinction: ZodiacalExtinction,
    pub starlight_extinction: StarlightExtinction,
    pub atmosphere: Atmosphere,
    /// Explicit F10.7 in sfu; `None` resolves it from the bundled store.
    pub f107_sfu: Option<f64>,
}

impl Default for ModelChoice {
    fn default() -> Self {
        Self {
            moonlight: MoonlightModel::Jones2013Spectral,
            airglow: None,
            zodiacal_extinction: ZodiacalExtinction::Noll2012Approx,
            starlight_extinction: StarlightExtinction::SolarShapeFirstOrder,
            atmosphere: Atmosphere::GenericClearSky,
            f107_sfu: None,
        }
    }
}

impl ModelChoice {
    /// Lowest altitude at which the Oxygen airglow model is defined.
    pub const OXYGEN_MIN_ALTITUDE: f64 = 30.0;

    pub fn config(&self) -> NsbModelConfig {
        let mut config = NsbModelConfig::generic_clear_sky()
            .with_moonlight_model(self.moonlight)
            .with_zodiacal_extinction(self.zodiacal_extinction)
            .with_starlight_extinction(self.starlight_extinction);
        if let Some(model) = self.airglow {
            config = config.with_airglow_model(model);
        }
        if let Some(sfu) = self.f107_sfu {
            config = config.with_solar_radio_flux(SolarFluxUnits::new(sfu));
        }
        site_profiles::apply(config, self.atmosphere.token())
            .expect("every Atmosphere variant names a known profile")
    }

    /// Altitude limit of the selected airglow model, if it has one.
    pub fn airglow_min_altitude(&self) -> Option<f64> {
        (self.airglow != Some(AirglowModel::ParanalPalaceV1)).then_some(Self::OXYGEN_MIN_ALTITUDE)
    }

    /// The part of the choice that `component` depends on.
    ///
    /// Two choices with the same scope give the same contribution, so cached
    /// values of the other components survive a parameter change.
    pub fn scoped_to(&self, component: Component) -> Self {
        let defaults = Self::default();
        match component {
            // Without extinction the map is read above any atmosphere.
            Component::Starlight if self.starlight_extinction == StarlightExtinction::None => {
                Self {
                    starlight_extinction: self.starlight_extinction,
                    ..defaults
                }
            }
            Component::Starlight => Self {
                starlight_extinction: self.starlight_extinction,
                atmosphere: self.atmosphere,
                ..defaults
            },
            Component::Zodiacal => Self {
                zodiacal_extinction: self.zodiacal_extinction,
                ..defaults
            },
            Component::Airglow => Self {
                airglow: self.airglow,
                atmosphere: self.atmosphere,
                f107_sfu: self.f107_sfu,
                ..defaults
            },
            Component::Moonlight => Self {
                moonlight: self.moonlight,
                atmosphere: self.atmosphere,
                ..defaults
            },
        }
    }
}

/// Convert a UI instant to the library's time type.
pub fn library_time(time: DateTime<Utc>) -> Time<UTC> {
    Time::<UTC>::from_chrono(time)
}

#[cfg(test)]
mod tests;
