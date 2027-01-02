# NSB GUI

NSB is a native desktop explorer for the NSB library. Pick a place and a
night, and see how each component contributes to the sky background over the
whole sky and through the whole night. It is written in Rust with
`egui`/`eframe`, embeds no browser and needs no network.

## Installation

Choose the `nsb` archive for your platform from
[Download NSB](https://github.com/VPRamon/NSB/releases/latest). Extract it and
open `NSB.app` on macOS, launch `nsb.exe` on Windows or run `./nsb` from
a Linux graphical desktop. The release executable supports `--version` without
opening a window. On Windows, use `Start-Process .\nsb.exe -ArgumentList
'--version' -Wait -RedirectStandardOutput version.txt` to capture the version.
Startup errors on Windows are logged to `nsb-error-*.log` in the system
temporary directory.

See the [installation guide](../../docs/user-guide/getting-started.md#precompiled-applications)
for OS requirements and removal instructions.

## Developer build

```bash
cargo run --locked --release -p nsb-gui
```

Building it needs Rust 1.95 or later, the minimum of its interface toolkit; the
other crates of the workspace keep Rust 1.89.

The crate is a workspace application (`publish = false`), so its dependencies
never reach users of the `nsb` library.

## The window

| Area | Shows | You can |
| --- | --- | --- |
| Top bar | Site, night, time, target, theme | Search observatories, click on a world map or edit coordinates, step through nights, type a time or a target, choose the time zone |
| Sky | Total over the whole sky at the selected time, north up and east left | Click to point there, hover to read a value, lock the colour scale |
| Instruments | Incident photons at the mirror and a camera map | Create, edit, duplicate and delete telescopes, inspect pixels and lock the colour scale |
| Night | Components stacked through the night, towards the target | Drag the time, drag the limit, hover to read values |
| Components | Contribution of each component at the selected time | Show, hide or isolate a component, change its model and parameters |
| Observing windows | Periods with the total below the limit | Set the limit, the lowest altitude of the target and the highest of the Sun, click a period to go there |

There is no Calculate button: every change is applied at once, and older
results are faded until the new ones arrive. Left and right arrow keys move the
time by five minutes.

### Try an instrument

Open **Instruments** and select **Synthetic telescope**. To reproduce the
[standalone example](../nsb-instrument/examples/synthetic_telescope.rs), use
El Paranal, 2023-09-22 03:00 UTC, **Alt/Az** `70 180`, the generic clear sky
and all four default components. The central pixel (1) detects about 818 MHz.
The template uses the example's efficiency interpolated at 300 and 650 nm.

- Select **Incident** or **Detected** to colour the camera. One MHz is one
  million photons per second. Hover to inspect both rates and the component
  breakdown. Each mode has an independent logarithmic scale. **Lock** keeps
  it fixed across instruments and times.
- The mirror disc shows the mean incident photon rate per effective m² on
  a fixed logarithmic scale (10⁶–10¹² photons/s/m²). The total sums the
  incident rates over the field accepted by the camera in the selected band.
  The ideal aperture is uniform. Spatial variations on the camera refer to
  different directions in the sky. Individual mirror facets, shadows and
  vignetting are outside this model.
- On **Sky**, **Field of view** traces the camera outline in turquoise at
  the current target. Click the sky to repoint. The night chart, component
  sidebar and observing-window thresholds still use sky radiance.
- The whole field and interpolation grid must be in the model domain.
  Starlight assumes a solar spectrum and spreads bright stars over about
  0.46°. These synthetic predictions have numerical tests only. See the
  [instrument guide](../nsb-instrument/README.md) for sampling limits.

**+ New** starts from the template. **Duplicate** starts from the selection.
Enter a unique name, effective mirror area (m²), focal length (m), pixel
width (mm), rotation (degrees) and layout. Choose 0–57 hexagonal rings or
1–100 pixels per side for square cameras. Positive rotation turns the
increasing-azimuth axis towards the zenith. The preview updates as you edit.
Set a constant efficiency or edit a piecewise linear curve in increasing
wavelength order within 300–650 nm. Efficiencies are fractions from 0 to 1.
Include all losses exactly once across effective area and efficiency.

**Save** applies the changes and **Cancel** discards the draft. The desktop
app stores definitions in versioned JSON at `nsb/instruments.json` under
the user configuration directory (`$XDG_CONFIG_HOME` or `~/.config` on
Linux, `~/Library/Application Support` on macOS, `%APPDATA%` on Windows).
An unreadable library is preserved and changes stay in memory with a warning.

### Accepted formats

- **Time:** `03:15`, `2026-12-24 03:15`, `JD 2461398.6354` or
  `MJD 61398.1354` (both TT). `HH:MM` stays within the selected night, which runs from
  noon to noon at the site.
- **Time zone:** UTC, the zone of this computer, or any offset such as `−03:00`. It
  applies to every time on screen and to what you type. A time that ends in `UTC`, `Z` or
  an offset keeps its own zone.
- **Target:** two numbers, or sexagesimal such as `05h34m31s +22°00′52″`. *RA/Dec*
  is ICRS and follows the sky; *Alt/Az* is a fixed pointing.

## Reading the results

- **Hatching means "not defined", never zero.**
- **Below 30° altitude airglow is an extrapolation** without observational
  validation. The map marks the 30° ring; the total and the window search go
  down to the altitude you ask for.
- **Only astronomical night is evaluated** (Sun below −18°). The application does not
  show the twilight component of the library yet, so its sum would be misleading outside it.
- **Totals are never partial.** If one visible component has no value, neither
  has the total.
- **The colour scale leaves out the darkest and brightest 1%** (`≤`, `≥`), so a
  few extreme pixels do not hide the rest of the sky.
- **Starlight is drawn at the resolution of the star map** (0.46°), so single
  bright stars, dust lanes and the Magellanic Clouds are visible. The other
  components vary smoothly and are interpolated between directions 1.5° apart in
  altitude and 2.5° in azimuth.
- **B and V are proxies** at a central wavelength, not passband magnitudes. They
  are not available while starlight is included.
- **The F10.7 slider marks the range the airglow model was trained on.**
- **CTAO atmosphere presets are application assumptions**, not observatory
  calibrations.

Observing windows come from the library's own `ThresholdQuery`, the same search
as `nsb-cli window`, not from the plotted samples.

## How it works

Four background threads handle the sky, night series, window search and
camera. Each works on the newest request. The camera runs only on demand
and reuses the prepared instrument and sky model across changes in pointing
and time. The sky and night views cache components separately.

| Module | Role |
| --- | --- |
| `model`, `ephemeris` | Domain types, Sun and Moon |
| `engine` | Background evaluation of the sky, the night and the windows |
| `scenario`, `text` | Editable state, parsing and formatting |
| `app`, `views`, `widgets`, `theme` | The interface |

## Not included yet

- Comparison with reference curves, and data export.
- User-supplied starlight maps and airglow calibrations.

The interface uses IBM Plex under the SIL Open Font License 1.1; see
[`assets/fonts/LICENSE-IBM-Plex.txt`](assets/fonts/LICENSE-IBM-Plex.txt). The coastlines
of the map are from [Natural Earth](https://www.naturalearthdata.com), in the public
domain; [`assets/coastlines.py`](assets/coastlines.py) writes them.
