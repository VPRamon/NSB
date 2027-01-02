# Getting started

Status: Current quickstart for the workspace.
Audience: CLI users and Rust library users.
Scope: Build, point evaluation, window search, site selection, and first API use.

## Precompiled applications

From v0.4.0, choose the `nsb-cli` archive for terminal commands or the `nsb`
archive for the desktop explorer from
[Download NSB](https://github.com/VPRamon/NSB/releases/latest).
The applications run offline and each archive can be installed on its own.

| System | Architecture | Requirements |
| --- | --- | --- |
| Linux | x86_64, aarch64 | CLI uses static MUSL. GUI needs a glibc 2.39 or newer system with X11 or Wayland, an OpenGL driver, and XKB keyboard libraries (including `libxkbcommon-x11.so.0` on X11). CI uses Ubuntu 24.04 for both. |
| macOS | Intel, Apple Silicon | macOS 13 deployment target. CI uses macOS 15. The GUI comes in `NSB.app`. |
| Windows | x86_64 | Windows 10 and 11 are the Windows desktop targets. The GUI needs an OpenGL driver. CI uses Windows Server 2025. |

Extract the entire archive and keep its licence and notice files. On Unix,
run `./nsb-cli --help`, or add the extracted CLI directory to your PATH. On
Windows use `.\nsb-cli.exe --help` in PowerShell. Launch `./nsb` on Linux,
`nsb.exe` on Windows, or `NSB.app` in Finder on macOS. Gatekeeper can flag
the unnotarized app and SmartScreen can flag unsigned downloads.

Download `SHA256SUMS` from the same GitHub Release as the archives. From the
download directory with GNU Coreutils, run:

```bash
sha256sum --check SHA256SUMS --ignore-missing
```

To uninstall, remove the extracted directory, any copies you installed
elsewhere, and any PATH entry you added. Starting with v0.4.0, replace
`nsb --help` with `nsb-cli --help` in commands and scripts.

## Building from source

Developers can build from the repository root with `cargo build --workspace
--locked` and run `cargo test --workspace --locked`. The minimum supported
Rust version is 1.89. The GUI crate requires 1.95 and can be omitted from
workspace builds and tests with `--exclude nsb-gui`.

## Point evaluation

Evaluate the sky background at one UTC instant for CTAO South with the CTAO
South planning profile:

```bash
nsb-cli --format table \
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
nsb-cli --format json \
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
nsb-cli --format csv \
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

The broad time-window example explicitly selects the continuum-only model.
Automatic Oxygen is experimental and extrapolated beyond 60° from the zenith.
Switching models must be reported with any scientific result.

Window search uses adaptive discovery by default, with exact physical radiance
probes and inward crossing brackets. Empirical model-resolution
assumptions apply; this is not continuous interval certification.
Use `--no-pre-filter` only when the Sun and target-altitude filters must be
disabled explicitly.

## Inspect supported sites

```bash
nsb-cli sites list
nsb-cli sites show PARANAL
nsb-cli sites show CTAO-N
nsb-cli sites show CTAO-S
```

Named locations come from the composed catalog: Siderust builtins plus NSB's
bundled `[[observatory]]` extensions. Aliases are CLI conveniences only. Every
observatory uses the generic clear-sky profile unless `--site-profile` selects
another NSB planning profile or
[a file with the atmosphere of your site](observatory-customization.md#the-atmosphere-of-your-site).
CTAO-N is distinct from ORM, and CTAO-S is distinct from Paranal.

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
twilight
all
```

Component names may be comma-separated. `all` leaves out `twilight`, so write
`all,twilight` to observe while the Sun is between 11° and 18° below the horizon.

Useful model options include:

- `--moonlight-model jones2013` or `ks1991`;
- `--solar-radio-flux-sfu <value>` for an explicit airglow F10.7 override;
- `--f107-store <path>` for a pinned local F10.7 dataset (see
  [F10.7 resolver](../nsb_components/airglow/f107-resolver.md));
- `--zodiacal-extinction noll2012`, `direct-rayleigh-mie` or `none`;
- `--starlight-extinction solar-shape-first-order` or `none`;
- `--starlight-map` together with `--starlight-manifest` for a validated external
  production starlight map.

See [Runtime components](components.md) before changing the default composition.

## Rust library

The library accepts typed observer, time, and target values directly. The
[README](../../README.md#rust) shows the smallest program. The
[examples](../../crates/nsb/examples/README.md) find dark hours, separate the
components, describe your own observatory and show what is behind a result.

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
