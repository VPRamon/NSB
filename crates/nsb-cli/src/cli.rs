// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
use crate::logging::LogLevel;
use anyhow::Context;
use clap::{ArgAction, Args, Parser, Subcommand, ValueEnum};
use nsb::{NsbModelConfig, SiteProfile};
use nsb_presets::site_profiles;
use std::path::{Path, PathBuf};
use std::str::FromStr;

#[derive(Debug, Parser)]
#[command(name = "nsb-cli")]
#[command(about = "Night Sky Background evaluator and planner")]
#[command(version)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,

    #[arg(long, global = true, value_enum, default_value_t = OutputFormat::Table)]
    pub format: OutputFormat,

    /// Set logging level. Defaults to NSB_LOG/RUST_LOG when present, otherwise warn.
    #[arg(long, global = true, value_enum)]
    pub log_level: Option<LogLevel>,

    /// Increase log verbosity: -v=info, -vv=debug, -vvv=trace.
    #[arg(short = 'v', long, global = true, action = ArgAction::Count)]
    pub verbose: u8,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Evaluate NSB at a single UTC instant.
    Point(PointArgs),
    /// Find UTC periods satisfying NSB bounds.
    Window(WindowArgs),
    /// Inspect CLI-owned site aliases.
    Sites(SitesArgs),
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum OutputFormat {
    Table,
    Json,
    Csv,
}

#[derive(Debug, Args)]
pub struct ObserverArgs {
    /// Exact Siderust observatory name or an NSB CLI alias such as PARANAL.
    #[arg(long, conflicts_with_all = ["lon", "lat", "height"])]
    pub site: Option<String>,

    /// Replace the bundled Siderust observatory catalog with this TOML catalog.
    #[arg(long, requires = "site")]
    pub observatory_catalog: Option<PathBuf>,

    /// Geodetic longitude in degrees, east-positive.
    #[arg(long, requires_all = ["lat", "height"], allow_hyphen_values = true)]
    pub lon: Option<f64>,

    /// Geodetic latitude in degrees, north-positive.
    #[arg(long, requires_all = ["lon", "height"], allow_hyphen_values = true)]
    pub lat: Option<f64>,

    /// Geodetic height above the ellipsoid in meters.
    #[arg(long, requires_all = ["lon", "lat"], allow_hyphen_values = true)]
    pub height: Option<f64>,
}

#[derive(Debug, Args)]
pub struct TargetArgs {
    /// Target right ascension in degrees (ICRS). Mutually exclusive with --alt/--az.
    #[arg(long, allow_hyphen_values = true, requires = "dec")]
    pub ra: Option<f64>,

    /// Target declination in degrees (ICRS). Mutually exclusive with --alt/--az.
    #[arg(long, allow_hyphen_values = true, requires = "ra")]
    pub dec: Option<f64>,

    /// Geometric altitude in degrees above the local astronomical horizon
    /// (`[-90, 90]`). Mutually exclusive with --ra/--dec. Atmospheric refraction
    /// is not applied.
    #[arg(long, allow_hyphen_values = true, requires = "az")]
    pub alt: Option<f64>,

