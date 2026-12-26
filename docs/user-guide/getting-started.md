# Getting started

Status: Current quickstart for the workspace.
Audience: CLI users and Rust library users.
Scope: Build, point evaluation, window search, site selection, and first API use.

## Prerequisites

NSB is a Cargo workspace. The minimum supported Rust version is 1.89, except for
the desktop explorer, which needs 1.95; with an older compiler add
`--exclude nsb-gui` to the commands below. Run commands from the repository root
and use the lockfile for reproducible builds.

```bash
cargo build --workspace --locked
cargo test --workspace --locked
```

The workspace contains six crates. Only `nsb` is published on crates.io:

- `nsb`: typed runtime library;
- `nsb-cli`: operational command-line interface, installed as `nsb`;
- `nsb-gui`: desktop explorer of the sky background;
- `nsb-presets`: observatory catalog and planning profiles of the CLI and the
  explorer;
- `nsb-instrument`: photon rates per camera pixel;
- `nsb-data-tools`: offline scientific data-product tooling for maintainers.

## Point evaluation

Evaluate the sky background at one UTC instant for CTAO South with the CTAO
South planning profile:

```bash
cargo run --locked -p nsb-cli -- \
  --format table \
  point \
  --time 2026-06-19T03:00:00Z \
  --site CTAO-S \
  --site-profile cta-south \
  --ra 266.41683 \
  --dec -29.00781 \
  --components all
```

Global options such as `--format`, `--log-level`, and `-v` must appear before the
subcommand. Available output formats are `table`, `json`, and `csv`.

Use explicit geodetic coordinates instead of a named site when required. This
example is deliberately an arbitrary location, not an alias for CTAO-S or
Paranal:

```bash
cargo run --locked -p nsb-cli -- \
  --format json \
  point \
  --time 2026-06-19T03:00:00Z \
  --lon 12.5 \
  --lat 41.9 \
  --height 800 \
  --ra 266.41683 \
  --dec -29.00781 \
  --components zodiacal
```

Longitude is east-positive, latitude is north-positive, and height is the
ellipsoidal height in metres. The arbitrary-coordinate example isolates
zodiacal light; it is not an observing recommendation and does not invoke
the experimental Airglow geometry outside its domain.

NSB accepts times from 1961, when UTC starts, until three days before the end of
the predictions of the Earth's rotation (UT1). The predictions built into this
version end on 2033-10-01. Any other time is an error.

## Window search

Find periods below a maximum NSB radiance for CTAO South:

```bash
cargo run --locked -p nsb-cli -- \
  --format csv \
  window \
  --start 2026-06-18T20:00:00Z \
  --end 2026-06-19T06:00:00Z \
  --site CTAO-S \
  --site-profile cta-south \
  --ra 266.41683 \
  --dec -29.00781 \
  --airglow-model paranal-palace-v1 \
  --max-nsb 0.25 \
  --sun-altitude-max -18 \
  --target-altitude-min 20
```

The broad time-window example explicitly selects the continuum-only model:
Automatic Oxygen is experimental and limited to zenith distance ≤60°.
Switching models must be reported with any scientific result.

Window search uses adaptive discovery by default, with exact physical radiance
probes and inward crossing brackets. Empirical model-resolution
assumptions apply; this is not continuous interval certification.
Use `--no-pre-filter` only when the Sun and target-altitude filters must be
disabled explicitly.

## Inspect supported sites

```bash
cargo run --locked -p nsb-cli -- sites list
cargo run --locked -p nsb-cli -- sites show PARANAL
cargo run --locked -p nsb-cli -- sites show CTAO-N
cargo run --locked -p nsb-cli -- sites show CTAO-S
```

Named locations come from the composed catalog: Siderust builtins plus NSB's
bundled `[[observatory]]` extensions. Aliases are CLI conveniences only. Every
observatory uses the generic clear-sky profile unless `--site-profile` selects
another NSB planning profile explicitly. CTAO-N is distinct from ORM, and
CTAO-S is distinct from Paranal.

Location and scientific profile are deliberately independent. For example,
`--site PARANAL --site-profile cta-south` is technically valid when explicitly
studying CTAO-S planning assumptions at Paranal geometry; it does **not** mean
that Paranal and CTAO-S are the same observatory.

## Select components and model options

```text
zodiacal
starlight
airglow
moon
all
```

Component names may be comma-separated. Useful model options include:

- `--moonlight-model jones2013` or `ks1991`;
- `--solar-radio-flux-sfu <value>` for an explicit airglow F10.7 override;
- `--f107-store <path>` for a pinned local F10.7 dataset (see
  [F10.7 resolver](../nsb_components/airglow/f107-resolver.md));
- `--zodiacal-extinction noll2012` or `none`;
- `--starlight-extinction solar-shape-first-order` or `none`;
- `--starlight-map` together with `--starlight-manifest` for a validated external
  production starlight map.

See [Runtime components](components.md) before changing the default composition.

## Rust library

The library accepts typed observer, time, and target values directly:

```rust,no_run
use nsb::{ComponentMask, NsbEvaluator, PointQuery, Target, DEG};
use siderust::catalogs::observatories;

# fn evaluate(time: tempoch::Time<tempoch::UTC>) -> nsb::Result<()> {
let evaluator = NsbEvaluator::new()?;
let result = evaluator.evaluate(
    &PointQuery::new(
        observatories::EL_PARANAL.geodetic(),
        time,
        Target::new(266.41683 * DEG, -29.00781 * DEG),
    )
    .with_components(ComponentMask::ALL),
)?;

println!("{}", result.integrated);
for component in &result.components {
    println!("{}: {}", component.name, component.integrated);
}
# Ok(())
# }
```

Construct one `NsbEvaluator` and reuse it. Immutable calibration tables and
assets are prepared at evaluator construction rather than reparsed for every
query.

## Read the output correctly

JSON and CSV are intended for downstream automation. Preserve the following
fields when storing or comparing results:

- schema and model versions;
- selected site profile and calibration status;
- per-component maturity and provenance;
- uncertainty fields;
- asset checksums and manifest schema;
- the diagnostic meaning of B/V fields.

The stable output contract is documented in [CLI schemas](../specifications/cli-schemas.md).
