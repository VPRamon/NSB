// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
use super::metadata::{BandDiagnostic, NsbComponentMetadata};
use super::target::{validate_target_direction, TargetDirection};
use crate::components::zodiacal;
use crate::components::{airglow, moonlight, starlight};
use crate::site::{
    CalibrationStatus, GenericClearSky, SiteProfile, SiteProfileConfig, SiteProfileTag,
};
use crate::spectra::BandLight;
use crate::units::photometry::{s10_to_surface_brightness, SurfaceBrightness};
use crate::units::radiometry::{
    PhotonsPerSquareCentimeterNanosecondSteradian as BandPhotonRadiance, S10s as S10,
};
use crate::NSB_S10_ZP;
use siderust::coordinates::centers::Geodetic;
use siderust::coordinates::frames::{EquatorialMeanJ2000, ECEF};
use siderust::coordinates::spherical::Direction as SphericalDirection;
use tempoch::{Time, UTC};

bitflags::bitflags! {
    /// Components that can be composed by [`NsbEvaluator`](super::NsbEvaluator).
    ///
    /// # Compatibility policy (frozen first-release contract)
    ///
    /// [`Self::DEFAULT`] is the **frozen first-release default composition**.
    /// [`Self::ALL`] is an alias of that same frozen set — **not** “every
    /// component ever implemented by this crate”.
    ///
    /// After the public API is frozen:
    ///
    /// - newly introduced physical components (for example [`Self::TWILIGHT`]) are
    ///   **opt-in** and must not be added silently to `DEFAULT` / `ALL` within
    ///   the same compatibility line merely because the Rust bitflag type can
    ///   accept a new bit;
    /// - intentional default-composition changes require an explicit model-
    ///   contract / `MODEL_VERSION` change, release notes, and regression
    ///   updates;
    /// - build-dependent Starlight inclusion (when a validated production map
    ///   is bundled) is part of this frozen default policy, not a precedent for
    ///   arbitrary future default changes.
    #[cfg_attr(feature = "python", pyo3::pyclass(frozen, module = "nsb", from_py_object))]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct ComponentMask: u8 {
        /// Zodiacal-light component.
        const ZODIACAL  = 0b0001;
        /// Explicitly configured integrated-starlight component.
        const STARLIGHT = 0b0010;
        /// Atmospheric airglow component.
        const AIRGLOW   = 0b0100;
        /// Atmospherically scattered moonlight component.
        const MOON      = 0b1000;
        /// Sunlight scattered after dusk and before dawn. It is not in [`Self::DEFAULT`].
        ///
        /// It needs the Sun at least 11° below the horizon and a target at least 24° above
        /// it. An evaluation fails elsewhere, because the sky is not dark there.
        const TWILIGHT  = 0b1_0000;

        /// Frozen first-release default component composition.
        #[cfg(nsb_bundled_production_starlight)]
        const DEFAULT   = Self::ZODIACAL.bits()
                        | Self::STARLIGHT.bits()
                        | Self::AIRGLOW.bits()
                        | Self::MOON.bits();
        /// Frozen first-release default component composition.
        #[cfg(not(nsb_bundled_production_starlight))]
        const DEFAULT   = Self::ZODIACAL.bits()
                        | Self::AIRGLOW.bits()
                        | Self::MOON.bits();
        /// Alias of [`Self::DEFAULT`] — the frozen production-default set, not
        /// “every component implemented by the crate”.
        const ALL       = Self::DEFAULT.bits();
    }
}

/// Ground observer in the ECEF geodetic frame.
pub type Observer = Geodetic<ECEF>;
/// Mean equator/equinox J2000 target direction.
/// Convert ICRS inputs with Siderust's `TransformFrame`.
pub type Target = SphericalDirection<EquatorialMeanJ2000>;

// Quantity/frame types carry dimensions and axes, but their constructors can
// still contain non-finite scalars. Check before eligibility or zero shortcuts.
pub(crate) fn validate_geometry(observer: Observer, target: TargetDirection) -> crate::Result<()> {
    validate_target_direction(observer, target)
}

