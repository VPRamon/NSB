// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Portable, registered one-parameter continuum fits. Evidence is not admission.
//!
//! Only independently isolated continuum measurements are accepted. A total-sky
//! residual cannot identify continuum normalization separately from omitted lines.
use super::air_column::AirColumn;
use super::calibration::SiteCalibrationAsset;
use super::AtmosphericConditions;
use crate::checksum::sha256_hex;
use crate::components::airglow::{
    temporal::{is_airglow_night, local_mean_solar_offset},
    Airglow, AirglowEmission, AirglowModel, AirglowMoment, ValidatedZenithDomain,
};
use crate::components::sun::SunPosition;
use crate::evaluator::Orientation;
use crate::spectra::BAND;
use crate::time_range::{civil_time, validate_time};
use crate::{NsbError, Result, SolarFluxUnits, Target};
use chrono::{DateTime, Duration, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use siderust::coordinates::{centers::Geodetic, frames::ECEF};
use siderust::qtty::{Degrees, Hectopascals, Kilometers, Meters, Nanometers, OpticalDepths};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use tempoch::{Time, JD, TT, UTC};

/// Declared physical assumptions, using NSB's existing site-evidence contract.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AirglowCalibrationDefinition {
    /// Version of this portable fit schema, currently 1.
    pub schema_version: u32,
    /// Must be `paranal-palace-v1`; fitted scale applies only to continuum.
    pub base_model: String,
    /// Exact bundled continuum checksum.
    pub base_asset_sha256: String,
    /// Site identity, validity, atmosphere, references, fitted scale and sigma.
    pub(crate) evidence: SiteCalibrationAsset,
    /// East longitude in degrees.
    pub longitude_deg: f64,
    /// Geodetic latitude in degrees.
    pub latitude_deg: f64,
    /// Must be `WGS84-geodetic-ellipsoid-m`; altitude is evidence.atmosphere altitude.
    pub coordinate_convention: String,
    /// Explicit F10.7 applicability in sfu (not a fitted response).
    pub solar_flux_range_sfu: [f64; 2],
    /// Maximum zenith distance for applying this fit.
    pub max_zenith_deg: f64,
    /// Methods and provenance for isolating continuum and propagating subtraction errors.
    pub measurement_provenance: String,
    /// Exact calibration software identity, including source commit when applicable.
    pub software_provenance: String,
}

/// An independent continuum measurement, with its physical query and uncertainty.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AirglowCalibrationObservation {
    /// Unique observation identity matching the checksum-pinned references.
    pub id: String,
    /// RFC3339 UTC timestamp, with explicit zero offset.
    pub utc: String,
    /// Right ascension, degrees J2000.
    pub ra_deg: f64,
    /// Declination, degrees J2000.
    pub dec_deg: f64,
    /// Top-hat vacuum wavelength interval in nm; no instrumental response assumed.
    pub wavelength_nm: [f64; 2],
    /// F10.7, sfu; interpretation and provenance must be registered with measurements.
    pub solar_flux_sfu: f64,
    /// Independently isolated continuum, photons cm^-2 ns^-1 sr^-1.
    pub continuum_radiance: f64,
    /// Positive one-sigma uncertainty including background/line subtraction.
    pub uncertainty: f64,
}

/// Checksum-pinned normalized measurement table used by the offline exporter.
/// Records use observation IDs as keys; all physical fields must match exactly.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AirglowCalibrationMeasurementSource {
    /// Identity of an existing definition.evidence.references entry.
    pub reference_id: String,
    /// Versioned table encoding: `observations-json-v1` or `observations-toml-v1`.
    pub format: String,
}

/// A complete fit request; every observation is training data.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AirglowCalibrationRequest {
    /// Fixed physical and provenance assumptions.
    pub definition: AirglowCalibrationDefinition,
    /// Registered training observations, in deterministic input order.
    pub observations: Vec<AirglowCalibrationObservation>,
    /// Reserved evaluation night IDs (local mean solar date after subtracting 12 h).
    /// Reservation documents isolation, not independent scientific validation.
    pub reserved_nights: Vec<String>,
    /// Offline source verification contract. Empty for in-memory fits;
    /// the export CLI requires at least one table and verifies every training row.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub measurement_sources: Vec<AirglowCalibrationMeasurementSource>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Artifact {
    request: AirglowCalibrationRequest,
    method: String,
    parameter_unit: String,
    parameter_bounds: [f64; 2],
    lower_bound_exclusive: bool,
    fitter_software: String,
    maturity: String,
    scale: f64,
    variance: f64,
    chi_square: f64,
    degrees_of_freedom: usize,
}

