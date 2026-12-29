// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
use crate::cli::{OutputFormat, PointArgs};
use crate::output;
use crate::parsing::{components, location, target, time};
use anyhow::{Context, Result};
use log::{debug, info};
use nsb::components::airglow::{AirglowGeometryModel, VerticalEmissionProfile};
use nsb::solar_activity::F107Store;
use nsb::{
    AirglowModel, MoonlightModel, NsbEvaluator, NsbModelConfig, PointQuery, SolarFluxUnits,
    StarlightExtinction, ZodiacalExtinction,
};
use std::sync::Arc;
use std::time::Instant;

pub fn run(args: PointArgs, format: OutputFormat) -> Result<()> {
    let started = Instant::now();
    info!(
        "starting point evaluation: time={}, components={}, format={format:?}",
        args.time, args.model.components
    );

    let observer = location::resolve_observer(&args.observer)?;
    let time = time::parse_utc(&args.time)?;
    let target = target::resolve_target(&args.target)?;
    let selection = components::parse_components(&args.model.components)?;
    let components = selection.mask;
    debug!(
        "resolved point query: site={:?}, lon={:?}, lat={:?}, height={:?}, ra={:?}, dec={:?}, alt={:?}, az={:?}, components={components:?}",
        args.observer.site,
        args.observer.lon,
        args.observer.lat,
        args.observer.height,
        args.target.ra,
        args.target.dec,
        args.target.alt,
        args.target.az
    );

    let evaluator = NsbEvaluator::with_config(model_config(&args.model, selection)?)?;

    let result =
        evaluator.evaluate(&PointQuery::new(observer, time, target).with_components(components))?;

    info!(
        "completed point evaluation: component_count={}, elapsed_ms={}",
        result.components.len(),
        started.elapsed().as_millis()
    );

    output::write_point(format, time, observer, target, evaluator.config(), &result)
}

pub(crate) fn model_config(
    args: &crate::cli::ModelArgs,
    components: components::ParsedComponents,
) -> Result<NsbModelConfig> {
    let moonlight_model = match args.moonlight_model {
        crate::cli::MoonlightModelArg::Jones2013 => MoonlightModel::Jones2013Spectral,
        crate::cli::MoonlightModelArg::Ks1991 => MoonlightModel::KrisciunasSchaefer1991,
    };
    let mut config = args
        .site_profile
        .apply(NsbModelConfig::generic_clear_sky())?
        .with_moonlight_model(moonlight_model);
    config = match args.airglow_model {
        crate::cli::AirglowModelArg::Automatic => config,
        crate::cli::AirglowModelArg::ParanalPalaceOxygenV1 => {
            config.with_airglow_model(AirglowModel::ParanalPalaceOxygenV1)
        }
        crate::cli::AirglowModelArg::ParanalPalaceV1 => {
            config.with_airglow_model(AirglowModel::ParanalPalaceV1)
        }
    };
    if let Some(sfu) = args.solar_radio_flux_sfu {
        if !sfu.is_finite() || sfu <= 0.0 {
            anyhow::bail!("--solar-radio-flux-sfu must be finite and positive, got {sfu}");
        }
        debug!("using explicit solar radio flux: {sfu} sfu");
        config = config.with_solar_radio_flux(SolarFluxUnits::new(sfu));
    } else if let Some(path) = &args.f107_store {
        let bytes = std::fs::read(path)
            .map_err(|error| anyhow::anyhow!("read F10.7 store {}: {error}", path.display()))?;
        let store = F107Store::from_json_bytes(&bytes)
            .map_err(|error| anyhow::anyhow!("invalid F10.7 store {}: {error}", path.display()))?;
        debug!(
            "using F10.7 dataset {} snapshot {} checksum {:?}",
            store.dataset_id, store.snapshot_id, store.checksum_sha256
        );
        config = config.with_f107_store(Arc::new(store));
    }
    if let Some(path) = &args.airglow_vertical_profile {
        let raw = std::fs::read_to_string(path).map_err(|error| {
            anyhow::anyhow!("read Airglow vertical profile {}: {error}", path.display())
        })?;
        let profile = VerticalEmissionProfile::from_toml_str(&raw).map_err(|error| {
            anyhow::anyhow!(
                "invalid Airglow vertical profile {}: {error}",
                path.display()
            )
        })?;
        debug!(
            "using Airglow vertical profile {} checksum {}",
            profile.profile_id(),
            profile.checksum_sha256()
        );
        config = config.with_airglow_geometry(AirglowGeometryModel::VerticalProfile(profile));
    }
    if let Some(path) = &args.airglow_calibration {
        let raw = std::fs::read_to_string(path)
            .with_context(|| format!("read airglow calibration {}", path.display()))?;
        let profile = nsb::site::AirglowCalibrationProfile::from_toml_str(&raw)
            .with_context(|| format!("invalid airglow calibration {}", path.display()))?;
        config = config.with_airglow_calibration(profile)?;
    }
    config = config.with_zodiacal_extinction(match args.zodiacal_extinction {
        crate::cli::ZodiacalExtinctionArg::Noll2012 => ZodiacalExtinction::Noll2012Approx,
        crate::cli::ZodiacalExtinctionArg::DirectRayleighMie => {
            ZodiacalExtinction::DirectRayleighMie
        }
        crate::cli::ZodiacalExtinctionArg::None => ZodiacalExtinction::None,
    });
    config = config.with_starlight_extinction(match args.starlight_extinction {
        crate::cli::StarlightExtinctionArg::SolarShapeFirstOrder => {
            StarlightExtinction::SolarShapeFirstOrder
        }
        crate::cli::StarlightExtinctionArg::None => StarlightExtinction::None,
    });
    match components.starlight {
        Some(components::StarlightSelection::Production) => {
            let product = match (&args.starlight_map, &args.starlight_manifest) {
                (Some(_), Some(_)) => validated_external_starlight(args)?,
                (None, None) => {
                    debug!("using bundled production Gaia DR3 starlight model");
                    nsb::StarlightProduct::bundled_production_gaia_dr3()
                }
                _ => anyhow::bail!(
                    "--starlight-map and --starlight-manifest must be provided together"
                ),
            };
            config = config.with_starlight_product(product);
        }
        None => {
            if args.starlight_map.is_some() || args.starlight_manifest.is_some() {
                if components.mask.contains(nsb::ComponentMask::STARLIGHT) {
                    config = config.with_starlight_product(validated_external_starlight(args)?);
                } else {
                    anyhow::bail!(
                        "--starlight-map/--starlight-manifest require --components starlight"
                    );
                }
            }
        }
    }
    debug!("resolved model config: {config:?}");
    Ok(config)
}

fn validated_external_starlight(args: &crate::cli::ModelArgs) -> Result<nsb::StarlightProduct> {
    let (Some(map_path), Some(manifest_path)) = (&args.starlight_map, &args.starlight_manifest)
    else {
        anyhow::bail!("--starlight-map and --starlight-manifest must be provided together");
    };
    info!(
        "loading validated external starlight map: map={}, manifest={}",
        map_path.display(),
        manifest_path.display()
    );
    let map =
        nsb::components::starlight::ValidatedStarlightMap::from_files(map_path, manifest_path)?;
    Ok(nsb::StarlightProduct::validated_external(map))
}
