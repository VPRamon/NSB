# Runtime components

Status: Current runtime component overview.
Audience: Users selecting model components and developers interpreting results.
Scope: Scientific role, runtime dependencies, model choices, and maturity boundaries.

For a component-by-component explanation of the physical source, calculation,
offline generation where applicable, and scientific boundaries, see the
[NSB component guides](../nsb_components/README.md).

## Composition model

NSB evaluates the total night-sky background as the sum of independently
reported contributors:

```text
total NSB = zodiacal light + integrated starlight + airglow + scattered moonlight
            [+ twilight]
```

Each component has different dependencies on direction, time, atmosphere, and
scientific assets. NSB therefore reports both the total and the individual
contributions with their own maturity, provenance, validated domain, and
uncertainty metadata. The example
[`select_components`](../../crates/nsb/examples/select_components.rs) compares the
defaults with deliberate partial sums.

## Component summary

| Component | Physical origin | Main dependencies | Runtime implementation | Default behaviour |
| --- | --- | --- | --- | --- |
| Zodiacal light | Sunlight scattered by interplanetary dust | Ecliptic geometry, solar spectrum, line-of-sight extinction | Leinert brightness grid with solar spectrum and optional Noll-style atmospheric extinction | Included in `all` |
| Integrated starlight | Unresolved stellar flux represented by a Galactic HEALPix product | Galactic direction, altitude, atmosphere, and the selected map/manifest | Bundled validated production map, validated external map, or explicit experimental map/seed, with approximate atmospheric propagation | Included in `all` only when a production asset is embedded |
| Airglow | Emission from the upper atmosphere | Season, time within the night, solar activity, zenith angle, observer altitude, geometry/profile, site profile | Empirical continuum with temporal and solar terms, selectable emitting-volume geometry, and independent Noll attenuation | Included in `all` |
| Moonlight | Lunar light scattered by the atmosphere | Moon phase and geometry, target separation, atmosphere, wavelength | Jones et al. (2013) spectral model or KS91 analytic V-band reference | Included in `all` |
| Twilight | Sunlight scattered by the atmosphere after dusk and before dawn | Altitude and azimuth of the Sun, target direction, pressure, wavelength | Empirical model of Patat et al. (2006) and Yoachim et al. (2016) | Opt-in: `all,twilight` |

## Zodiacal light

The zodiacal component uses the component-owned scientific selector
`ZodiacalModel`. The deterministic default is `ZodiacalModel::Leinert1998`,
whose stable audit identity is `leinert-1998`. Its Leinert brightness table,
scaled to the distance between the Earth and the Sun, the measured
[solar spectrum](../nsb_components/solar-spectrum-validation.md) and the wavelength
reddening form the celestial source implementation.

