// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
use super::WindowOutput;
use crate::parsing::location::ObservatoryOutput;
use crate::parsing::time::format_utc;
use anyhow::Result;
use nsb::components::airglow::{
    AirglowEvaluationOutcome, AirglowGeometryMetadata, AirglowSelectionMetadata,
    AirglowZenithDomainDiagnostic, OxygenF107DomainDiagnostic,
};
use nsb::solar_activity::SolarActivitySource;
use nsb::{
    data::bundled::{bundled_assets, ASSET_MANIFEST_SCHEMA_VERSION},
    BandDiagnostic, ComponentMask, NsbComponentDescriptor, NsbComponentMetadata, NsbModelConfig,
    NsbResult, StarlightProduct, TargetDirection, MODEL_VERSION, NSB_VERSION, SIDERUST_SOURCE,
    SIDERUST_VERSION,
};
use serde::Serialize;
use siderust::coordinates::centers::Geodetic;
use siderust::coordinates::frames::ECEF;
use siderust::coordinates::{spherical::direction, transform::TransformFrame};
use tempoch::{Period, Time, UTC};

#[derive(Serialize)]
struct PointJson {
    schema_version: &'static str,
    version: VersionJson,
    model: ModelJson,
    time_utc: String,
    observer: ObserverJson,
    target: TargetJson,
    components: Vec<ComponentJson>,
    total: TotalJson,
    band_diagnostic: BandDiagnosticJson,
}

#[derive(Serialize)]
struct WindowJson {
    schema_version: &'static str,
    version: VersionJson,
    model: ModelJson,
    start_utc: String,
    end_utc: String,
    min_nsb_ph_cm2_ns_sr: Option<f64>,
    max_nsb_ph_cm2_ns_sr: f64,
    selected_components: Vec<&'static str>,
    airglow_extrapolation_possible: bool,
    component_metadata: Vec<ComponentDescriptorJson>,
    periods: Vec<PeriodJson>,
}

#[derive(Serialize)]
struct VersionJson {
    nsb_version: &'static str,
    model_version: &'static str,
    siderust_version: &'static str,
    siderust_source: &'static str,
    asset_manifest_schema: u32,
    data_assets: Vec<AssetJson>,
}

#[derive(Serialize)]
struct AssetJson {
    path: &'static str,
    schema: &'static str,
    sha256: &'static str,
    calibration_status: &'static str,
}

#[derive(Serialize)]
struct ModelJson {
    preset: String,
    moonlight_model: &'static str,
    starlight_model: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    solar_radio_flux_sfu: Option<f64>,
    solar_activity_source: &'static str,
    f107_dataset_id: Option<String>,
    f107_snapshot_id: Option<String>,
    f107_checksum_sha256: Option<String>,
    /// Selection/fallback identity from evaluator metadata when available.
    airglow_selection: AirglowSelectionJson,
    airglow_geometry: &'static str,
    zodiacal_model: &'static str,
    zodiacal_extinction: &'static str,
    starlight_extinction: &'static str,
}

#[derive(Serialize)]
struct AirglowSelectionJson {
    kind: &'static str,
    requested_model: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    resolved_model: Option<&'static str>,
    used_fallback: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    fallback_reason: Option<&'static str>,
    /// Present only after a time-dependent evaluation.
    #[serde(skip_serializing_if = "Option::is_none")]
    physical_outcome: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    physical_zero_reason: Option<&'static str>,
}

#[derive(Serialize)]
struct ObserverJson {
    longitude_deg: f64,
    latitude_deg: f64,
    height_m: f64,
}

#[derive(Serialize)]
struct TargetJson {
    /// `icrs` for fixed celestial targets; `horizontal` for fixed geometric Alt/Az.
    frame: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    ra_deg: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    dec_deg: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    alt_deg: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    az_deg: Option<f64>,
}

