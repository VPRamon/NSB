# NSB

[![CI](https://github.com/VPRamon/NSB/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/VPRamon/NSB/actions/workflows/ci.yml)
[![crates.io](https://img.shields.io/crates/v/nsb.svg?label=crates.io)](https://crates.io/crates/nsb)
[![PyPI](https://img.shields.io/pypi/v/nsb-py.svg?label=PyPI)](https://pypi.org/project/nsb-py/)
[![docs.rs](https://docs.rs/nsb/badge.svg)](https://docs.rs/nsb)
[![Rust 1.89+](https://img.shields.io/badge/Rust-1.89%2B-orange.svg)](https://www.rust-lang.org/)
[![License: AGPL-3.0-only](https://img.shields.io/badge/license-AGPL--3.0--only-blue.svg)](LICENSE)

**Explore the night-sky background and find observing windows for your target.**

Choose an observatory, night and target to see where the sky is brightest,
what contributes to the background and when your target meets your observing
constraints. The desktop explorer, CLI, Python bindings and Rust library use
the same scientific engine.

[Install the desktop app and CLI](#install) ·
[Try an example](#quickstart) ·
[Read the documentation](docs/README.md)

![NSB desktop explorer at CTAO South showing a sky map, stacked brightness by component and observing windows](docs/images/nsb-desktop-sky.webp)

*NSB v0.4.0 at CTAO South with PALACE continuum airglow selected. The sky map
extends below 30° altitude, and the sidebar lists intervals below the selected
radiance limit.*

## Install

The prebuilt **desktop app** and **CLI** run offline. Copy the block for your
system to install both into your home directory.

<details>
<summary><strong>Linux and macOS</strong></summary>

Paste into a terminal. The commands choose the archive for your system and
CPU and check that the CLI starts.

```bash
(
  set -eu
  version=v0.4.0
  case "$(uname -s)" in
    Linux) os=linux ;;
    Darwin) os=macos ;;
    *) echo "Use the PowerShell instructions on Windows." >&2; exit 1 ;;
  esac
  case "$(uname -m)" in
    x86_64) arch=x86_64 ;;
    aarch64|arm64) arch=aarch64 ;;
    *) echo "This CPU has no prebuilt NSB archive." >&2; exit 1 ;;
  esac

  dest="$HOME/.local/opt/nsb/$version"
  downloads=$(mktemp -d)
  trap 'rm -rf "$downloads"' EXIT
  mkdir -p "$dest"

  for app in nsb nsb-cli; do
    archive="$app-$version-$os-$arch.tar.gz"
    curl -fsSL "https://github.com/VPRamon/NSB/releases/download/$version/$archive" \
      -o "$downloads/$archive"
    tar -xzf "$downloads/$archive" -C "$dest"
  done

  "$dest/nsb-cli/nsb-cli" --help
)
```

**Start the desktop app** on Linux from a graphical session.

```bash
"$HOME/.local/opt/nsb/v0.4.0/nsb/nsb"
```

On macOS, open the app bundle.

```bash
open "$HOME/.local/opt/nsb/v0.4.0/nsb/NSB.app"
```

**Use the CLI by name** in your current terminal.

```bash
export PATH="$HOME/.local/opt/nsb/v0.4.0/nsb-cli:$PATH"
nsb-cli --help
```

The Linux desktop app needs glibc 2.39 or newer, a graphical session,
OpenGL and XKB keyboard libraries. The macOS app targets macOS 13 or later.
See the [platform requirements and troubleshooting](docs/user-guide/getting-started.md#precompiled-applications).

</details>

<details>
<summary><strong>Windows (x64)</strong></summary>

Paste into PowerShell to install both apps under `$HOME\NSB\v0.4.0`.
The last two lines make `nsb-cli` available in this PowerShell session and
show its help.

```powershell
$version = 'v0.4.0'
$dest = Join-Path $HOME "NSB\$version"
$base = "https://github.com/VPRamon/NSB/releases/download/$version"
New-Item -ItemType Directory -Force -Path $dest -ErrorAction Stop | Out-Null

foreach ($app in 'nsb', 'nsb-cli') {
    $archive = "$app-$version-windows-x86_64.zip"
    $zip = Join-Path $dest $archive
    Invoke-WebRequest -UseBasicParsing -Uri "$base/$archive" -OutFile $zip -ErrorAction Stop
    Expand-Archive -LiteralPath $zip -DestinationPath $dest -Force -ErrorAction Stop
    Remove-Item -LiteralPath $zip
}

$env:Path = "$(Join-Path $dest 'nsb-cli');$env:Path"
nsb-cli --help
```

**Start the desktop app** from PowerShell or open `nsb.exe` in Explorer.

```powershell
Start-Process -FilePath "$HOME\NSB\v0.4.0\nsb\nsb.exe"
```

The Windows desktop app needs an OpenGL driver.

</details>

For manual installation and SHA-256 verification, see the
[installation guide](docs/user-guide/getting-started.md#precompiled-applications)
and the [release downloads](https://github.com/VPRamon/NSB/releases/latest).
For source builds, see the [CLI](crates/nsb-cli/README.md) and
[GUI](crates/nsb-gui/README.md) guides.

### Python and Rust libraries

Install the [Python distribution](https://pypi.org/project/nsb-py/) with Python
3.10 or later. Import it as `nsb`.

```bash
python -m pip install nsb-py
```

Add the [Rust crate](https://crates.io/crates/nsb) with Rust 1.89 or later.
The command includes the dependencies used in the example below.

```bash
cargo add nsb siderust@0.15.1 tempoch@0.11.1 chrono@0.4
```

For reproducible library use, pin the released version and record the
scientific asset and model identities.

## Quickstart

The point-evaluation examples use **Sagittarius A\*** (RA 266.41683°, Dec −29.00781°).
Point evaluations return integrated photon radiance over **300–650 nm**
in `ph cm^-2 ns^-1 sr^-1`.

### Desktop explorer

Open the installed desktop application to find dark intervals for a target
and see which components contribute most to the sky brightness.

1. Choose an observatory and a night. Select **RA/Dec** and enter
   `05h34m31s +22°00′52″` to track the Crab Nebula (ICRS). For a pointing
   fixed relative to the horizon, choose **Alt/Az** instead.
2. Drag the time marker in **Night** to see the sky map at that time. Times
   are in UTC unless you choose another time zone. Isolate a component to
   inspect its contribution. Turn all components back on before searching for
   windows with the full model.
3. In **Observing windows**, set the maximum total radiance, the minimum
   target altitude and the maximum Sun altitude. Click an interval to jump to
   its midpoint. The explorer uses the same search as `nsb-cli window`,
   independent of the chart sampling.
4. Open **Instruments** to try a synthetic telescope or define your own.
   Inspect the incident rate at the mirror and hover over the camera to
   compare incident and detected photon rates for each pixel.

![NSB desktop Instruments view showing a synthetic telescope mirror and camera pixels, with incident and detected photon rates](docs/images/nsb-desktop-instruments.webp)

**Hatching marks undefined values.** The explorer evaluates astronomical
night only (Sun below −18°). Below 30° altitude the airglow is an
extrapolation without observational validation, and the explorer says so.
See the [explorer guide](crates/nsb-gui/README.md) for input formats, model
controls and display limits.

### CLI

After installing the executable above, evaluate the same target, time and
coordinates with the same generic clear-sky assumptions:

```bash
nsb-cli --format table point \
  --time 2026-06-19T03:00:00Z \
  --lon -70.31634 --lat -24.683427 --height 2184.6 \
  --site-profile generic-clear-sky \
  --ra 266.41683 --dec -29.00781
```

Use `--format json` or `--format csv` for machine-readable output.
For observing-window searches (`nsb-cli window`), named observatories and advanced
options, follow the [CLI getting-started guide](docs/user-guide/getting-started.md).

### Python

```python
from datetime import datetime, timezone

import nsb
import siderust
from siderust.direction import ICRS

observer = siderust.Observer(
    lon_deg=-70.31634, lat_deg=-24.683427, height_m=2184.6
)
target = ICRS(ra_deg=266.41683, dec_deg=-29.00781)

evaluator = nsb.NsbEvaluator()
result = evaluator.evaluate(
    nsb.PointQuery(observer, datetime(2026, 6, 19, 3, tzinfo=timezone.utc), target)
)
print(f"NSB: {result.integrated_photons_cm2_ns_sr:.3e} ph/(cm² ns sr)")
```

This example uses CTAO South's coordinates with the **generic clear-sky**
profile and experimental Automatic Oxygen Airglow, not a site-calibrated CTAO
model. The chosen night-time target is less than 60° from the zenith, where airglow
is not extrapolated. Python input times must be timezone-aware. For component breakdowns, planning and site profiles, see the
[Python guide](docs/python.md).

### Rust

```rust
use chrono::{DateTime, Utc};
use nsb::{NsbEvaluator, PointQuery, Target, DEG};
use siderust::coordinates::{centers::Geodetic, frames::ECEF};
use siderust::qtty::{Degrees, Meters};
use tempoch::{Time, UTC};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let time: DateTime<Utc> = "2026-06-19T03:00:00Z".parse()?;
    let observer = Geodetic::<ECEF>::new_raw(
        Degrees::new(-70.31634),
        Degrees::new(-24.683427),
        Meters::new(2184.6),
    );
    let target = Target::new(266.41683 * DEG, -29.00781 * DEG);

    let query = PointQuery::new(observer, Time::<UTC>::from_chrono(time), target);
    let result = NsbEvaluator::new()?.evaluate(&query)?;
    println!("NSB: {:.3e} ph/(cm² ns sr)", result.integrated.value());
    Ok(())
}
```

This is the example [`point_query`](crates/nsb/examples/point_query.rs). Run it from a
checkout with `cargo run --locked -p nsb --example point_query`. The
[other examples](crates/nsb/examples/README.md) find dark hours, separate the sources of
light, describe your own observatory and show what is behind a result. See also the
[Rust API documentation](https://docs.rs/nsb).
NSB uses Siderust and Tempoch types at its public Rust boundaries.

## Scientific scope

NSB combines zodiacal light, integrated starlight, airglow and scattered
moonlight. The default configuration is a **planning model**, not an
observatory-calibrated prediction of absolute night-sky brightness.

Automatic Airglow selects the experimental PALACE Oxygen model
(`ParanalPalaceOxygenV1`) with the standard continuum geometry. Its scattering
was fitted for **zenith distances up to 60°**; beyond that NSB extrapolates it to
the horizon and marks the result in the airglow metadata. Select
`ParanalPalaceV1` for continuum-only calculations and custom geometries;
that is a different physical model, not a calibrated substitute.

The integrated Starlight product is a provenance-checked 300–650 nm map;
its cross-implementation validation does not establish absolute observational
accuracy. CTAO site profiles are planning presets, not site calibrations.
**Moonlit skies come out too faint**: 20 to 39 % in the median against measurements of
[two sites](docs/nsb_components/moonlight/README.md#comparison-with-measured-skies).
See the [scientific validation and limitations](docs/scientific-validation.md)
before interpreting predictions or using them in a scientific publication.
The [model maturity contract](docs/specifications/model-maturity.md) specifies
the status and validated domain of each component.

## What can NSB do?

| Capability | What you get |
| --- | --- |
| **Evaluate sky background** | Integrated radiance and per-component contributions for a target, site and UTC instant |
| **Plan observing windows** | Periods satisfying an NSB threshold and optional Sun/target-altitude limits |
| **Choose sky models** | Zodiacal light, airglow, scattered moonlight, admitted integrated starlight products and opt-in twilight |
| **Integrate with pipelines** | Stable, versioned CLI JSON/CSV schemas and reusable library APIs |
| **Inspect scientific provenance** | Model identity, component maturity, validated domain and uncertainty where available |
| **Run offline** | Local deterministic evaluation for fixed inputs and admitted scientific assets |

NSB deliberately distinguishes **observatory coordinates** from **scientific
site assumptions**. Generic clear-sky and CTAO planning presets are **not
site-calibrated predictions**. Starlight inclusion follows validation and
admission rules; an experimental candidate is never silently substituted.
Reported B/V magnitude and S10 values are central-wavelength diagnostics,
not validated Johnson B/V passband integrations.

For scientific use, review [model maturity](docs/specifications/model-maturity.md),
[validation](docs/specifications/validation.md) and
[scientific metadata](docs/specifications/scientific-metadata.md).

## Documentation and examples

| Start here | Covers |
| --- | --- |
| [Examples index](examples/README.md) | Runnable Rust examples, Python and CLI guides |
| [Python bindings](docs/python.md) | Installation, point evaluation, window planning and API types |
| [Getting started](docs/user-guide/getting-started.md) | CLI usage, site selection and first Rust workflows |
| [Observatory configuration](docs/user-guide/observatory-customization.md) | Named sites, custom coordinates and site profiles |
| [Scientific validation](docs/scientific-validation.md) | Evidence, limitations, uncertainties and fitness for scientific use |
| [Scientific model](docs/specifications/scientific-model.md) | Physical contributions and modeling assumptions |
| [CLI output schemas](docs/specifications/cli-schemas.md) | Versioned JSON/CSV for automation |
| [Documentation hub](docs/README.md) | Full user, developer and maintainer documentation |

## Releases

The source of truth for the version is
[`crates/nsb/Cargo.toml`](crates/nsb/Cargo.toml); Maturin derives the Python
package version from that same manifest. The
[tag-triggered release workflow](.github/workflows/publish.yml) builds and
checks the Rust crate, Python distributions and ten native archives before
publishing. GitHub Releases includes the native and Python artifacts and their
SHA-256 checksums.

## License and scientific data

NSB **source code** is licensed under
[AGPL-3.0-only](LICENSE). Scientific datasets and third-party dependencies
retain their own licensing and attribution requirements; the code license
does **not** grant rights to all underlying data.

Some reference products are CC BY 4.0, NOAA data follows its applicable
conditions, and Gaia-derived starlight retains applicable **CC BY-NC 3.0 IGO**
terms. Commercial use of protected scientific data may require separate
permissions. Credits do not imply endorsement by ESA, DPAC, CDS or the
scientific authors.

Read the [Starlight source terms and attribution](docs/nsb_components/starlight/licensing/README.md)
and [third-party notices](THIRD_PARTY_NOTICES.md) before redistributing data
or using model outputs for scientific claims. Cite the software using
[CITATION.cff](CITATION.cff) and record the exact release and model configuration.

### Experimental single scattering

`nsb::transport::single::single_scattering` provides a separate opt-in scalar
reference for synthetic wavelength-resolved TOA illumination (360–570 nm,
output zenith 0–80°). Direct and first-order spectral photon radiance are separate;
higher orders are uncomputed. Evaluator/component defaults do not use this solver.
Run `cargo run -p nsb --example single_scattering` from the repository.

`transport::single::starlight` adapts checksum-validated native spectral bins
with explicit flat photon density, local site/TT/UT1 geometry and independently
refined full-bin wavelength integration. Run the offline `starlight_transport`
example. A conservative HEALPix subpixel path resolves the frozen Gaia angular
case; the labelled historical comparison retains explicit astrometric differences. See the [spectral contract](docs/specifications/starlight-transport.md)
for the bounded numerical method and diagnostic limitations.

The transport APIs use published Siderust 0.15.1 with the coordinated Python
0.5 bridges. This remains an experimental physical reference, with no empirical
sky-accuracy or complete transport claim.