/// Validated immutable artifact. Loading verifies the registered fit numerically;
/// neither a file field nor a profile name can confer trusted calibrated status.
#[derive(Debug, Clone, PartialEq)]
pub struct AirglowCalibrationProfile {
    artifact: Artifact,
    checksum: String,
}

/// How far from its file a replayed fit may be, in units of its own uncertainty.
///
/// A file outlives the version that wrote it. Rounding, and corrections as small as a
/// frame bias, move a fit by some millionths of its uncertainty.
const REPLAY_TOLERANCE: f64 = 1.0e-3;

/// Identity of the prediction and of the fit. In version 1 the aerosol optical depth grew
/// with the wavelength for a positive Ångström exponent.
pub(super) const METHOD: &str = "weighted-origin-scale-night-sandwich-v2";

fn invalid(message: impl Into<String>) -> NsbError {
    NsbError::OutOfRange(message.into())
}
fn finite_range(x: f64, lo: f64, hi: f64) -> bool {
    x.is_finite() && (lo..=hi).contains(&x)
}

impl AirglowCalibrationDefinition {
    /// Validate fixed assumptions and the private, existing evidence contract.
    pub fn validate(&self) -> Result<()> {
        self.evidence
            .validate()
            .map_err(|e| invalid(e.to_string()))?;
        let asset = crate::components::airglow::calibration::airglow_continuum_asset();
        if self.schema_version != 1
            || self.base_model != "paranal-palace-v1"
            || self.base_asset_sha256 != asset.sha256
            || self.coordinate_convention != "WGS84-geodetic-ellipsoid-m"
            || !finite_range(self.longitude_deg, -180., 180.)
            || !finite_range(self.latitude_deg, -90., 90.)
            || !finite_range(self.max_zenith_deg, 0., 60.)
            || !finite_range(self.solar_flux_range_sfu[0], 1., 1000.)
            || !finite_range(
                self.solar_flux_range_sfu[1],
                self.solar_flux_range_sfu[0],
                1000.,
            )
            || self.measurement_provenance.trim().is_empty()
            || self.software_provenance.trim().is_empty()
            || self.band()[0] < BAND[0]
            || self.band()[1] > BAND[1]
            || self.evidence.airglow.temporal_correction_applied
        {
            return Err(invalid(
                "incompatible continuum calibration schema, asset, domain or assumptions",
            ));
        }
        Ok(())
    }
    /// Registered calibration identity; a presentation name cannot confer admission.
    pub fn calibration_id(&self) -> &str {
        &self.evidence.calibration_id
    }
    /// Stable observatory identity from the evidence package.
    pub fn site_id(&self) -> &str {
        self.evidence.site.as_str()
    }
    /// Registered reference (identity, normalized relative path, SHA-256).
    /// Read-only projection keeps the evidence schema private.
    pub fn reference_checksums(&self) -> impl Iterator<Item = (&str, &str, &str)> {
        self.evidence
            .references
            .iter()
            .map(|r| (r.id.as_str(), r.path.as_str(), r.sha256.as_str()))
    }
    fn observer(&self) -> Geodetic<ECEF> {
        Geodetic::new_raw(
            Degrees::new(self.longitude_deg),
            Degrees::new(self.latitude_deg),
            Meters::new(self.evidence.atmosphere.representative_altitude_m),
        )
    }
    fn band(&self) -> [Nanometers; 2] {
        let ends = self.evidence.validity.wavelength_nm;
        ends.map(|end| Nanometers::new(f64::from(end)))
    }
    pub(crate) fn atmosphere(&self) -> Result<AtmosphericConditions> {
        let a = &self.evidence.atmosphere;
        let mut atmosphere = AtmosphericConditions::clear_sky_with_pressure(Hectopascals::new(
            a.surface_pressure_hpa,
        ))?;
        atmosphere.rayleigh_scale_height = Kilometers::new(a.rayleigh_scale_height_km);
        atmosphere.mie_params.tau0 = OpticalDepths::new(a.aerosol_optical_depth_550_nm);
        // Siderust raises λ / λ_ref to `alpha`; the Ångström law has the opposite sign.
        atmosphere.mie_params.alpha = -a.angstrom_exponent;
        atmosphere.mie_params.lambda_ref = Nanometers::new(550.);
        atmosphere.validate()?;
        Ok(atmosphere)
    }
}

