# NSB GUI

`nsb-gui` is a native desktop explorer for the NSB library. Pick a place and a
night, and see how each component contributes to the sky background over the
whole sky and through the whole night. It is written in Rust with
`egui`/`eframe`, embeds no browser and needs no network.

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
| Night | Components stacked through the night, towards the target | Drag the time, drag the limit, hover to read values |
| Components | Contribution of each component at the selected time | Show, hide or isolate a component, change its model and parameters |
| Observing windows | Periods with the total below the limit | Set the limit, the lowest altitude of the target and the highest of the Sun, click a period to go there |

There is no Calculate button: every change is applied at once, and older
results are faded until the new ones arrive. Left and right arrow keys move the
time by five minutes.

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

- **Hatching means "not defined", never zero.** The default Oxygen airglow model
  is only defined above 30° altitude. While airglow is on, the total is not
  given below that, and the window search starts there too.
- **Only astronomical night is evaluated** (Sun below −18°). The library has no
  twilight or daylight component, so its sum would be misleading outside it.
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
as `nsb window`, not from the plotted samples.

## How it works

Three background threads keep the window responsive: one for the sky at the
selected time, one for the night series, and one for the window search. Each
works only on the newest request. Components are evaluated and cached
separately, so hiding one or moving the limit in the plot is only a sum.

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