#[derive(Serialize)]
struct ComponentJson {
    name: &'static str,
    integrated_ph_cm2_ns_sr: f64,
    b_s10_diagnostic: f64,
    v_s10_diagnostic: f64,
    relative_uncertainty: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    statistical_uncertainty_ph_cm2_ns_sr: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    systematic_uncertainty_ph_cm2_ns_sr: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    total_uncertainty_ph_cm2_ns_sr: Option<f64>,
    metadata: ComponentMetadataJson,
}

#[derive(Serialize)]
struct ComponentDescriptorJson {
    name: &'static str,
    metadata: ComponentMetadataJson,
}

#[derive(Serialize)]
struct ComponentMetadataJson {
    calibration_status: &'static str,
    provenance: String,
    validated_domain: String,
    band_diagnostic: BandDiagnosticJson,
    #[serde(skip_serializing_if = "Option::is_none")]
    airglow_selection: Option<AirglowSelectionJson>,
    solar_activity: Option<SolarActivityJson>,
    #[serde(skip_serializing_if = "Option::is_none")]
    oxygen_f107_domain: Option<OxygenF107DomainJson>,
    #[serde(skip_serializing_if = "Option::is_none")]
    airglow_zenith_domain: Option<AirglowZenithDomainJson>,
    airglow_geometry: Option<AirglowGeometryJson>,
}

#[derive(Serialize)]
struct AirglowGeometryJson {
    model: &'static str,
    implementation_version: &'static str,
    emission_height_km: Option<f64>,
    profile_id: Option<String>,
    profile_schema_version: Option<u32>,
    checksum_sha256: Option<String>,
    normalization: Option<&'static str>,
    altitude_min_km: Option<f64>,
    altitude_max_km: Option<f64>,
    wavelength_min_nm: Option<f64>,
    wavelength_max_nm: Option<f64>,
    wavelength_band: Option<String>,
    assumptions: String,
    provenance: String,
    license: Option<String>,
    validated_zenith_min_deg: f64,
    validated_zenith_max_deg: f64,
}

#[derive(Serialize)]
struct SolarActivityJson {
    value_sfu: f64,
    kind: &'static str,
    provider: String,
    product: String,
    requested_date: String,
    observation_date: Option<String>,
    forecast_issued_at_utc: Option<String>,
    dataset_id: Option<String>,
    snapshot_id: Option<String>,
    checksum_sha256: Option<String>,
    resolution_step: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    monthly_completeness: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    observed_days: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    forecast_days: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    total_days: Option<u32>,
    uncertainty_sfu: Option<f64>,
    range_low_sfu: Option<f64>,
    range_high_sfu: Option<f64>,
}

#[derive(Serialize)]
struct OxygenF107DomainJson {
    applied_sfu: f64,
    training_range_low_sfu: f64,
    training_range_high_sfu: f64,
    numerical_range: &'static str,
    limitation: &'static str,
}

#[derive(Serialize)]
struct AirglowZenithDomainJson {
    zenith_distance_deg: f64,
    scattering_fit_max_zenith_distance_deg: f64,
    extrapolated: bool,
    limitation: &'static str,
}

#[derive(Serialize)]
struct BandDiagnosticJson {
    convention: &'static str,
    b_reference_nm: f64,
    v_reference_nm: f64,
    zero_point: f64,
    interpretation: &'static str,
}

#[derive(Serialize)]
struct TotalJson {
    integrated_ph_cm2_ns_sr: f64,
    b_mag_arcsec2_diagnostic: f64,
    v_mag_arcsec2_diagnostic: f64,
}

#[derive(Serialize)]
struct PeriodJson {
    start_utc: String,
    end_utc: String,
    duration_seconds: Option<f64>,
}

