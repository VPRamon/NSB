# Public API policy (crate `nsb`)

Status: Public API snapshot and SemVer compatibility checks are active for the
release. Behavioral changes are covered by regression contracts.
`crates/nsb/api/public-api.txt` records the reviewed baseline and
`crates/nsb/api/API_FROZEN` activates snapshot and SemVer enforcement.
Audience: Library consumers, contributors, and release maintainers.
Scope: Intended public surface, forward-compatibility design, and enforced
API freeze via direct `cargo-public-api` checks (`scripts/check-public-api.sh`).

## Freeze status

The 0.1.0 public API is the initial compatibility baseline. The reviewed
surface is recorded in `crates/nsb/api/public-api.txt`, and
`crates/nsb/api/API_FROZEN` enables snapshot and SemVer enforcement.

Behavioral contracts that `cargo-public-api` cannot see (Airglow
selection/outcome, `ComponentMask::DEFAULT`/`ALL`, Starlight map ownership,
and site-profile maturity invariants) are covered by dedicated regression tests
under `crates/nsb/tests/`.

## Recommended application path

The normal `periods_below_threshold` and context variant now provide
step-free adaptive discovery with the complete physical models, exact radiance validation,
and a documented empirical model-resolution contract. They do not claim
continuous-time certification. Python exposes the same behavior; CLI `window` uses it by default.
Explicit adaptive methods evaluate the same search. Resource/numerical failures
return an error without a partial schedule. The independent scanner is test-only.
Inclusive band methods
are additive; CLI minimum constraints use joint band discovery to avoid unsafe
subtraction of independently contracted intervals.

The separate `periods_below_threshold_certified` methods require sound interval
classification for every eligible region, with no scan fallback. Certificates
currently cover Starlight without atmospheric propagation, the empty sum and prepared Moon-down intervals;
active dynamic components remain unsupported by this strict contract. Native
UTC conversion contracts inward; Python and CLI own their representation limits.
See [search contracts and limitations](../specifications/adaptive-search.md).

Most callers should prefer the intended **core API**:

1. Construct an [`NsbEvaluator`](../../crates/nsb/src/evaluator/core.rs) from
   [`NsbModelConfig`](../../crates/nsb/src/evaluator/types.rs) presets or builders.
2. Build a [`PointQuery`](../../crates/nsb/src/evaluator/types.rs) or
   [`ThresholdQuery`](../../crates/nsb/src/planning/types.rs) with constructors
   (`::new`, `with_*`), not struct literals. For many directions at one place and time,
   take one [`Sky`](../../crates/nsb/src/evaluator/sky.rs) from `NsbEvaluator::sky`.
3. Read [`NsbResult`](../../crates/nsb/src/evaluator/types.rs) /
   [`ThresholdQueryResult`](../../crates/nsb/src/planning/types.rs) and per-component
   [`NsbComponentMetadata`](../../crates/nsb/src/evaluator/metadata.rs).

The [examples](../../crates/nsb/examples/README.md) are complete programs for this path.

Typical imports from the crate root:

| Task | Primary types |
| --- | --- |
| Point evaluation | `NsbEvaluator`, `PointQuery`, `ComponentMask`, `Observer`, `Target`, `TargetDirection`, `HorizontalTarget`, `DEG` |
| Many directions at one instant | `Sky` |
| Threshold / window search | `ThresholdQuery`, `ThresholdQueryResult`, `SiteWindowContext` |
| Model configuration | `NsbModelConfig`, `AirglowModel`, `AirglowSelection`, `MoonlightModel`, `StarlightProduct`, `StarlightExtinction`, `GroundStarlight`, `StarlightPropagation`, `ZodiacalModel`, `ZodiacalExtinction`, `SiteProfileTag`, `SiteProfile`, `GenericClearSky`, `CalibrationStatus` |
| Site profiles | `SiteProfile::<GenericClearSky>::generic_clear_sky()`, `SiteProfile::<P>::planning(...)` with caller-defined `P: SiteProfileTag`, `SiteProfile::custom(...)` and `SiteProfile::from_toml(...)` with a run-time name; `AtmosphericConditions` and `CustomSite` under `nsb::site` |
| Scientific maturity | `NsbComponentMetadata`, `ComponentCalibrationStatus`, `BandDiagnostic` |
| Errors | `NsbError`, `Result` |

## API classification

Every root re-export and public nested module path should be intentional. Items
fall into one of four intended classes.

### Core API

Intended for normal integrations and to become stable at the public API freeze.

