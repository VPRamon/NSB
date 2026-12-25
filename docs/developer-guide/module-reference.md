# Module reference

Status: Current source-module inventory.
Audience: Developers and maintainers.
Scope: Responsibility and ownership of crate-level modules and important internal module groups.

This page maps source modules to their responsibility. Public API classification,
SemVer policy, and the snapshot gate are documented in
[Public API policy](public-api.md). Rustdoc remains the per-item reference.

## Workspace boundaries

| Crate | Responsibility | Runtime role |
| --- | --- | --- |
| `nsb` | Typed scientific models, component composition, point evaluation, threshold-window search, runtime assets, and scientific metadata | Linked by applications and the CLI |
| `nsb-cli` | User-facing parsing, site aliases, logging, and stable output rendering | Installed as the `nsb` executable |
| `nsb-gui` | Desktop explorer of the components over the sky and the night | Unpublished application; see its [README](../../crates/nsb-gui/README.md) |
| `nsb-instrument` | Photon rates per camera pixel from zodiacal light and airglow | Unpublished library; see its [README](../../crates/nsb-instrument/README.md) |
| `nsb-presets` | Observatory catalogue, aliases, and site profiles | Linked by `nsb-cli` and `nsb-gui` |
| `nsb-data-tools` | Offline acquisition, transformation, validation, reconciliation, and packaging of scientific data | Maintainer-only; never invoked by runtime evaluation |
| `scripts/coverage-gate.sh` | Overall and changed-production coverage gates over llvm-cov LCOV | CI/local quality tool; not a scientific runtime |
| `scripts/check-public-api.sh` | Public API snapshot integrity and baseline SemVer gates via `cargo-public-api` | CI/local quality tool; not a scientific runtime |

## `nsb` modules

### Crate-level modules

| Module | Visibility | Responsibility |
| --- | --- | --- |
| `data` | Public | Runtime scientific-data namespace |
| `data::bundled` | Public | Build-verified bundled-data registry generated from the validated manifest; no runtime TOML parsing |
| `components` | Public | Night-sky contributors and their typed inputs, outputs, metadata, and validation boundaries |
| `error` | Public | `NsbError` and the crate-wide `Result` alias |
| `evaluator` | Crate-private with selected root re-exports | Evaluator construction, point queries, component selection, and result metadata |
| `planning` | Crate-private with selected root re-exports | Observing-window preparation, astronomical filters, and threshold-window search |
| `site` | Public | Generic and named planning profiles, atmospheric assumptions, airglow scaling, calibration status, and canonical site-calibration evidence |
| `solar_activity` | Public | Offline F10.7 store loading and date-aware resolution |
| `spectra` | Crate-private | Shared physical spectra consumed by multiple components; currently owns the bundled solar spectral irradiance loader and typed `SolarSpectrum` |
| `transport` | Public (advanced) | Wavelength-resolved atmospheric transport: identity and direct Beer–Lambert paths with mandatory radiance-origin checks |
| `units` | Public | Canonical qtty facade plus NSB-specific typed quantities, calibration conventions, and scale-factor aliases |

### Component modules

| Module | Responsibility |
| --- | --- |
| `components::zodiacal` | Public `ZodiacalModel` source selection and independent `ZodiacalExtinction` propagation choice; concrete evaluator, brightness grid, spectrum construction, and component-only output remain internal |
| `components::starlight` | Public `StarlightProduct` selection plus advanced HEALPix map construction/inspection, production admission, provenance, and diagnostics; concrete evaluation remains internal |
| `components::airglow` | Continuum model, seasonal/nightly/solar corrections, selectable emitting-volume geometry, independent Noll attenuation, and site scaling |
| `components::moonlight` | Public `MoonlightModel` selection identity plus internal Jones 2013 spectral and Krisciunas–Schaefer 1991 evaluators |

### Evaluator modules

| Module | Responsibility |
| --- | --- |
| `evaluator::types` | Point query/result types, component masks, and immutable model configuration |
| `evaluator::core` | Evaluator initialization and the public point-evaluation facade |
| `evaluator::point` | Exact point composition for one observing instant |
| `evaluator::metadata` | Component maturity, provenance, validated domain, uncertainty, and diagnostic-band semantics |

### Planning modules

| Module | Responsibility |
| --- | --- |
| `planning::types` | Threshold queries/results and reusable `SiteWindowContext` |
| `planning::prepare` | Site/window and target-specific preparation |
| `planning::filters` | Candidate-window smoothing and airglow phase helpers |
| `planning::intervals` | Interval coalescing and inward UTC/TT conversion |
| `planning::discovery` | Primary adaptive search; strict mode accepts only sound interval enclosures |
| `planning::threshold` | Search orchestration and thin evaluator convenience wrappers |

## `nsb-cli` modules

| Module | Responsibility |
| --- | --- |
| `cli` | Clap definitions for global options and the `point`, `window`, and `sites` command families |
| `commands` | Thin handlers for `point`, `window`, and `sites` |
| `error` | User-facing CLI error classification and presentation |
| `logging` | Log-level resolution without contaminating machine-readable stdout |
| `output` | Stable table, JSON, and CSV rendering |
| `parsing` | Conversion of timestamps, coordinates, sites, components, thresholds, and model options into typed library values |

The CLI may translate and present library behaviour, but it must not implement
scientific models, coordinate algorithms, or threshold-search logic.

## `nsb-data-tools` modules

### Platform

| Module | Responsibility |
| --- | --- |
| `platform::artifact_store` | Durable temporary-write-and-rename persistence for generated artifacts and strict JSON state |
| `platform::checksum_io` | Algorithm-qualified checksums and integrity helpers |
| `platform::tool_logging` | Consistent maintainer-tool logging |

### Starlight products

| Module | Responsibility |
| --- | --- |
| `dataset::config` | Versioned TOML parsing and portable path resolution |
| `dataset::model` | Dataset, plan, artifact, validation, and run contracts |
| `dataset::pipeline` | Typed boundary between lifecycle infrastructure and dataset science |
| `dataset::engine` | Lifecycle, content-addressed run identity, integrity, recovery, reconciliation, and publication |
| `dataset::execution::scheduler` | Mockable Slurm submission and scheduler-state adapter |
| `dataset::slurm` | Slurm-array adapter for the shared Rust worker |
| `starlight::sources::inventory` | Strict normalization and pairing of the official GaiaSource and XP continuous inventories |
| `starlight::sources::acquisition` | Resumable verified downloads, content-addressed cache objects, and acquisition receipts |
| `starlight::map::accumulator` | Sparse HEALPix partition shards, exact accounting, and canonical-order reconciliation |

## Executable boundary

The sole executable and its four dataset workflows are documented in the
[dataset workflow](../maintainer-guide/datasets.md). Every extension must:

1. represent a durable capability;
2. keep reusable behaviour in its owning domain module;
3. define typed inputs and versioned outputs;
4. document resume/idempotency and exit-code semantics;
5. update the configuration contract and maintainer guide in the same change.

## `scripts/coverage-gate.sh`

| Concern | Responsibility |
| --- | --- |
| overall | Workspace and `nsb` line floors from LCOV (fail-closed if `nsb` is missing) |
| diff | Changed-production executable-line coverage from `git diff -U0` + LCOV |
| policy | Load floors and metadata from `coverage-policy.toml`; reject nonempty `exclusions.files` |

See [Coverage policy](coverage.md).

## Keeping this reference current

Update this page whenever a crate-level module is added, removed, renamed, or
changes ownership. CI and rustdoc remain authoritative for public symbols; this
page is authoritative for architectural intent.