fn target_json(target: TargetDirection) -> TargetJson {
    if let (Some(alt), Some(az)) = (target.altitude(), target.azimuth()) {
        return TargetJson {
            frame: "horizontal",
            ra_deg: None,
            dec_deg: None,
            alt_deg: Some(alt.value()),
            az_deg: Some(az.value()),
        };
    }
    let equatorial = target
        .as_equatorial()
        .expect("target is equatorial or horizontal");
    let icrs: direction::ICRS = equatorial.to_frame();
    TargetJson {
        frame: "icrs",
        ra_deg: Some(icrs.ra().value()),
        dec_deg: Some(icrs.dec().value()),
        alt_deg: None,
        az_deg: None,
    }
}

pub fn write_point(
    time: Time<UTC>,
    observer: Geodetic<ECEF>,
    target: TargetDirection,
    config: &NsbModelConfig,
    result: &NsbResult,
) -> Result<()> {
    let payload = PointJson {
        schema_version: "nsb-cli-point-json-v1",
        version: version_json(),
        model: model_json(
            config,
            resolved_solar_radio_flux_sfu(result),
            airglow_selection_for_point(config, result),
        ),
        time_utc: format_utc(time),
        observer: ObserverJson {
            longitude_deg: observer.lon.value(),
            latitude_deg: observer.lat.value(),
            height_m: observer.height.value(),
        },
        target: target_json(target),
        components: result
            .components
            .iter()
            .map(|component| ComponentJson {
                name: component_label(component.name, config),
                integrated_ph_cm2_ns_sr: component.integrated.value(),
                b_s10_diagnostic: component.b_flux_s10.value(),
                v_s10_diagnostic: component.v_flux_s10.value(),
                relative_uncertainty: component.relative_uncertainty,
                statistical_uncertainty_ph_cm2_ns_sr: component
                    .statistical_uncertainty
                    .map(|value| value.value()),
                systematic_uncertainty_ph_cm2_ns_sr: component
                    .systematic_uncertainty
                    .map(|value| value.value()),
                total_uncertainty_ph_cm2_ns_sr: component
                    .total_uncertainty
                    .map(|value| value.value()),
                metadata: component_metadata_json(&component.metadata),
            })
            .collect(),
        total: TotalJson {
            integrated_ph_cm2_ns_sr: result.integrated.value(),
            b_mag_arcsec2_diagnostic: result.b_mag.value(),
            v_mag_arcsec2_diagnostic: result.v_mag.value(),
        },
        band_diagnostic: band_diagnostic_json(result.band_diagnostic),
    };
    println!("{}", serde_json::to_string_pretty(&payload)?);
    Ok(())
}

pub fn write_window(output: &WindowOutput<'_>) -> Result<()> {
    let payload = WindowJson {
        schema_version: "nsb-cli-window-json-v1",
        version: version_json(),
        model: model_json(
            output.config,
            None,
            airglow_selection_from_descriptors(output.descriptions),
        ),
        start_utc: format_utc(output.start),
        end_utc: format_utc(output.end),
        min_nsb_ph_cm2_ns_sr: output.min.map(|value| value.value()),
        max_nsb_ph_cm2_ns_sr: output.max.value(),
        selected_components: component_names(output.components, output.config),
        airglow_extrapolation_possible: output.airglow_extrapolation_possible,
        component_metadata: output
            .descriptions
            .iter()
            .map(|description| ComponentDescriptorJson {
                name: component_label(description.name, output.config),
                metadata: component_metadata_json(&description.metadata),
            })
            .collect(),
        periods: output
            .periods
            .iter()
            .map(|period| PeriodJson {
                start_utc: format_utc(period.start),
                end_utc: format_utc(period.end),
                duration_seconds: duration_seconds(*period),
            })
            .collect(),
    };
    println!("{}", serde_json::to_string_pretty(&payload)?);
    Ok(())
}

pub fn write_sites(sites: &[ObservatoryOutput]) -> Result<()> {
    println!("{}", serde_json::to_string_pretty(sites)?);
    Ok(())
}