Includes evaluator types (`NsbEvaluator`, `Sky`, queries, results, `ComponentMask`,
`Observer`, `Target`, `TargetDirection`, `HorizontalTarget`), opaque
`NsbModelConfig` with getters/builders,
model-selection enums (`AirglowModel`, `AirglowSelection`, `MoonlightModel`,
`ZodiacalModel`, `ZodiacalExtinction`, `StarlightProduct`,
`StarlightExtinction`), `SiteProfileTag`,
`SiteProfile`, `GenericClearSky`, `CalibrationStatus`, crate version constants
(`NSB_VERSION`, `MODEL_VERSION`), and
the [`DEG`](../../crates/nsb/src/lib.rs) re-export used in
documented equatorial constructors. Site profile detail types also live under
`nsb::site`. Observatory-named planning presets are not part of the core API.

### Advanced API

Intended for a concrete specialized configuration or inspection need that the
evaluator cannot express through its defaults. Airglow's public scientific model
selector is root-exported as `AirglowModel`; the advanced
`components::airglow` route also exposes geometry/profile types that configure
`NsbModelConfig::with_airglow_geometry`. Direct geometry evaluation,
integrator-resolution controls, and geometry-metadata construction are internal
validation/runtime details. `Airglow`, `AirglowContinuum`, and their
component-only output are implementation details; applications evaluate Airglow
through `NsbEvaluator` results.

Airglow separates **selection policy** (`AirglowSelection::{Automatic,
Explicit}`) from **scientific model identity** (`AirglowModel`) and from
**evaluation outcome** (`AirglowEvaluationOutcome`). Defaults use `Automatic`;
until NSB has a global climatological model, automatic policy resolves to
the temporary Paranal-derived **PALACE Oxygen** planning fallback
(`ParanalPalaceOxygenV1`) with typed
`AirglowFallbackReason::GlobalPlanningModelUnavailable` in
`NsbComponentMetadata::airglow_selection`. Explicit continuum-only
`ParanalPalaceV1` remains supported. Explicit `with_airglow_model` /
`with_airglow_selection(Explicit(...))` wins and never silently switches models.
`describe_components()` reports selection metadata only and must not invent
`airglow_evaluation`. Both enums are `#[non_exhaustive]` so later validated
models and climatology can extend the contract without redesigning
`NsbModelConfig`.

The concrete continuum/evaluator remains internal. Scientific model identity is
separate from `AirglowGeometryModel` (line-of-sight/emitting-volume geometry)
and site profiles (assumptions and evidence-backed maturity via typed
`SiteProfile<P>`). Evaluated
Airglow metadata exposes selection kind, requested/resolved model, typed
fallback state, and physical outcome while asset provenance/schema/checksum,
geometry metadata, site maturity, and `MODEL_VERSION` retain their distinct
meanings. Resolved model identity lives only under `airglow_selection`
(no duplicate `airglow_model` metadata field).

Moonlight follows the same runtime-selection architecture at a smaller public
surface. `MoonlightModel` is root-exported from the Moonlight component domain,
is `#[non_exhaustive]`, and is the durable scientific selection contract.
`NsbModelConfig::default()` deterministically selects
`MoonlightModel::Jones2013Spectral`; callers can select either that
wavelength-resolved model or the deliberately supported published
`MoonlightModel::KrisciunasSchaefer1991` reference model with
`with_moonlight_model` and inspect the choice with `moonlight_model`.

The concrete Jones and Krisciunas–Schaefer evaluator types, `MoonOutputs`,
`DEFAULT_K_EXT`, model-specific range-search helpers/constants, and the Jones
extinction-scale tuning hook are implementation or validation details rather
than a second public evaluation API. Applications evaluate Moonlight through
`NsbEvaluator` and receive the shared `NsbComponent` result contract.

Moonlight scientific model identity is independent from site-profile selection.
For Jones 2013, site profiles select the atmospheric assumptions used by the
spectral model. The K&S 1991 published-reference path instead preserves its
validated fixed `k = 0.172 mag/airmass` parameterization, so selecting a site
profile does not change K&S numerics. In neither case does a profile silently
replace the selected `MoonlightModel`. The CLI model audit reports the selection
through the canonical `MoonlightModel::as_str()` identity. Adding a
component-specific Moonlight model field or a generic cross-component identity
framework is deferred to the separate metadata review.
Starlight deliberately differs from Airglow and Moonlight: the durable public
choice is a data product, not a scientific-model implementation. The
`#[non_exhaustive] StarlightProduct` enum is owned by `components::starlight`
and root-exported for normal configuration. It selects the validated bundled
Gaia DR3 XP product, an explicit caller experimental map, or a manifest-admitted
validated external map. `NsbModelConfig::with_starlight_product` configures the
selection and `starlight_product()` inspects it.