    /// Geometric azimuth in degrees from North, increasing clockwise through
    /// East. Mutually exclusive with --ra/--dec.
    #[arg(long, allow_hyphen_values = true, requires = "alt")]
    pub az: Option<f64>,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum MoonlightModelArg {
    Jones2013,
    Ks1991,
}

#[derive(Debug, Clone, Copy, Default, ValueEnum)]
pub enum AirglowModelArg {
    /// Automatic experimental PALACE Oxygen planning selection (extrapolated beyond 60 degrees from the zenith).
    #[default]
    Automatic,
    /// Explicit continuum-only Paranal PALACE reference model.
    #[value(name = "paranal-palace-v1")]
    ParanalPalaceV1,
    /// Explicit PALACE continuum plus oxygen lines (vacuum wavelength; Automatic default).
    #[value(name = "paranal-palace-oxygen-v1")]
    ParanalPalaceOxygenV1,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum ZodiacalExtinctionArg {
    /// Noll et al. (2012) effective extinction of diffuse light.
    Noll2012,
    /// Direct transmission through the site atmosphere, without scattered light.
    DirectRayleighMie,
    /// Brightness above the atmosphere.
    None,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum StarlightExtinctionArg {
    /// Direct transmission plus first-order scattering, assuming a solar spectral shape.
    SolarShapeFirstOrder,
    /// Top-of-atmosphere map values, without attenuation or horizon.
    None,
}

/// The atmosphere of the site: a built-in profile or a TOML file.
#[derive(Debug, Clone)]
pub enum SiteProfileArg {
    BuiltIn(String),
    File(PathBuf),
}

impl FromStr for SiteProfileArg {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, String> {
        if Path::new(value).extension().is_some_and(|it| it == "toml") {
            Ok(Self::File(value.into()))
        } else if site_profiles::NAMES.contains(&value) || value == site_profiles::FACT {
            Ok(Self::BuiltIn(value.to_owned()))
        } else {
            Err(format!(
                "use {} or the path of a .toml file",
                site_profiles::NAMES.join(", ")
            ))
        }
    }
}

impl SiteProfileArg {
    /// Select this profile. Observatory names stay in the application layer.
    pub fn apply(&self, config: NsbModelConfig) -> anyhow::Result<NsbModelConfig> {
        match self {
            Self::BuiltIn(name) => Ok(site_profiles::apply(config, name)
                .expect("the parser admits only the names of built-in profiles")),
            Self::File(path) => {
                let text = std::fs::read_to_string(path)
                    .with_context(|| format!("read site profile {}", path.display()))?;
                let profile = SiteProfile::from_toml(&text)
                    .with_context(|| format!("invalid site profile {}", path.display()))?;
                Ok(config.with_site_profile(profile))
            }
        }
    }
}

#[derive(Debug, Args)]
pub struct ModelArgs {
    /// Components: comma-separated zodiacal, starlight, airglow, moon, twilight, or all.
    /// `all` leaves out `twilight`, which needs the Sun 11° below the horizon or lower.
    /// `starlight` uses the bundled production map; `--starlight-map` and
    /// `--starlight-manifest` provide a validated external override.
    #[arg(long, default_value = "all")]
    pub components: String,

    /// Atmosphere of the site, selected independently of its location:
    /// generic-clear-sky, cta-north, cta-south, magic (also FACT), hess, or a TOML file
    /// with your own values.
    #[arg(long, value_name = "NAME|FILE.toml", default_value = site_profiles::GENERIC_CLEAR_SKY)]
    pub site_profile: SiteProfileArg,

    /// Production starlight HEALPix CSV override selected with starlight.
    #[arg(long, requires = "starlight_manifest")]
    pub starlight_map: Option<PathBuf>,

    /// TOML provenance/validation sidecar for `--starlight-map`.
    #[arg(long, requires = "starlight_map")]
    pub starlight_manifest: Option<PathBuf>,

    /// Moonlight model.
    #[arg(long, value_enum, default_value_t = MoonlightModelArg::Jones2013)]
    pub moonlight_model: MoonlightModelArg,

    /// Airglow scientific model selection (`automatic` or an explicit model id).
    #[arg(long, value_enum, default_value_t = AirglowModelArg::Automatic)]
    pub airglow_model: AirglowModelArg,

    /// Explicit F10.7 override in solar flux units (disables automatic resolution).
    #[arg(long)]
    pub solar_radio_flux_sfu: Option<f64>,

    /// Pinned local `nsb-f107-store-v1` JSON dataset (ignored if `--solar-radio-flux-sfu` is set).
    #[arg(long)]
    pub f107_store: Option<PathBuf>,

    /// Checksum-pinned `nsb` vertical-emission-profile TOML (Van Rhijn is default).
    #[arg(long)]
    pub airglow_vertical_profile: Option<PathBuf>,

    /// Portable registered continuum calibration TOML (experimental; strict site/domain).
    /// It brings the atmosphere of its site.
    #[arg(long, conflicts_with = "site_profile")]
    pub airglow_calibration: Option<PathBuf>,

    /// Zodiacal atmospheric extinction model.
    #[arg(long, value_enum, default_value_t = ZodiacalExtinctionArg::Noll2012)]
    pub zodiacal_extinction: ZodiacalExtinctionArg,

    /// Atmospheric propagation of band-integrated Starlight.
    #[arg(long, value_enum, default_value_t = StarlightExtinctionArg::SolarShapeFirstOrder)]
    pub starlight_extinction: StarlightExtinctionArg,
}

#[derive(Debug, Args)]
pub struct PointArgs {
    /// Observation time in UTC RFC3339 format.
    #[arg(long)]
    pub time: String,

    #[command(flatten)]
    pub observer: ObserverArgs,

    #[command(flatten)]
    pub target: TargetArgs,

    #[command(flatten)]
    pub model: ModelArgs,
}

#[derive(Debug, Args)]
pub struct WindowArgs {
    /// Window start in UTC RFC3339 format.
    #[arg(long)]
    pub start: String,

    /// Window end in UTC RFC3339 format.
    #[arg(long)]
    pub end: String,

    #[command(flatten)]
    pub observer: ObserverArgs,

    #[command(flatten)]
    pub target: TargetArgs,

    /// Minimum allowed NSB radiance in ph cm^-2 ns^-1 sr^-1.
    #[arg(long)]
    pub min_nsb: Option<f64>,

    /// Maximum allowed NSB radiance in ph cm^-2 ns^-1 sr^-1.
    #[arg(long)]
    pub max_nsb: f64,

    /// Maximum Sun altitude in degrees for the pre-filter.
    #[arg(long, default_value_t = -18.0, allow_hyphen_values = true)]
    pub sun_altitude_max: f64,

    /// Minimum target altitude in degrees for the pre-filter.
    #[arg(long, default_value_t = 0.0, allow_hyphen_values = true)]
    pub target_altitude_min: f64,

    /// Require complete interval certificates; fail on unsupported dynamic components or uncertainty.
    #[arg(long)]
    pub certified: bool,

    /// Disable Sun and target-altitude pre-filters.
    #[arg(long)]
    pub no_pre_filter: bool,

    #[command(flatten)]
    pub model: ModelArgs,
}

#[derive(Debug, Args)]
pub struct SitesArgs {
    /// Replace the bundled Siderust observatory catalog with this TOML catalog.
    #[arg(long)]
    pub observatory_catalog: Option<PathBuf>,

    #[command(subcommand)]
    pub command: SitesCommand,
}

#[derive(Debug, Subcommand)]
pub enum SitesCommand {
    /// List all known site aliases.
    List,
    /// Show one site alias.
    Show { alias: String },
}
