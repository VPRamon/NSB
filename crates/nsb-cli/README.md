# `nsb-cli`

Operational command-line interface for the `nsb` runtime library. Since
v0.4.0, use `nsb-cli --help` and update any scripts that previously invoked
`nsb`. The desktop application now owns the `nsb` name.

## Installation

Choose the `nsb-cli` archive for your platform from
[Download NSB](https://github.com/VPRamon/NSB/releases/latest), extract it and
run `./nsb-cli --help` or `.\nsb-cli.exe --help` on Windows. You can add
the extracted directory to your PATH. See the [installation guide](
../../docs/user-guide/getting-started.md#precompiled-applications) for
requirements, verification and removal.

## Developer build

From the repository root, use `cargo install --path crates/nsb-cli --locked`
to install from source or `cargo run --locked -p nsb-cli -- <args>` to run a
development build.

This crate owns:

- `point`, `window`, and `sites` commands;
- parsing of UTC timestamps, coordinates, targets, components, and radiance;
- named observatory aliases;
- stable table, JSON, and CSV output;
- operational metadata and logging.

Scientific component implementations and threshold-search algorithms remain in
the `nsb` crate. Offline catalogue and data-product generation remain in
`nsb-data-tools`.

## Commands

| Command | Purpose |
| --- | --- |
| `nsb-cli point` | Evaluate NSB at one UTC instant and target direction |
| `nsb-cli window` | Find UTC periods satisfying NSB and visibility constraints |
| `nsb-cli sites list` | List the effective observatory catalog (Siderust + NSB extensions) |
| `nsb-cli sites show <name-or-alias>` | Inspect one catalog observatory |

## Examples

```bash
nsb-cli --format json point \
  --time 2026-06-18T23:00:00Z \
  --site CTAO-S \
  --site-profile cta-south \
  --ra 83.6331 \
  --dec 22.0145 \
  --components all

nsb-cli --format csv window \
  --start 2026-06-18T20:00:00Z \
  --end 2026-06-19T06:00:00Z \
  --site CTAO-S \
  --site-profile cta-south \
  --ra 83.6331 \
  --dec 22.0145 \
  --max-nsb 0.25
```

Global options such as `--format`, `--log-level`, and `-v` precede the
subcommand.

Siderust owns the observatory catalog model and `[[observatory]]` parsing. The
default effective catalog is Siderust builtins extended by
`crates/nsb-presets/data/observatories.toml` (CTAO-N/S, H.E.S.S., MAGIC, FACT,
VERITAS, FAST, GTC, …). Pass `--observatory-catalog <path>` to `point`,
`window`, or `sites` to **replace** that effective catalog for the command.
NSB aliases are naming conveniences only. `--site-profile` independently selects the
atmosphere: `generic-clear-sky`, `cta-north`, `cta-south`, `magic` (also `fact`), `hess`, or a TOML file with the
pressure and aerosol of
[your own site](../../docs/user-guide/observatory-customization.md#the-atmosphere-of-your-site).

## Production starlight

`--components starlight` uses the bundled production map when one is embedded.
A validated external override requires both files:

```bash
nsb-cli --format json point \
  --time 2026-06-18T23:00:00Z \
  --site CTAO-S \
  --site-profile cta-south \
  --ra 83.6331 \
  --dec 22.0145 \
  --components starlight \
  --starlight-map /data/starlight.csv \
  --starlight-manifest /data/starlight.toml
```

Validation failure is fatal. There is no bundled experimental starlight
fallback for production requests.

## Documentation

- [Getting started](../../docs/user-guide/getting-started.md)
- [Runtime components](../../docs/user-guide/components.md)
- [Observatory configuration](../../docs/user-guide/observatory-customization.md)
- [CLI schemas](../../docs/specifications/cli-schemas.md)
- [Logging](../../docs/specifications/logging.md)