impl AirglowCalibrationProfile {
    /// Fit exactly one scale with weighted least squares through the origin.
    /// Physics stays fixed. Requires >=3 measurements on >=2 distinct nights.
    /// Variance is the larger of known-error inverse information and the
    /// night-cluster sandwich variance; it does not include model discrepancy.
    pub fn fit(mut request: AirglowCalibrationRequest) -> Result<Self> {
        request.definition.validate()?;
        if request.observations.len() < 3 {
            return Err(invalid("fit requires >=3 observations"));
        }
        let mut source_ids = BTreeSet::new();
        for source in &request.measurement_sources {
            if !source_ids.insert(&source.reference_id)
                || !request
                    .definition
                    .reference_checksums()
                    .any(|(id, _, _)| id == source.reference_id)
                || !matches!(
                    source.format.as_str(),
                    "observations-json-v1" | "observations-toml-v1"
                )
            {
                return Err(invalid(
                    "invalid measurement source reference or unsupported format version",
                ));
            }
        }
        let d = &request.definition;
        let air = AirColumn::shared(d.atmosphere()?)?;
        let continuum = Arc::new(AirglowEmission::of(AirglowModel::ParanalPalaceV1)?);
        let airglow = Airglow::new(d.observer(), continuum, air);
        let reserved: BTreeSet<_> = request.reserved_nights.iter().collect();
        if reserved.len() != request.reserved_nights.len()
            || reserved
                .iter()
                .any(|n| NaiveDate::parse_from_str(n, "%Y-%m-%d").is_err())
        {
            return Err(invalid("invalid/duplicate reserved nights"));
        }
        let mut ids = BTreeSet::new();
        let mut pairs = Vec::new();
        let mut information = 0.;
        let mut numerator = 0.;
        for o in &request.observations {
            if o.id.trim().is_empty()
                || !ids.insert(&o.id)
                || !finite_range(o.ra_deg, 0., 360.)
                || !finite_range(o.dec_deg, -90., 90.)
                || !o.continuum_radiance.is_finite()
                || o.continuum_radiance <= 0.
                || !o.uncertainty.is_finite()
                || o.uncertainty <= 0.
            {
                return Err(invalid(
                    "invalid/duplicate continuum observation or uncertainty",
                ));
            }
            let dt = DateTime::parse_from_rfc3339(&o.utc).map_err(|e| invalid(e.to_string()))?;
            if dt.offset().local_minus_utc() != 0 {
                return Err(invalid("observation timestamp must be UTC"));
            }
            let night = (dt + local_mean_solar_offset(d.observer()) - Duration::hours(12))
                .date_naive()
                .to_string();
            if reserved.iter().any(|n| n.as_str() == night) {
                return Err(invalid("training/evaluation night overlap"));
            }
            let time = Time::<UTC>::try_from_chrono(dt.with_timezone(&Utc))
                .map_err(|e| invalid(e.to_string()))?;
            validate_time(time)?;
            let civil = civil_time(time)?;
            let target = Target::new(Degrees::new(o.ra_deg), Degrees::new(o.dec_deg));
            let jd = time.to::<TT>().to::<JD>();
            let orientation = Orientation::at(d.observer(), jd);
            let altitude = orientation.sight(target.into()).direction.alt();
            let solar_radio_flux = SolarFluxUnits::new(o.solar_flux_sfu);
            let band = o.wavelength_nm.map(Nanometers::new);
            validate_query(
                d,
                d.observer(),
                civil.date(),
                altitude,
                solar_radio_flux,
                band,
            )?;
            let now = AirglowMoment {
                civil,
                solar_radio_flux,
                night: is_airglow_night(SunPosition::at(jd).seen_from(&orientation)),
            };
            let x = airglow.compute_band(now, altitude, band)?.value();
            if !x.is_finite() || x <= 0. {
                return Err(invalid(
                    "continuum parameter is not identifiable: zero predictor",
                ));
            }
            let a = x / o.uncertainty;
            let b = o.continuum_radiance / o.uncertainty;
            information += a * a;
            numerator += a * b;
            pairs.push((night, a, b));
        }
        let scale = numerator / information;
        if !information.is_finite()
            || information <= 0.
            || !finite_range(scale, f64::MIN_POSITIVE, 100.)
        {
            return Err(invalid("nonidentifiable or out-of-bounds continuum fit"));
        }
        let mut scores = BTreeMap::<String, f64>::new();
        let mut chi_square = 0.;
        for (night, a, b) in pairs {
            let residual = b - scale * a;
            chi_square += residual * residual;
            *scores.entry(night).or_default() += a * residual;
        }
        let k = scores.len();
        if k < 2 {
            return Err(invalid("fit requires >=2 distinct training nights"));
        }
        let cluster = k as f64 / (k - 1) as f64
            * scores
                .values()
                .map(|s| (s / information).powi(2))
                .sum::<f64>();
        let variance = cluster.max(1. / information);
        if !variance.is_finite() || variance <= 0. || !chi_square.is_finite() {
            return Err(invalid("nonfinite fit covariance"));
        }
        request.definition.evidence.airglow.continuum_scale = scale;
        request
            .definition
            .evidence
            .airglow
            .continuum_scale_uncertainty = variance.sqrt();
        request.definition.validate()?;
        let degrees_of_freedom = request.observations.len() - 1;
        let artifact = Artifact {
            request,
            method: METHOD.into(),
            parameter_unit: "dimensionless".into(),
            parameter_bounds: [0., 100.],
            lower_bound_exclusive: true,
            fitter_software: concat!("nsb-", env!("CARGO_PKG_VERSION")).into(),
            maturity: "registered-fit-not-independently-validated".into(),
            scale,
            variance,
            chi_square,
            degrees_of_freedom,
        };
        let canonical = toml::to_string(&artifact).map_err(|e| invalid(e.to_string()))?;
        let checksum = sha256_hex(canonical.as_bytes());
        Ok(Self { artifact, checksum })
    }
    /// Strict portable TOML loader; replay the fit and reject edited fit statistics.
    ///
    /// A file that cannot be used is a [`NsbError::DataParse`].
    pub fn from_toml_str(raw: &str) -> Result<Self> {
        Self::replayed(raw).map_err(|error| NsbError::DataParse {
            file: "the airglow calibration",
            message: match error {
                NsbError::OutOfRange(message) => message,
                other => other.to_string(),
            },
        })
    }