fn version_json() -> VersionJson {
    VersionJson {
        nsb_version: NSB_VERSION,
        model_version: MODEL_VERSION,
        siderust_version: SIDERUST_VERSION,
        siderust_source: SIDERUST_SOURCE,
        asset_manifest_schema: ASSET_MANIFEST_SCHEMA_VERSION,
        data_assets: bundled_assets()
            .map(|asset| AssetJson {
                path: asset.path,
                schema: asset.schema,
                sha256: asset.sha256,
                calibration_status: asset.calibration_status,
            })
            .collect(),
    }
}

fn model_json(
    config: &NsbModelConfig,
    resolved_sfu: Option<f64>,
    airglow_selection: AirglowSelectionJson,
) -> ModelJson {
    let solar_radio_flux_sfu = match config.solar_activity() {
        SolarActivitySource::Explicit(flux) => Some(flux.value()),
        SolarActivitySource::Dataset(_) | SolarActivitySource::Automatic => resolved_sfu,
        _ => resolved_sfu,
    };
    ModelJson {
        preset: config.site_profile_name().to_string(),
        moonlight_model: config.moonlight_model().as_str(),
        starlight_model: match config.starlight_product() {
            None => "not-configured-non-production-component",
            Some(StarlightProduct::BundledProductionGaiaDr3) => "starlight",
            Some(StarlightProduct::ExperimentalMap(_)) => "experimental-starlight",
            Some(StarlightProduct::ValidatedExternalMap(_)) => "validated-starlight",
            _ => "unknown-starlight-model",
        },
        solar_radio_flux_sfu,
        solar_activity_source: match config.solar_activity() {
            SolarActivitySource::Explicit(_) => "explicit",
            SolarActivitySource::Dataset(_) => "dataset",
            SolarActivitySource::Automatic => "automatic",
            _ => "unknown",
        },
        f107_dataset_id: match config.solar_activity() {
            SolarActivitySource::Dataset(store) => Some(store.dataset_id.clone()),
            SolarActivitySource::Automatic => None,
            _ => None,
        },
        f107_snapshot_id: match config.solar_activity() {
            SolarActivitySource::Dataset(store) => Some(store.snapshot_id.clone()),
            _ => None,
        },
        f107_checksum_sha256: match config.solar_activity() {
            SolarActivitySource::Dataset(store) => store.checksum_sha256.clone(),
            _ => None,
        },
        airglow_selection,
        airglow_geometry: config.airglow_geometry().model_id(),
        zodiacal_model: config.zodiacal_model().as_str(),
        zodiacal_extinction: config.zodiacal_extinction().as_str(),
        starlight_extinction: config.starlight_extinction().as_str(),
    }
}

fn airglow_selection_json(
    selection: &AirglowSelectionMetadata,
    evaluation: Option<&AirglowEvaluationOutcome>,
) -> AirglowSelectionJson {
    AirglowSelectionJson {
        kind: selection.selection_kind.as_str(),
        requested_model: selection.requested_model.map(|model| model.as_str()),
        resolved_model: selection.resolved_model.map(|model| model.as_str()),
        used_fallback: selection.used_automatic_fallback,
        fallback_reason: selection.fallback_reason.map(|reason| reason.as_str()),
        physical_outcome: evaluation.map(|outcome| outcome.physical_outcome.as_str()),
        physical_zero_reason: evaluation
            .and_then(|outcome| outcome.physical_zero_reason.map(|reason| reason.as_str())),
    }
}

fn airglow_selection_for_point(
    config: &NsbModelConfig,
    result: &NsbResult,
) -> AirglowSelectionJson {
    result
        .components
        .iter()
        .find_map(|component| {
            component
                .metadata
                .airglow_selection
                .as_ref()
                .map(|selection| {
                    airglow_selection_json(
                        selection,
                        component.metadata.airglow_evaluation.as_ref(),
                    )
                })
        })
        .unwrap_or_else(|| config_only_airglow_selection(config))
}