`StarlightExtinction` independently selects how the map value is carried to the
ground (`with_starlight_extinction`, `starlight_extinction()`).
`NsbEvaluator::starlight_propagation` returns that propagation for one place and
instant, and `GroundStarlight::towards` its two terms in any direction, for callers
that draw whole-sky images.
`StarlightSpectrum` states how the light of an integrated map is divided among
wavelengths (`with_starlight_spectrum`, `starlight_spectrum()`). Sub-bands of
Starlight are an error until the caller accepts one, and
`NsbEvaluator::starlight_band_propagation` returns their propagation.

The concrete directional `Starlight` evaluator and `StarlightOutputs` are
runtime implementation details. Applications evaluate Starlight through
`NsbEvaluator` and receive the shared `NsbComponent` contract. Advanced callers
may construct or inspect `StarlightMap` / `StarlightPixel`, load
`ValidatedStarlightMap`, and retain `StarlightProvenance` /
`StarlightValidationDiagnostics`. `StarlightMap::pixel_at` is an inspection API;
the target-to-Galactic transform and component radiance evaluation remain owned
by `NsbEvaluator`.

Zodiacal follows the component-owned selector pattern while preserving a
scientifically important independent propagation dimension. The
`#[non_exhaustive] ZodiacalModel` enum is root-exported and currently contains
`ZodiacalModel::Leinert1998`, with stable identity `leinert-1998`.
`NsbModelConfig::generic_clear_sky()` selects it deterministically;
`with_zodiacal_model` and `zodiacal_model` provide the supported
configuration/inspection contract.

`ZodiacalExtinction` is not a scientific source-model identity. It independently
selects atmospheric propagation: `Noll2012Approx` is the default,
`DirectRayleighMie` applies direct transmission with the site atmosphere, and
`None` disables attenuation. Callers use `with_zodiacal_extinction` and
`zodiacal_extinction`. The evaluator reports the selected source model and
propagation truthfully in provenance, and the CLI model audit exposes both
machine-readable identities.

The advanced `nsb::transport` module is the reusable atmospheric-transport
foundation. It provides identity transport and direct wavelength-dependent
Beer–Lambert extinction, applied only through origin-checked spectral APIs
(`apply_energy_spectral` / `apply_photon_spectral`). Its `single` and `multiple`
submodules are experimental reference solvers for scattered light. Zodiacal
evaluation uses this module with `ZodiacalExtinction::DirectRayleighMie`; its default
remains a component-specific path. See
[Atmospheric transport](../specifications/atmospheric-transport.md),
[single scattering](../specifications/single-scattering.md) and
[multiple scattering](../specifications/multiple-scattering.md).

The concrete `ZodiacalLight` evaluator, `ZodiacalOutputs`, the removed
wavelength-resolved `ZodiacalSpectrum` application surface, custom brightness
grid/source injection, and solar-spectrum replacement are implementation or
validation details. The first release deliberately does not freeze caller-
supplied grids or spectra because they have no product-admission, validation, or
runtime-provenance contract comparable to Starlight. Applications evaluate
Zodiacal light through `NsbEvaluator` and receive the shared `NsbComponent`
contract.

Other advanced component models and offline F10.7 store types remain available
through their deliberate component or `solar_activity` routes.

### Scientific metadata / provenance API

Read-mostly records describing maturity, calibration, asset identity, and
diagnostics. Fields may grow; structs are `#[non_exhaustive]` where noted.

Includes `data::bundled`, `NsbComponentMetadata`, site-calibration asset
types, starlight provenance/validation records, solar-activity resolution
metadata, `BandDiagnostic`, and persisted schema-version constants such as
`components::airglow::VERTICAL_EMISSION_PROFILE_SCHEMA_VERSION` and
`F107_STORE_SCHEMA_VERSION`.

The Siderust dependency provenance exports
[`SIDERUST_VERSION`](../../crates/nsb/src/lib.rs) and
[`SIDERUST_SOURCE`](../../crates/nsb/src/lib.rs) identify the package actually
resolved by the locked workspace. They must agree with `crates/nsb/Cargo.toml`
and `Cargo.lock`.

### Implementation detail / not supported