#[cfg_attr(feature = "python", pyo3::pyclass(frozen, module = "nsb"))]
#[derive(Debug, Clone)]
/// Inputs for one point evaluation.
///
/// Construct with [`Self::new`] and [`Self::with_components`]. Fields remain
/// readable for diagnostics; the struct is `#[non_exhaustive]` so new inputs can
/// be added without breaking external struct literals.
#[non_exhaustive]
pub struct PointQuery {
    /// Ground observer.
    pub observer: Observer,
    /// Observation instant in UTC.
    pub time: Time<UTC>,
    /// Target direction. Equatorial targets are fixed on the celestial sphere;
    /// horizontal targets are fixed Alt/Az for [`Self::observer`] and resolve
    /// to mean J2000 at [`Self::time`].
    pub target: TargetDirection,
    /// Components to compose.
    pub components: ComponentMask,
}

impl PointQuery {
    /// Point evaluation of the production-safe default component set.
    ///
    /// `target` accepts a mean-J2000 [`Target`], a geometric
    /// [`super::HorizontalTarget`], or a [`TargetDirection`].
    pub fn new(observer: Observer, time: Time<UTC>, target: impl Into<TargetDirection>) -> Self {
        Self {
            observer,
            time,
            target: target.into(),
            components: ComponentMask::ALL,
        }
    }

    /// Restrict or expand the composed contributors.
    pub fn with_components(mut self, components: ComponentMask) -> Self {
        self.components = components;
        self
    }
}

#[derive(Debug, Clone)]
/// One reported component contribution.
#[non_exhaustive]
pub struct NsbComponent {
    /// Stable component name.
    pub name: &'static str,
    /// Integrated 300–650 nm photon radiance.
    pub integrated: BandPhotonRadiance,
    /// B-reference S10 diagnostic.
    pub b_flux_s10: S10,
    /// V-reference S10 diagnostic.
    pub v_flux_s10: S10,
    /// Whether the B/V S10 values are actual available diagnostics.
    ///
    /// When false, the numeric S10 fields are placeholders, not physical zero.
    pub bv_diagnostics_available: bool,
    /// Relative one-sigma uncertainty when defined.
    pub relative_uncertainty: Option<f64>,
    /// Statistical one-sigma uncertainty of the integrated photon radiance.
    pub statistical_uncertainty: Option<BandPhotonRadiance>,
    /// Systematic one-sigma uncertainty of the integrated photon radiance.
    pub systematic_uncertainty: Option<BandPhotonRadiance>,
    /// Total one-sigma uncertainty of the integrated photon radiance.
    pub total_uncertainty: Option<BandPhotonRadiance>,
    /// Scientific maturity and provenance.
    pub metadata: NsbComponentMetadata,
}

impl NsbComponent {
    /// A component with its B and V diagnostics and without uncertainties.
    pub(super) fn new(
        name: &'static str,
        light: BandLight,
        metadata: NsbComponentMetadata,
    ) -> Self {
        Self {
            name,
            integrated: light.integrated,
            b_flux_s10: light.b_flux_s10,
            v_flux_s10: light.v_flux_s10,
            bv_diagnostics_available: true,
            relative_uncertainty: None,
            statistical_uncertainty: None,
            systematic_uncertainty: None,
            total_uncertainty: None,
            metadata,
        }
    }
}

/// Metadata-only description of a selected component.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct NsbComponentDescriptor {
    /// Stable component name.
    pub name: &'static str,
    /// Scientific maturity and provenance.
    pub metadata: NsbComponentMetadata,
}

#[derive(Debug, Clone)]
/// Complete result of one point evaluation.
#[non_exhaustive]
pub struct NsbResult {
    /// Sum of selected integrated radiances.
    pub integrated: BandPhotonRadiance,
    /// B-reference surface-brightness diagnostic. NaN when any selected
    /// component lacks a measured B/V diagnostic; see band_diagnostic.
    pub b_mag: SurfaceBrightness,
    /// V-reference surface-brightness diagnostic. NaN when diagnostics
    /// are incomplete, never a partial sum masked as complete.
    pub v_mag: SurfaceBrightness,
    /// Individual selected contributions.
    pub components: Vec<NsbComponent>,
    /// Interpretation of B/V fields.
    pub band_diagnostic: BandDiagnostic,
}