fn config_only_airglow_selection(config: &NsbModelConfig) -> AirglowSelectionJson {
    match config.airglow_selection() {
        nsb::AirglowSelection::Automatic => AirglowSelectionJson {
            kind: "automatic",
            requested_model: None,
            // Do not hardcode temporary fallback identity independently of the evaluator.
            resolved_model: None,
            used_fallback: false,
            fallback_reason: None,
            physical_outcome: None,
            physical_zero_reason: None,
        },
        nsb::AirglowSelection::Explicit(model) => AirglowSelectionJson {
            kind: "explicit",
            requested_model: Some(model.as_str()),
            resolved_model: Some(model.as_str()),
            used_fallback: false,
            fallback_reason: None,
            physical_outcome: None,
            physical_zero_reason: None,
        },
        _ => AirglowSelectionJson {
            kind: "unknown",
            requested_model: None,
            resolved_model: None,
            used_fallback: false,
            fallback_reason: None,
            physical_outcome: None,
            physical_zero_reason: None,
        },
    }
}

fn airglow_selection_from_descriptors(
    descriptions: &[NsbComponentDescriptor],
) -> AirglowSelectionJson {
    descriptions
        .iter()
        .find_map(|description| {
            description
                .metadata
                .airglow_selection
                .as_ref()
                .map(|selection| {
                    debug_assert!(description.metadata.airglow_evaluation.is_none());
                    airglow_selection_json(selection, None)
                })
        })
        .unwrap_or(AirglowSelectionJson {
            kind: "not-selected",
            requested_model: None,
            resolved_model: None,
            used_fallback: false,
            fallback_reason: None,
            physical_outcome: None,
            physical_zero_reason: None,
        })
}

fn resolved_solar_radio_flux_sfu(result: &NsbResult) -> Option<f64> {
    result.components.iter().find_map(|component| {
        component
            .metadata
            .solar_activity
            .as_ref()
            .map(|solar| solar.value.value())
    })
}

fn component_metadata_json(metadata: &NsbComponentMetadata) -> ComponentMetadataJson {
    ComponentMetadataJson {
        calibration_status: metadata.status.as_str(),
        provenance: metadata.provenance.to_string(),
        validated_domain: metadata.validated_domain.to_string(),
        band_diagnostic: band_diagnostic_json(metadata.band_diagnostic),
        airglow_selection: metadata.airglow_selection.as_ref().map(|selection| {
            airglow_selection_json(selection, metadata.airglow_evaluation.as_ref())
        }),
        solar_activity: metadata
            .solar_activity
            .as_ref()
            .map(|solar| SolarActivityJson {
                value_sfu: solar.value.value(),
                kind: solar.record.kind.as_str(),
                provider: solar.record.provider.clone(),
                product: solar.record.product.clone(),
                requested_date: solar.requested_date.to_string(),
                observation_date: solar.record.observation_date.clone(),
                forecast_issued_at_utc: solar.record.forecast_issued_at_utc.clone(),
                dataset_id: solar.dataset_id.clone(),
                snapshot_id: solar.snapshot_id.clone(),
                checksum_sha256: solar.checksum_sha256.clone(),
                resolution_step: solar.resolution_step,
                monthly_completeness: solar.monthly_completeness.map(|m| m.as_str()),
                observed_days: solar.observed_days,
                forecast_days: solar.forecast_days,
                total_days: solar.total_days,
                uncertainty_sfu: solar.record.uncertainty_sfu,
                range_low_sfu: solar.record.range_low_sfu,
                range_high_sfu: solar.record.range_high_sfu,
            }),
        oxygen_f107_domain: metadata
            .oxygen_f107_domain
            .as_ref()
            .map(oxygen_f107_domain_json),
        airglow_zenith_domain: metadata
            .airglow_zenith_domain
            .as_ref()
            .map(airglow_zenith_domain_json),
        airglow_geometry: metadata
            .airglow_geometry
            .as_ref()
            .map(airglow_geometry_json),
    }
}