These must remain `pub(crate)` or private:

- Noll extinction helper functions and internal geometry integrator constants
- Bundled asset filesystem paths and internal date/storage helpers
- Unit conversions and internal units such as the rayleigh
- Moonlight concrete evaluators, component-only outputs, tuning constants, and model-specific search helpers
- Starlight concrete evaluator/component-only output and the removed `StarlightModel` naming
- Zodiacal concrete evaluator/output, custom brightness-grid injection, and solar-spectrum replacement
- `reference` and internal spectral/threshold-search orchestration

If a needed type is missing from the intended supported classes above, open an
issue before depending on a newly discovered path.

## Dependency types at the boundary

NSB deliberately exposes types from **Siderust**, **qtty**, **Optica**, and
**tempoch** at public boundaries when those types are the correct domain model.
NSB should not wrap or erase physical units merely to hide dependencies. For
physical quantities, `nsb::units` is the canonical facade: internal NSB code and
downstream workspace crates should prefer it over importing `qtty` directly.

Re-export policy:

| Dependency symbol | Policy |
| --- | --- |
| `qtty` | Re-exported as `nsb::units::qtty`; common qtty quantity modules are also available directly under `nsb::units` |
| `siderust::qtty::DEG` | Re-exported as `nsb::DEG` for documented constructors |
| `Geodetic<ECEF>`, `SphericalDirection<EquatorialMeanJ2000>` | Type aliases `Observer`, `Target` |
| `SphericalDirection<Horizontal>` | Type alias `HorizontalTarget`; with `Target` as variants of `TargetDirection` |
| `Time<UTC>`, `Period<UTC>`, radiance and spectral quantity units | May appear in public signatures |
| Other Siderust frames/catalog helpers | Import from Siderust when needed |

## Forward-compatibility design

These rules are already useful before the freeze because they reduce avoidable
future breakage.

### Caller-constructed structs

`PointQuery`, `ThresholdQuery`, and `NsbModelConfig` are `#[non_exhaustive]`.
`StarlightPixel`, `StarlightProvenance`, and `StarlightValidationDiagnostics`
are also non-exhaustive records; construct maps/provenance through their public
constructors and builders rather than external struct literals.

- **Outside** the `nsb` crate: use `::new` and `with_*` builders (or field
  assignment on values returned from builders). Struct literals and functional
  update (`..base`) are intentionally rejected.
- **Inside** the `nsb` crate: struct literals remain valid for internal tests.

`NsbModelConfig` fields are private. Inspect choices through getters and mutate
configuration only via `with_*` builders.

### Result and metadata records

`NsbResult`, `ThresholdQueryResult`, `NsbComponent`, metadata structs, and most
status enums are `#[non_exhaustive]`. Prefer field access over exhaustive
destructuring so new diagnostics can be added later without unnecessary breaks.

### Closed contracts

Some scientific taxonomies are intentionally closed:

- `F107Kind` (serde store schema with `deny_unknown_fields`)

### `ComponentMask::DEFAULT` / `ALL` compatibility

`ComponentMask` is a bitflags composition contract. After freeze:

- `DEFAULT` is the **frozen first-release default composition** (zodiacal,
  airglow, moonlight, and starlight when a production map is bundled).
- `ALL` is an **alias of that same frozen set**, not “every component the crate
  ever implements.”
