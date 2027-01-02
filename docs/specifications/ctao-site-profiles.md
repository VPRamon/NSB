# Site-profile assumptions

Status: Current planning-preset contract (application / CLI layer).
Audience: Planning users of CTAO, MAGIC, FACT and H.E.S.S., reviewers, and maintainers.
Scope: Built-in planning-profile assumptions, exposed metadata, and
promotion requirements.
Non-goals: This document does not claim site calibration for any observatory.
The generic `nsb` library does not own these presets in its public API.

NSB distinguishes generic clear-sky fallbacks from named scientific profiles
through `SiteProfile<P>` values and `CalibrationStatus`. Names are metadata only.
Profile resolution is an internal concern. The presets are
[files](../../crates/nsb/site-profiles) in the
[format that any observatory can use](../user-guide/observatory-customization.md#the-atmosphere-of-your-site).
The command line, the desktop explorer and the Python binding read them. The Rust API
of the core library does not export them.

A site profile is not an observatory identifier. Siderust
observatory/catalog selection answers **where the observer is**; a
`SiteProfile<P>` answers **which NSB scientific assumptions and evidence-backed
maturity are used**.
Selecting `--site CTAO-N`, `--site CTAO-S`, `--site PARANAL`, ORM, or arbitrary
coordinates does not select a scientific profile. The CLI defaults to
`generic-clear-sky` unless `--site-profile` is supplied explicitly.

The current CTAO entries are **planning presets**, not fully site-calibrated
science products. They exist so CTAO call sites can select explicit assumptions
and inspect provenance instead of implicitly using generic assumptions. Their
maturity remains `PlanningPreset` until the scientific gate in issue #38 is
completed.

## Profiles

| Profile | Layer | Status | Atmosphere | Airglow |
| --- | --- | --- | --- | --- |
| `SiteProfile::<GenericClearSky>::generic_clear_sky()` / `NAME` `generic-clear-sky` | core `nsb` | `GenericFallback` | Average pressure at the height of the observer, and the clean continental aerosol of Hess et al. (1998) above that height: optical depth 0.064 at sea level, 0.018 at 2,000 m and 0.014 at 4,200 m, at 550 nm, with Ångström exponent 1.24. | Bundled PALACE v1.0 Paranal continuum (`crates/nsb/data/airglow_palace_v1.dat`) and oxygen lines (`crates/nsb/data/airglow_palace_oxygen_v1.json`) with neutral site scale; generic/planning proxy even at Paranal. |
| CLI `--site-profile cta-north`, name `ctao-north-planning` | `ctao-north-planning.toml` | `PlanningPreset` | 788 hPa and optical depth 0.030 at 532 nm, the average pressure and the mean of clear nights in seven years of lidar at the MAGIC site, 2,200 m (Fruck et al. 2022). Ångström exponent 1.75, the middle of the range without dust at Izaña. | Same bundled airglow with neutral scale; no CTA-N-specific calibration is bundled yet. |
| CLI `--site-profile cta-south`, name `ctao-south-planning` | `ctao-south-planning.toml` | `PlanningPreset` | 785 hPa, from the atmospheric profile of the CTAO simulation models at 2,185 m. Optical depth 0.0273 at 550 nm and Ångström exponent 1.38, measured at Cerro Paranal, 450 m higher (Patat et al. 2011). | Same bundled airglow with neutral scale; no CTA-S-specific calibration is bundled yet. |

None of these aerosols is a measurement of the site on a given night. The moonlit sky is
the one that depends on them. This is the change of the mean sky above 30.5° of altitude
when the aerosol of a CTAO preset is multiplied, over four dark and two moonlit nights of
2026:

| Aerosol | Dark sky, South / North | Moonlit sky, South / North |
| --- | ---: | ---: |
| none | +0.6 % / +0.3 % | −19.5 % / −18.4 % |
| × 0.5 | +0.3 % / +0.1 % | −9.6 % / −9.0 % |
| × 2 | −0.6 % / −0.3 % | +17.9 % / +16.5 % |
| × 4 | −1.9 % / −0.9 % | +49.5 % / +44.4 % |

The mean at La Palma has a standard deviation of −0.013 and +0.021 among clear nights and
a systematic uncertainty of 0.01. The transmission tables of the CTAO simulation models
come from standard hazes, not from measurements, and have more aerosol: about 0.09 in the
South and 0.05 in the North at 450 nm. If the night matters, use a
[file with its own values](../user-guide/observatory-customization.md#the-atmosphere-of-your-site).

Paranal provenance records the empirical lineage of the bundled airglow data. It is
not evidence that the generic model is automatically calibrated at Paranal or
that CTAO-S inherits a Paranal calibration.

## MAGIC, FACT and H.E.S.S.

| Profile | Status | Atmosphere |
| --- | --- | --- |
| CLI `--site-profile magic` or `fact`, name `magic-planning` | `PlanningPreset` | 788 hPa and optical depth 0.030 at 532 nm above the MAGIC lidar (Fruck et al. 2022), exponent 1.75. The same values as CTAO-North, which rests on the same measurement. |
| CLI `--site-profile hess`, name `hess-planning` | `PlanningPreset` | Optical depth 0.038 at 500 nm, exponent 1.24, **derived** as below. Pressure from the height of the observer: 818 hPa at 1,800 m. |

Both use the bundled airglow with neutral scale. Neither includes a telescope response.

### How the H.E.S.S. aerosol is derived

Preuß et al. (2001, [astro-ph/0107120](https://arxiv.org/abs/astro-ph/0107120), §5)
followed stars through the air at a farm 14 km from the site, at 1,800 m, between 23 June
and 3 July 2000. For the vertical they give a total transmission with errors of 3 to 4 %.
Molecular scattering (Bodhaine et al. 1999, at 817.8 hPa) and the Chappuis band of ozone
are removed from it:

| Wavelength | Total transmission | Total optical depth | Molecules | Ozone | Aerosol |
| --- | ---: | ---: | ---: | ---: | ---: |
| 360 nm | 0.60 | 0.511 | 0.452 | 0.000 | 0.059 |
| 400 nm | 0.72 | 0.329 | 0.291 | 0.000 | 0.038 |
| 450 nm | 0.80 | 0.223 | 0.178 | 0.002 | 0.043 |
| 500 nm | 0.84 | 0.174 | 0.116 | 0.009 | 0.050 |

A least-squares fit of the last column with an exponent of 1.24 gives 0.038 at 500 nm.
The exponent is the one of the generic aerosol: these data do not determine it. An error of
0.035 in a transmission moves the optical depth by about 0.04 to 0.06, so the aerosol may
be zero or twice the value. It is a winter campaign. Biomass burning around September
(Hahn et al. 2014, [arXiv:1502.01182](https://arxiv.org/abs/1502.01182)) adds aerosol
that this preset does not have. A measured clear-night climatology of the site should
replace it.

## API usage

The moonlight model is a separate choice:

```rust
use nsb::{CalibrationStatus, MoonlightModel, NsbEvaluator, NsbModelConfig};
use nsb_presets::site_profiles::ctao_south_planning;

let config = NsbModelConfig::generic_clear_sky()
    .with_site_profile(ctao_south_planning())
    .with_moonlight_model(MoonlightModel::Jones2013Spectral);
assert_eq!(config.site_profile_name(), "ctao-south-planning");
assert_eq!(
    config.airglow_calibration_status(),
    CalibrationStatus::PlanningPreset,
);
assert!(!config.is_airglow_site_calibrated());
let evaluator = NsbEvaluator::with_config(config).unwrap();
```

Other observatories write their own file, as in the example
[`custom_observatory`](../../crates/nsb/examples/custom_observatory.rs).

Concrete Moonlight evaluator types are internal; normal evaluation goes through
`NsbEvaluator`. Jones consumes the selected profile's wavelength-resolved
Rayleigh/Mie inputs. Krisciunas & Schaefer remains the validated published
reference parameterization with fixed `k = 0.172 mag/airmass`; selecting a site
profile does not change its numerical result. The profile never selects or
rewrites the scientific `MoonlightModel`.

CLI location and scientific-profile selection are intentionally separate:

```bash
# CTAO-S geometry, generic Airglow maturity (default)
nsb-cli point --site CTAO-S ...

# CTAO-S geometry with explicit CTAO-S planning assumptions
nsb-cli point --site CTAO-S --site-profile cta-south ...
```

The second command selects a planning preset. Neither command claims a calibrated
CTAO-S Airglow model.

## Maturity invariants

The Airglow maturity selected by a site profile is not upgraded by
operational inputs. In particular, none of the following can promote a profile to
`Calibrated`:

- observer coordinates or observatory identity;
- Van Rhijn versus caller-provided vertical-emission geometry;
- automatic, dataset-backed, or explicit F10.7;
- atmospheric pressure/Rayleigh/Mie assumptions or extinction/scattering
  configuration; or
- caller-provided atmospheric planning assumptions.

Those values may change the numerical result or provenance fields. Calibration
maturity changes only through an explicit scientific profile/evidence path.
Public constructors and site-profile files create only `GenericFallback` or
`PlanningPreset` profiles; external `SiteProfileTag` implementations cannot construct
`Calibrated` through the public API. Airglow template identity and scaling are
internal because evaluation always uses the bundled continuum; profile `NAME`
metadata therefore cannot claim a custom or unevaluated Airglow asset.

## Validation contract

A profile may be promoted from `PlanningPreset` to `Calibrated` only after the
crate bundles or references reproducible site-specific validation inputs for:

1. surface pressure and altitude assumptions;
2. Rayleigh scale height;
3. aerosol/Mie optical-depth and phase-function parameters;
4. airglow continuum scale and temporal/seasonal corrections;
5. regression tests showing the calibrated profile changes moonlight and airglow
   predictions against documented reference data.

Until then, CTAO users should treat the application-layer CTA profiles as
explicit, inspectable planning defaults. Supplying a custom continuum or
operational scale alone is not an alternative calibration path.

## Versioned calibration asset

`SiteCalibrationAsset` schema v1 is the fail-closed evidence contract for future
calibrated site profiles (including CTAO-N and CTAO-S). A valid asset records:

- one stable calibration identifier and explicit site string;
- an inclusive date interval and wavelength domain;
- representative altitude, surface pressure, Rayleigh scale height, aerosol
  optical depth at 550 nm, and Ångström exponent with one-sigma uncertainties;
- an airglow continuum scale and uncertainty, plus an explicit declaration of
  whether a temporal or seasonal correction is applied;
- one or more repository-relative immutable references with source, license and
  lowercase SHA-256;
- explicit scientific or operational limitations.

The parser rejects unknown fields, unsupported schemas, malformed identifiers,
invalid dates, non-finite or out-of-domain physical values, inconsistent airglow
correction metadata, duplicate references, unsafe paths, and missing provenance.
The schema rejects the reserved `generic-clear-sky` site id, so a generic
fallback cannot be mislabelled as a named-site calibration.

Example structure:

```toml
schema_version = 1
calibration_id = "ctao-south-reference-v1"
site = "ctao-south"
limitations = ["Valid only for the documented clear, moonless sample."]

[validity]
valid_from = "2025-01-01"
valid_through = "2025-12-31"
wavelength_nm = [300, 650]

[atmosphere]
representative_altitude_m = 2150.0
representative_altitude_uncertainty_m = 10.0
surface_pressure_hpa = 743.0
surface_pressure_uncertainty_hpa = 5.0
rayleigh_scale_height_km = 8.0
rayleigh_scale_height_uncertainty_km = 0.2
aerosol_optical_depth_550_nm = 0.03
aerosol_optical_depth_uncertainty_550_nm = 0.01
angstrom_exponent = 1.0
angstrom_exponent_uncertainty = 0.2

[airglow]
continuum_scale = 1.05
continuum_scale_uncertainty = 0.10
temporal_correction_applied = false

[[references]]
id = "ctao-south-atmosphere"
path = "site-calibration/ctao-south/atmosphere-v1.csv"
sha256 = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
source = "Documented CTAO-South atmospheric reference release"
license = "Redistribution terms recorded with the reference asset"
```

Parsing and validation are available through
`SiteCalibrationAsset::from_toml_str`. Passing this structural contract is
necessary but not sufficient for promotion. A later site-specific issue must
bundle the referenced bytes, define numerical validation tolerances, demonstrate
regressions against trusted observations, and explicitly connect the approved
asset to a new calibrated runtime profile. Existing CTAO North/South application
presets remain planning presets and issue #38 remains open.