impl NsbResult {
    /// The sum of some components.
    pub(super) fn of(components: Vec<NsbComponent>) -> Self {
        let mut integrated = BandPhotonRadiance::new(0.0);
        let mut s10 = [S10::new(0.0); 2];
        for component in &components {
            integrated += component.integrated;
            s10[0] += component.b_flux_s10;
            s10[1] += component.v_flux_s10;
        }
        // The radiance can be known when some B or V diagnostic is missing. A sum of the
        // others would look complete, so NaN marks it.
        let complete = components
            .iter()
            .all(|component| component.bv_diagnostics_available);
        let [b_mag, v_mag] = s10.map(|s10| {
            if complete {
                s10_to_surface_brightness(s10.max(S10::new(f64::MIN_POSITIVE)), NSB_S10_ZP.value())
            } else {
                SurfaceBrightness::new(f64::NAN)
            }
        });
        let proxy = BandDiagnostic::MONOCHROMATIC_S10_PROXY;
        Self {
            integrated,
            b_mag,
            v_mag,
            components,
            band_diagnostic: if complete {
                proxy
            } else {
                BandDiagnostic {
                    convention: "monochromatic-central-wavelength-s10-proxy-incomplete",
                    ..proxy
                }
            },
        }
    }
}

#[cfg_attr(feature = "python", pyo3::pyclass(frozen, module = "nsb"))]
#[derive(Debug, Clone)]
/// Immutable model choices used to construct an evaluator.
///
/// Prefer [`Self::generic_clear_sky`] and the `with_*` builders. Fields are
/// private so the configuration shape can evolve without freezing struct layout.
/// Inspect supported choices through getters.
#[non_exhaustive]
pub struct NsbModelConfig {
    moonlight_model: moonlight::MoonlightModel,
    airglow_selection: airglow::AirglowSelection,
    zodiacal_model: zodiacal::ZodiacalModel,
    site_profile: SiteProfileConfig,
    starlight_product: Option<starlight::StarlightProduct>,
    solar_activity: crate::solar_activity::SolarActivitySource,
    airglow_geometry: airglow::AirglowGeometryModel,
    zodiacal_extinction: zodiacal::ZodiacalExtinction,
    starlight_extinction: starlight::StarlightExtinction,
    starlight_spectrum: starlight::StarlightSpectrum,
}

impl NsbModelConfig {
    /// Generic clear-sky planning configuration.
    ///
    /// Airglow uses [`airglow::AirglowSelection::Automatic`]. Until NSB has a global
    /// climatological model, automatic policy resolves to the
    /// temporary PALACE Oxygen Paranal planning fallback
    /// ([`airglow::AirglowModel::ParanalPalaceOxygenV1`]) with that fallback
    /// visible in result metadata. This does **not** make the Paranal-trained
    /// product a globally validated climatology or an independent absolute
    /// observational admission. Explicit continuum-only
    /// [`airglow::AirglowModel::ParanalPalaceV1`] remains available.
    pub fn generic_clear_sky() -> Self {
        Self {
            moonlight_model: moonlight::MoonlightModel::Jones2013Spectral,
            airglow_selection: airglow::AirglowSelection::Automatic,
            zodiacal_model: zodiacal::ZodiacalModel::Leinert1998,
            site_profile: SiteProfile::<GenericClearSky>::generic_clear_sky().erase(),
            starlight_product: default_starlight_product(),
            solar_activity: crate::solar_activity::SolarActivitySource::Automatic,
            airglow_geometry: airglow::AirglowGeometryModel::default(),
            zodiacal_extinction: zodiacal::ZodiacalExtinction::Noll2012Approx,
            starlight_extinction: starlight::StarlightExtinction::SolarShapeFirstOrder,
            starlight_spectrum: starlight::StarlightSpectrum::Unknown,
        }
    }