    fn replayed(raw: &str) -> Result<Self> {
        let artifact: Artifact = toml::from_str(raw).map_err(|e| invalid(e.to_string()))?;
        if !finite_range(artifact.scale, f64::MIN_POSITIVE, 100.)
            || !artifact.variance.is_finite()
            || artifact.variance <= 0.
            || !artifact.chi_square.is_finite()
            || artifact.chi_square < 0.
        {
            return Err(invalid("nonphysical calibration artifact statistics"));
        }
        // Compatibility is schema + versioned method + fixed model/assets and
        // assumptions, all checked by replay. The producing package is provenance.
        if artifact.fitter_software.trim().is_empty() {
            return Err(invalid("missing fitter software provenance"));
        }
        if artifact.method != METHOD {
            return Err(invalid(format!(
                "calibration method {:?} is not {METHOD:?}: fit the request of the file again",
                artifact.method
            )));
        }
        let mut replay = Self::fit(artifact.request.clone())?.artifact;
        replay.fitter_software.clone_from(&artifact.fitter_software);
        let close = |a: f64, b: f64, unit: f64| (a - b).abs() <= REPLAY_TOLERANCE * unit;
        let sigma = replay.variance.sqrt();
        let supplied = &artifact.request.definition.evidence.airglow;
        let calculated = &replay.request.definition.evidence.airglow;
        if !close(artifact.scale, replay.scale, sigma)
            || !close(artifact.variance, replay.variance, replay.variance)
            || !close(
                artifact.chi_square,
                replay.chi_square,
                1.0 + replay.chi_square,
            )
            || !close(supplied.continuum_scale, calculated.continuum_scale, sigma)
            || !close(
                supplied.continuum_scale_uncertainty,
                calculated.continuum_scale_uncertainty,
                sigma,
            )
        {
            return Err(invalid(
                "calibration artifact does not match reproducible registered fit",
            ));
        }
        // Loading keeps the numbers of the file, and so its checksum.
        replay.scale = artifact.scale;
        replay.variance = artifact.variance;
        replay.chi_square = artifact.chi_square;
        replay.request.definition.evidence.airglow.continuum_scale = supplied.continuum_scale;
        replay
            .request
            .definition
            .evidence
            .airglow
            .continuum_scale_uncertainty = supplied.continuum_scale_uncertainty;
        if replay != artifact {
            return Err(invalid(
                "calibration artifact does not match reproducible registered fit",
            ));
        }
        let canonical = toml::to_string(&artifact).map_err(|e| invalid(e.to_string()))?;
        Ok(Self {
            artifact,
            checksum: sha256_hex(canonical.as_bytes()),
        })
    }

