# Architecture and modules

Status: Current high-level software architecture.
Audience: Developers and maintainers.
Scope: Crate boundaries, runtime data flow, module ownership, and extension points.

## System view

```text
user or scheduler
      |
      +--> nsb-cli -----------------------------------+
      |     parsing, site aliases, output, logging    |
      |                                               v
      +-------------------------------------------> nsb
                                                    typed queries
                                                    component models
                                                    point evaluation
                                                    observing-window planning
                                                    runtime metadata
                                                        ^
                                                        |
reviewed runtime assets <--- packaging/validation <--- nsb-data-tools
```

Runtime evaluation is local and deterministic. `nsb` does not download
catalogues or create scientific assets. `nsb-data-tools` produces reviewed
artifacts offline, and runtime builds admit only assets registered through the
manifest and build-time checks.

## `nsb`: runtime scientific library

### Public top-level modules

| Module | Responsibility |
| --- | --- |
| `data::bundled` | Public runtime ownership of the build-verified bundled-data registry and embedded scientific data selection |
| `components` | Physical and empirical contributors to the night-sky background |
| `error` | Typed library errors and the crate result alias |
| `evaluator` | Point NSB evaluation, model construction, and component composition |
| `planning` | Observing-window preparation, astronomical filters, and threshold search |
| `site` | Built-in atmospheric and airglow profile metadata with explicit maturity |
| `transport` | Generic atmospheric propagation of spectral radiance (identity and direct paths) |

Internal `spectra` and `units` modules support the public surface
without becoming independent operational APIs. `spectra` has the wavelengths at which
every component is summed, and `site::air_column` the optical depths of the air at
those wavelengths. Threshold-search orchestration lives under `planning`.

### Atmospheric transport

```text
sky emission
    ↓
atmospheric transport (`nsb::transport`)
    ↓
ground-level spectral radiance
    ↓
future instrument response (#189)
```

Siderust owns airmass, Rayleigh/Mie optical depth, Beer–Lambert transmission,
ozone tables, and phase-function primitives. NSB's `transport` module composes
those primitives into typed identity and direct-transmission models with
model-only scientific metadata. Single in-scattering remains an architectural
goal and is **not** part of the frozen public API.

Component integration with generic transport is intentionally incremental: Zodiacal uses it
when `ZodiacalExtinction::DirectRayleighMie` is selected, Airglow retains Noll in-atmosphere scattering, Moonlight
retains Jones/KS91 embedded scattering, and Starlight applies `StarlightExtinction` to a TOA map product.
See [Atmospheric transport](../specifications/atmospheric-transport.md).

### Component modules

| Component module | Role | Primary extension concern |
| --- | --- | --- |
| `components::zodiacal` | Scientific source-model selection, directional zodiacal brightness, bundled solar reference spectrum, and independent atmospheric propagation | Keep `ZodiacalModel` identity separate from `ZodiacalExtinction`; preserve source/reference provenance and typed radiometry |
| `components::starlight` | HEALPix map lookup, provenance, validation, and runtime admission | Keep experimental and production paths strictly separate |
| `components::airglow` | Continuum, temporal/seasonal behaviour, solar activity, geometry, and site scaling | Preserve explicit calibration assumptions and time-domain tests |
| `components::moonlight` | Scientific model selection plus internal scattered-moonlight implementations | Keep model identity separate from site/atmospheric assumptions while preserving reference and spectral provenance |

The evaluator composes components but does not erase their individual results or
metadata.

### Evaluator modules

| Module | Responsibility |
| --- | --- |
| `evaluator::types` | Point query/result types, component masks, and immutable model configuration |
| `evaluator::core` | Evaluator construction and the public point-evaluation facade |
| `evaluator::sky` | The sky over one place at one instant: what every direction shares, and the evaluation and composition of the components in any of them |
| `evaluator::orientation` | The horizon of an observer among the stars at one instant; the one direction that every component reads, and the places of the Sun and the Moon |
| `evaluator::metadata` | Maturity, provenance, uncertainty, and diagnostic-band metadata |

### Planning modules

| Module | Responsibility |
| --- | --- |
| `planning::types` | Threshold queries/results and reusable `SiteWindowContext` |
| `planning::ephemeris` | Polynomials of the Sun, the Moon and the observer over a window, and when a body rises and sets |
| `planning::prepare` | Site/window and target-specific preparation |
| `planning::filters` | Candidate-window smoothing and airglow phase helpers |
| `planning::intervals` | Interval coalescing and inward UTC/TT conversion |
| `planning::discovery` | Primary adaptive search; strict mode accepts only sound interval enclosures |
| `planning::threshold` | Search orchestration and thin evaluator convenience wrappers |

`NsbModelConfig` selects immutable model choices when the evaluator is created.
`PointQuery` carries per-query geometry, time, and component inputs. Its evaluation is one
direction of a `Sky`, so maps, cameras and single points share one path. `ThresholdQuery`
carries window, threshold and observing constraints.