    /// Select the Moonlight scientific model independently of site assumptions.
    pub fn with_moonlight_model(mut self, model: moonlight::MoonlightModel) -> Self {
        self.moonlight_model = model;
        self
    }

    /// Return the selected Moonlight scientific model.
    pub const fn moonlight_model(&self) -> moonlight::MoonlightModel {
        self.moonlight_model
    }

    /// Select an explicit Airglow scientific model.
    ///
    /// Explicit selection wins over automatic policy and never silently falls
    /// back to another model. Unsupported explicit models fail at evaluator
    /// construction / evaluation rather than substituting a different model.
    pub fn with_airglow_model(mut self, model: airglow::AirglowModel) -> Self {
        self.airglow_selection = airglow::AirglowSelection::Explicit(model);
        self
    }

    /// Replace the full Airglow selection policy (automatic or explicit).
    pub fn with_airglow_selection(mut self, selection: airglow::AirglowSelection) -> Self {
        self.airglow_selection = selection;
        self
    }

    /// Return the configured Airglow selection policy.
    pub const fn airglow_selection(&self) -> airglow::AirglowSelection {
        self.airglow_selection
    }

    /// Return the explicitly requested Airglow model, if selection is explicit.
    pub const fn airglow_model(&self) -> Option<airglow::AirglowModel> {
        self.airglow_selection.requested_model()
    }

    /// Select the Zodiacal-light scientific source model independently of propagation.
    pub fn with_zodiacal_model(mut self, model: zodiacal::ZodiacalModel) -> Self {
        self.zodiacal_model = model;
        self
    }

    /// Return the selected Zodiacal-light scientific source model.
    pub const fn zodiacal_model(&self) -> zodiacal::ZodiacalModel {
        self.zodiacal_model
    }

    /// Select Zodiacal atmospheric propagation independently of the source model.
    pub fn with_zodiacal_extinction(mut self, extinction: zodiacal::ZodiacalExtinction) -> Self {
        self.zodiacal_extinction = extinction;
        self
    }

    /// Return the selected Zodiacal atmospheric propagation.
    pub const fn zodiacal_extinction(&self) -> zodiacal::ZodiacalExtinction {
        self.zodiacal_extinction
    }

    /// Replace the scientific site-profile assumptions.
    ///
    /// Observatory- or project-named presets (for example CTAO planning
    /// profiles) should be constructed by the caller or an application layer
    /// and supplied here; the core crate does not own that catalog.
    ///
    /// The profile replaces the whole site, with any airglow calibration in it: of this
    /// method and [`Self::with_airglow_calibration`], the last call wins.
    pub fn with_site_profile<P: SiteProfileTag>(mut self, site_profile: SiteProfile<P>) -> Self {
        self.site_profile = site_profile.erase();
        self
    }

    /// Apply a registered continuum fit. This remains experimental and cannot
    /// promote a site to independently validated scientific status.
    ///
    /// The fit brings its own atmosphere and replaces the site profile selected before it.
    /// A query outside its place, dates, solar flux, wavelengths or zenith distance is an
    /// error. No other calibration or model takes its place.
    pub fn with_airglow_calibration(
        mut self,
        profile: crate::site::AirglowCalibrationProfile,
    ) -> crate::Result<Self> {
        self.site_profile = self.site_profile.with_airglow_calibration(profile)?;
        Ok(self)
    }

    pub(crate) fn site_profile(&self) -> &SiteProfileConfig {
        &self.site_profile
    }

    /// Return the stable reporting name of the selected scientific profile.
    ///
    /// This string is metadata captured from the original profile marker. It is
    /// never used to select scientific behavior.
    pub fn site_profile_name(&self) -> &str {
        self.site_profile.name()
    }