Atmospheric propagation is configured independently through
`ZodiacalExtinction`. `Noll2012Approx` is the default. `DirectRayleighMie` applies
direct transmission through the atmosphere of the site profile, without the light
scattered into the view, so its result is too low
([comparison](../nsb_components/zodiacal/README.md#atmospheric-propagation)). `None`
disables attenuation without selecting a different scientific source model. `None`
still uses ground-observer geometry and horizon gating; it is not an
exoatmospheric evaluation mode. Library callers configure both choices through
`NsbModelConfig` and evaluate with `NsbEvaluator`; there is no separate public
`ZodiacalLight` evaluation API.

CLI selection:

```bash
--components zodiacal
--zodiacal-extinction noll2012
```

Use `--zodiacal-extinction direct-rayleigh-mie` for direct transmission, and `none`
only when the caller intentionally wants the unattenuated model contribution. The CLI
model audit reports both
`zodiacal_model` and the existing `zodiacal_extinction` field. The default
component metadata describes a generic clear-sky scientific surface rather than
an observatory-specific calibration, and its provenance reflects the propagation
choice that was actually evaluated.

## Integrated starlight

Starlight is a directional data product rather than a catalogue query performed
at runtime. Runtime NSB never downloads Gaia or another stellar catalogue.

The supported selections are deliberately distinct:

- **bundled production starlight**: selected by `starlight` when a validated
  production map is embedded in the build;
- **validated external starlight**: selected with `starlight` plus both
  `--starlight-map` and `--starlight-manifest`;
- **experimental library map**: supplied through
  `StarlightProduct::with_experimental_map`.

The map is measured above the atmosphere. By default NSB attenuates it, adds an
approximate scattered term, and gives zero below the horizon:

```bash
--components starlight
--starlight-extinction solar-shape-first-order
```

Use `--starlight-extinction none` to get the map value itself, for example when
another tool applies the atmosphere. Library callers use
`NsbModelConfig::with_starlight_extinction`. The model and its limits are in
[Integrated starlight](../nsb_components/starlight/README.md#atmospheric-propagation).

There is no bundled experimental seed. Missing or invalid production evidence is
an error.

See the [external manifest contract](../nsb_components/starlight/external-manifest.md) and the
[starlight data-product pipeline](../nsb_components/starlight/map-generation.md).

## Airglow

Automatic Airglow in v0.2.0 combines the bundled PALACE continuum template
with experimental Og/Or Oxygen lines. It is limited to zenith distance ≤60°
and standard continuum geometry, also by day; unsupported
queries fail rather than silently returning continuum or zero. Explicit
`ParanalPalaceV1` keeps the historical continuum-only model. The default
continuum Van Rhijn thin shell represents 88 km. The explicit continuum model
also permits a validated, checksum-pinned vertical emission profile; spherical
line-of-sight integration uses the observer's real altitude. Geometry remains
separate from the wavelength-dependent Noll atmospheric attenuation stage.

Its solar-activity
input is F10.7 radio flux in solar flux units. By default NSB resolves F10.7
from the bundled offline store for the evaluation UTC date; use
`--solar-radio-flux-sfu` for an explicit override or `--f107-store` for a pinned
local dataset. See [F10.7 resolver](../nsb_components/airglow/f107-resolver.md).

A target below the horizon has no airglow. When the Sun is not 10° below the horizon the
airglow of a result is zero too, and its outcome is `outside-model-domain`: the sky is
not dark then. The guide lists
[what each result and error says](../nsb_components/airglow/README.md#what-a-result-or-an-error-says).

CLI selection and override:

```bash
--components airglow
--solar-radio-flux-sfu 130
--airglow-model paranal-palace-v1
--airglow-vertical-profile profile.toml
```

A custom vertical profile requires explicitly selecting the continuum-only
model, as above; the default Oxygen model rejects nonstandard geometry.
Without `--airglow-model`, NSB selects Automatic Oxygen. Built-in site
profiles may select explicit planning assumptions, but the current CTAO profiles
do not include dedicated site-calibrated airglow continua. Selecting a geometry,
extinction model, or measured F10.7 does not upgrade scientific maturity.
See the [Airglow runtime guide](../nsb_components/airglow/README.md).

## Scattered moonlight

Two model choices are available:

| CLI value | Library model | Intended use |
| --- | --- | --- |
| `jones2013` | `MoonlightModel::Jones2013Spectral` | Default wavelength-resolved model used for integrated NSB evaluation |
| `ks1991` | `MoonlightModel::KrisciunasSchaefer1991` | Published analytic V-band reference and comparison model |

```bash
--components moon
--moonlight-model jones2013
```

Atmospheric assumptions are selected through the model site profile. The Jones
implementation and its validation limits are documented in
[Jones 2013 moonlight](../nsb_components/moonlight/jones2013-validation.md).

## Twilight

The other components do not know whether the Sun has just set. Add twilight to observe
while the Sun is between 11° and 18° below the horizon, or to let the brightness of the sky
decide when the night starts:

```bash
--components all,twilight
```

It needs the Sun at −11° or lower and a target 24° above the horizon or higher. A point
outside those limits is an error, because the sky is not dark there. A window search leaves
out the times when the Sun is higher, and rejects a threshold that could accept them. See
[Twilight](../nsb_components/twilight/README.md) for the model and its uncertainty.

## Meaning of `all`

`ComponentMask::ALL`, `ComponentMask::DEFAULT`, and CLI `--components all` are
the same production-safe composition.

- Without an embedded validated production starlight asset, `all` contains
  zodiacal light, airglow, and moonlight.
- With an embedded validated production starlight asset, `all` also contains
  starlight.
- There is no bundled experimental starlight fallback in `all`.
- Twilight is never in `all`. Name it: `all,twilight`, or
  `ComponentMask::ALL | ComponentMask::TWILIGHT`.

Downstream systems should record the returned model version and component list
instead of assuming that `all` always expands to a fixed number of components.

## Scientific maturity

Software readiness and scientific calibration are separate. A component may be
reliable as software while still being a generic model, planning preset,
published reference, proxy, or experimental product. Use
[Model maturity](../specifications/model-maturity.md), [Scientific metadata](../specifications/scientific-metadata.md),
and the [Validation matrix](../specifications/validation.md) when deciding whether a result is
appropriate for scientific or operational use.