fn oxygen_f107_domain_json(domain: &OxygenF107DomainDiagnostic) -> OxygenF107DomainJson {
    OxygenF107DomainJson {
        applied_sfu: domain.applied_sfu,
        training_range_low_sfu: domain.training_range_low_sfu,
        training_range_high_sfu: domain.training_range_high_sfu,
        numerical_range: domain.numerical_range().as_str(),
        limitation: OxygenF107DomainDiagnostic::LIMITATION,
    }
}

fn airglow_zenith_domain_json(domain: &AirglowZenithDomainDiagnostic) -> AirglowZenithDomainJson {
    AirglowZenithDomainJson {
        zenith_distance_deg: domain.zenith_distance_deg,
        scattering_fit_max_zenith_distance_deg:
            AirglowZenithDomainDiagnostic::FIT_MAX_ZENITH_DISTANCE.value(),
        extrapolated: domain.extrapolated(),
        limitation: AirglowZenithDomainDiagnostic::LIMITATION,
    }
}

fn airglow_geometry_json(metadata: &AirglowGeometryMetadata) -> AirglowGeometryJson {
    AirglowGeometryJson {
        model: metadata.model,
        implementation_version: metadata.implementation_version,
        emission_height_km: metadata.emission_height_km.map(|value| value.value()),
        profile_id: metadata.profile_id.clone(),
        profile_schema_version: metadata.profile_schema_version,
        checksum_sha256: metadata.checksum_sha256.clone(),
        normalization: metadata.normalization,
        altitude_min_km: metadata.altitude_min_km.map(|value| value.value()),
        altitude_max_km: metadata.altitude_max_km.map(|value| value.value()),
        wavelength_min_nm: metadata.wavelength_min_nm.map(|value| value.value()),
        wavelength_max_nm: metadata.wavelength_max_nm.map(|value| value.value()),
        wavelength_band: metadata.wavelength_band.clone(),
        assumptions: metadata.assumptions.clone(),
        provenance: metadata.provenance.clone(),
        license: metadata.license.clone(),
        validated_zenith_min_deg: metadata.validated_zenith.min.value(),
        validated_zenith_max_deg: metadata.validated_zenith.max.value(),
    }
}

fn band_diagnostic_json(diagnostic: BandDiagnostic) -> BandDiagnosticJson {
    BandDiagnosticJson {
        convention: diagnostic.convention,
        b_reference_nm: diagnostic.b_reference.value(),
        v_reference_nm: diagnostic.v_reference.value(),
        zero_point: diagnostic.zero_point.value(),
        interpretation: "diagnostic monochromatic S10 proxy; not a validated passband integration",
    }
}

fn component_names(mask: ComponentMask, config: &NsbModelConfig) -> Vec<&'static str> {
    let mut names = Vec::new();
    if mask.contains(ComponentMask::ZODIACAL) {
        names.push("zodiacal");
    }
    if mask.contains(ComponentMask::STARLIGHT) {
        names.push(starlight_label(config));
    }
    if mask.contains(ComponentMask::AIRGLOW) {
        names.push("airglow");
    }
    if mask.contains(ComponentMask::MOON) {
        names.push("moon");
    }
    if mask.contains(ComponentMask::TWILIGHT) {
        names.push("twilight");
    }
    names
}

fn component_label(name: &'static str, config: &NsbModelConfig) -> &'static str {
    if name == "starlight" {
        starlight_label(config)
    } else {
        name
    }
}

fn starlight_label(config: &NsbModelConfig) -> &'static str {
    match config.starlight_product() {
        Some(StarlightProduct::BundledProductionGaiaDr3) => "starlight",
        Some(StarlightProduct::ValidatedExternalMap(_)) => "validated-starlight",
        Some(StarlightProduct::ExperimentalMap(_)) => "experimental-starlight",
        None => "starlight",
        _ => "unknown-starlight-model",
    }
}

fn duration_seconds(period: Period<UTC>) -> Option<f64> {
    match (period.start.to_chrono(), period.end.to_chrono()) {
        (Some(start), Some(end)) => Some((end - start).num_milliseconds() as f64 / 1000.0),
        _ => None,
    }
}