- Newly introduced physical components (`ComponentMask::TWILIGHT` is the first, #159) are
  **opt-in** after freeze. Adding a new bit must not silently change scientific
  results for callers that use `DEFAULT` / `ALL` / `PointQuery::new` defaults.
- Intentional default-composition changes require an explicit model-contract /
  version change, release notes, and regression updates.

### Starlight map ownership

`StarlightProduct::{ExperimentalMap, ValidatedExternalMap}` hold
`Arc<…>` shared ownership so evaluator construction from a caller-provided map
does not deep-copy HEALPix pixel data. Prefer
`with_shared_experimental_map` / `with_shared_validated_external_map` when the
caller already owns an `Arc`.

### `NsbError`

`NsbError` is `#[non_exhaustive]`. Consumers should match the variants they need
and retain a wildcard arm.

### Site profiles

Observatory location and scientific profile are separate concerns. The core crate
exports [`SiteProfileTag`](../../crates/nsb/src/site/mod.rs),
[`SiteProfile<P>`](../../crates/nsb/src/site/mod.rs), and
[`GenericClearSky`](../../crates/nsb/src/site/mod.rs). Application crates define
zero-sized marker types implementing `SiteProfileTag`; `const NAME` is
presentation and serialization metadata only — it does not select behavior or
maturity.

Construct profiles with
`SiteProfile::<GenericClearSky>::generic_clear_sky()` or
`SiteProfile::<P>::planning(representative_altitude, atmosphere, provenance)`.
When the name is known only at run time, `SiteProfile::from_toml(text)` reads the
[site-profile file](../user-guide/observatory-customization.md#the-atmosphere-of-your-site)
and `SiteProfile::custom(name, surface_pressure, aerosol, provenance)` takes the same
values with their types. The pressure and the aerosol are optional. Both functions give
a `SiteProfile<CustomSite>`.
The planning constructor validates finite altitude, physical atmospheric inputs
(including pressure), and non-empty provenance, returning `Result`. Attach a
profile through `NsbModelConfig::with_site_profile`, which type-erases internally;
inspect metadata with `site_profile_name()` and component calibration getters.

Public constructors produce only `CalibrationStatus::GenericFallback` or
`PlanningPreset`. External markers cannot construct
`CalibrationStatus::Calibrated` through the public API: a profile cannot promote
its own evaluator metadata to production. A future calibrated path must connect
to the repository's evidence/admission contract. The CTAO North/South presets are
site-profile files that the applications and the Python binding read. The Rust API of
the core crate does not export them.

Profile resolution, resolved atmosphere, and Airglow template selection remain
internal. Evaluation always uses the bundled Paranal-derived continuum; profile
metadata cannot claim a custom Airglow template.

## Public API CI lifecycle

[`scripts/check-public-api.sh`](../../scripts/check-public-api.sh) drives the
pinned `cargo-public-api` checks directly.

For the frozen public baseline, CI enforces:

1. **Snapshot integrity** — `public-api.txt` must exist, be non-empty, and
   match the API generated from HEAD.
2. **SemVer gate** — when a valid frozen base revision is supplied,
   `cargo public-api diff $BASE..HEAD` runs with `--deny=removed --deny=changed`.
   Reviewed changes of a signature are recorded in
   `crates/nsb/api/signature-migrations.json`, each as one exact before/after pair:
   the four query signatures of the horizontal targets, and two Starlight methods
   that changed before any release had them. Only when the historical
   snapshot still contains those old signatures does the structural diff allow
   changes; an additional line-preservation check rejects every unrelated
   removed or changed historical item. Updating the current snapshot cannot
   bypass that check. Ordinary additions require no exception maintenance.
   Comparisons whose base already includes the migrations use both deny flags.
3. **Forbidden-API guard** — deliberately excluded public implementation
   details remain absent.

For pull requests, `$BASE` is the PR base SHA. For pushes, it is the commit
before the push. Local checks may pass an explicit revision with `--base`.
Invalid `BASE == HEAD` comparisons fail closed.

To refresh the snapshot after an intentional compatible API addition:

```bash
rustup toolchain install nightly-2026-09-02
cargo install cargo-public-api --locked --version 0.50.1
scripts/check-public-api.sh --write
git add crates/nsb/api/API_FROZEN crates/nsb/api/public-api.txt
```

Breaking changes require an explicit release-version decision. Snapshot equality
and historical SemVer checks remain enforced for every frozen comparison.

### Automatic Oxygen domain and planning

In v0.2.0 Automatic and explicit Oxygen enforce the same standard continuum
geometry at evaluator construction (`NsbError::Unsupported` for other geometry).
Oxygen remains Experimental and limited to zenith distance ≤60°. Point/band
queries and planning evaluations outside the domain return the model's explicit
`NsbError::OutOfRange` (Python `nsb.OutOfRangeError`, CLI failure); no implicit continuum substitution occurs.
Restrict a scan or track to that domain, or choose `ParanalPalaceV1` explicitly
for historical continuum coverage. Selection metadata still distinguishes
Automatic from explicit Oxygen even when radiances are identical.

### Horizontal query migration

Existing `PointQuery::new(observer, time, target)` and
`ThresholdQuery::new(observer, target, window, threshold)` calls with an
equatorial `Target` remain source compatible through `Into<TargetDirection>`.
The public `target` fields change type: direct assignments need
`query.target = target.into()`, and equatorial field readers use
`query.target.as_equatorial()`. These are intentional source-breaking changes
for field users despite the structs being non-exhaustive. The exact exception
records that migration; it does not authorize future changes to these fields or
constructors. No new public signature changes are introduced by the fixes.