    /// Deterministic serialization, with no wall-clock fields or self checksum.
    pub fn to_toml_string(&self) -> Result<String> {
        toml::to_string(&self.artifact).map_err(|e| invalid(e.to_string()))
    }
    /// SHA-256 of canonical portable artifact bytes.
    pub fn checksum_sha256(&self) -> &str {
        &self.checksum
    }
    /// Inspect all fixed assumptions, provenance and training records.
    pub fn request(&self) -> &AirglowCalibrationRequest {
        &self.artifact.request
    }
    /// Dimensionless fitted continuum normalization.
    pub fn scale(&self) -> crate::units::ScaleFactors {
        crate::units::ScaleFactors::new(self.artifact.scale)
    }
    /// One-parameter covariance (dimensionless squared).
    pub fn variance(&self) -> f64 {
        self.artifact.variance
    }
    pub(crate) fn validate_query(
        &self,
        observer: Geodetic<ECEF>,
        date: NaiveDate,
        altitude: Degrees,
        solar_flux: SolarFluxUnits,
        band: [Nanometers; 2],
    ) -> Result<()> {
        validate_query(
            &self.artifact.request.definition,
            observer,
            date,
            altitude,
            solar_flux,
            band,
        )
    }
}

fn validate_query(
    d: &AirglowCalibrationDefinition,
    observer: Geodetic<ECEF>,
    date: NaiveDate,
    altitude: Degrees,
    solar_flux: SolarFluxUnits,
    [lower, upper]: [Nanometers; 2],
) -> Result<()> {
    let expected = d.observer();
    let zenith_domain =
        ValidatedZenithDomain::new(Degrees::new(0.), Degrees::new(d.max_zenith_deg));
    let [quiet, active] = d.solar_flux_range_sfu.map(SolarFluxUnits::new);
    let [blue, red] = d.band();
    let v = &d.evidence.validity;
    let from =
        NaiveDate::parse_from_str(&v.valid_from, "%Y-%m-%d").map_err(|e| invalid(e.to_string()))?;
    let through = NaiveDate::parse_from_str(&v.valid_through, "%Y-%m-%d")
        .map_err(|e| invalid(e.to_string()))?;
    if (observer.lon.value() - expected.lon.value()).abs() > 1.0e-6
        || (observer.lat.value() - expected.lat.value()).abs() > 1.0e-6
        || (observer.height.value() - expected.height.value()).abs() > 1.
        || date < from
        || date > through
        || zenith_domain.admit(Degrees::new(90.) - altitude).is_none()
        || !(quiet..=active).contains(&solar_flux)
        || !(blue <= lower && lower < upper && upper <= red)
    {
        return Err(invalid(
            "query outside registered Airglow calibration site/time/wavelength/solar/zenith domain",
        ));
    }
    Ok(())
}