    /// Return the evidence-backed Airglow calibration maturity.
    ///
    /// Observer coordinates, geometry, and solar-activity inputs do not change
    /// the scientific maturity selected by the site profile.
    pub const fn airglow_calibration_status(&self) -> CalibrationStatus {
        self.site_profile.calibration_status()
    }

    /// Return true only when the selected Airglow site profile is calibrated.
    pub const fn is_airglow_site_calibrated(&self) -> bool {
        self.site_profile.is_site_calibrated()
    }

    /// Configure an explicit Starlight data product.
    pub fn with_starlight_product(
        mut self,
        starlight_product: starlight::StarlightProduct,
    ) -> Self {
        self.starlight_product = Some(starlight_product);
        self
    }

    /// Return the configured Starlight data product, if any.
    pub fn starlight_product(&self) -> Option<&starlight::StarlightProduct> {
        self.starlight_product.as_ref()
    }

    /// Select how integrated Starlight maps are carried through the atmosphere.
    ///
    /// [`starlight::StarlightExtinction::None`] returns the top-of-atmosphere
    /// map values that model version `nsb-model-v1` added to the total. Spectral
    /// maps are not affected; see
    /// [`crate::NsbEvaluator::evaluate_spectral_starlight`].
    pub fn with_starlight_extinction(mut self, extinction: starlight::StarlightExtinction) -> Self {
        self.starlight_extinction = extinction;
        self
    }

    /// Return the selected Starlight atmospheric propagation.
    pub const fn starlight_extinction(&self) -> starlight::StarlightExtinction {
        self.starlight_extinction
    }

    /// Accept an assumed spectrum for sub-bands of integrated Starlight maps.
    ///
    /// It does not change [`crate::NsbEvaluator::evaluate`]. The default,
    /// [`starlight::StarlightSpectrum::Unknown`], makes those sub-bands an error.
    pub fn with_starlight_spectrum(mut self, spectrum: starlight::StarlightSpectrum) -> Self {
        self.starlight_spectrum = spectrum;
        self
    }

    /// Return the spectrum assumed for sub-bands of Starlight.
    pub const fn starlight_spectrum(&self) -> starlight::StarlightSpectrum {
        self.starlight_spectrum
    }

    /// Set an explicit caller-owned F10.7 override (highest resolver precedence).
    pub fn with_solar_radio_flux(mut self, flux: crate::units::SolarFluxUnits) -> Self {
        self.solar_activity = crate::solar_activity::SolarActivitySource::Explicit(flux);
        self
    }

    /// Resolve against a pinned local F10.7 store.
    pub fn with_f107_store(
        mut self,
        store: std::sync::Arc<crate::solar_activity::F107Store>,
    ) -> Self {
        self.solar_activity = crate::solar_activity::SolarActivitySource::Dataset(store);
        self
    }

    /// Return the configured solar-activity / F10.7 source.
    pub fn solar_activity(&self) -> &crate::solar_activity::SolarActivitySource {
        &self.solar_activity
    }

    /// Select Airglow emitting-volume LOS geometry without changing extinction.
    pub fn with_airglow_geometry(mut self, geometry: airglow::AirglowGeometryModel) -> Self {
        self.airglow_geometry = geometry;
        self
    }

    /// Return the selected Airglow emitting-volume geometry model.
    pub fn airglow_geometry(&self) -> &airglow::AirglowGeometryModel {
        &self.airglow_geometry
    }
}

impl Default for NsbModelConfig {
    fn default() -> Self {
        Self::generic_clear_sky()
    }
}

#[cfg(nsb_bundled_production_starlight)]
fn default_starlight_product() -> Option<starlight::StarlightProduct> {
    Some(starlight::StarlightProduct::BundledProductionGaiaDr3)
}

#[cfg(not(nsb_bundled_production_starlight))]
fn default_starlight_product() -> Option<starlight::StarlightProduct> {
    None
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::NsbModelConfig;

    pub(crate) fn without_starlight_product(mut config: NsbModelConfig) -> NsbModelConfig {
        config.starlight_product = None;
        config
    }
}