### Window-search flow

```text
UTC query
  -> typed time/coordinate preparation
  -> Sun and target visibility pre-filters
  -> Moon visibility periods when required
  -> airglow phase boundaries
  -> candidate subwindows
  -> adaptive samples
  -> bracketed threshold-crossing refinement
  -> UTC result periods
```

Query-wide event information is prepared once and reused. Exact component
evaluation remains authoritative at accepted samples and refined crossings.

## `nsb-cli`: operational interface

| Area | Responsibility |
| --- | --- |
| `cli` | Clap command and argument definitions for `point`, `window`, and `sites` |
| `parsing` | UTC, observer, target, component, radiance, and site-alias conversion into typed library values |
| `commands` | Thin command handlers that invoke the scientific library |
| `output` | Stable table, JSON, and CSV presentation |
| `logging` | Operational log-level resolution and initialization |

The CLI owns user-friendly aliases and formatting. It must not duplicate component
models, coordinate algorithms, or window-search logic.

## `nsb-data-tools`: offline scientific data products

### Architectural layers

```text
src/bin/nsb-data.rs
  -> cli/
      -> starlight/ actions and science
      -> gaia/ acquisition and XP primitives
      -> platform/ persistence, pipeline, logging, and registry
```

A binary parses arguments, initializes logging, constructs typed configuration,
calls one service, and maps the typed result to a stable exit status. Scientific
algorithms and persisted state machines belong below the executable boundary.

### Shared module groups

| Module group | Responsibility |
| --- | --- |
| `platform` | Streaming checksums and logging shared by the dataset engine |
| `dataset::config` | Versioned sources, workspace, execution, and publication configuration |
| `dataset::model` | Typed plans, artifacts, gates, reports, and run manifests |
| `dataset::engine` | Shared update/build/validate/publish lifecycle |
| `dataset::slurm` | Slurm submission of the same Rust partition worker |

Every exposed `nsb-data` operation has typed input/output, resume and failure
semantics. Domain-specific scripts, aliases and secondary executables are not
retained.

## Data and asset boundaries

Runtime data live under `crates/nsb/data/` and are registered in
`crates/nsb/data/manifest.toml`. The manifest is authoritative for file coverage,
checksums, provenance, license information, schema, and maturity.

At crate build time, `crates/nsb/build.rs` (with helpers in
`crates/nsb/build/`) parses that manifest, validates path confinement and
`runtime_embedded` assets (existence + SHA-256), enforces Starlight release
policy, and emits static Rust metadata consumed by `nsb::assets`. Runtime code
does not parse `manifest.toml`. Candidate or external assets
(`runtime_embedded = false`) may remain registered without becoming compile
requirements and are not exposed through the verified bundled-asset API.

Generated catalogues, maps, checkpoints, diagnostics, and reports belong in a
caller-selected output directory. They are not repository source until a
reviewed release explicitly admits the required runtime artifact and metadata.

## Dependency and ownership rules

- Siderust owns general astronomy, time, coordinates, atmosphere,
  ephemerides, passbands, and HEALPix primitives.
- The planner finds rises and sets itself, because the event search of Siderust 0.15 can
  lose some of them.
- NSB owns night-sky component composition, NSB-specific empirical data,
  atmospheric-transport orchestration (`transport`), observing-window planning,
  and maturity-bearing metadata.
- `planning` may depend on `evaluator`; `evaluator` must not depend on
  `planning`.
- The CLI may depend on `nsb`; `nsb` must not depend on the CLI.
- Data tools may use scientific library code and Siderust primitives, but runtime
  evaluation must not invoke data tools.
- Scientific modules must not spawn binaries or shell pipelines.
- Persisted production schemas reject unknown fields and unsupported versions.
- Do not introduce a second generic atmosphere-primitive framework inside NSB;
  extend Siderust when a reusable optical primitive is missing.

## Adding a feature

### New runtime component

1. Add a component module with typed inputs and outputs.
2. Define maturity, provenance, validated domain, and uncertainty metadata.
3. Add explicit selection in `ComponentMask` and evaluator composition.
4. Add CLI parsing only after the library contract is stable.
5. Add validation and performance evidence.
6. Update the user component guide and model maturity matrix.

### New CLI command

1. Keep the command handler thin.
2. Convert arguments to existing typed library inputs.
3. Version any new machine-readable output schema.
4. Add smoke tests and documentation.
5. Do not place scientific logic in the command module.

### New dataset capability

1. Extend the typed dataset contract instead of adding another executable.
2. Implement reusable behaviour below `dataset::engine`.
3. Keep CLI routing thin and dataset-oriented.
4. Document configuration, outputs, resume semantics and production gates.
5. Add lifecycle, corruption, recovery and publication tests.
