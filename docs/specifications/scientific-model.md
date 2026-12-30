# Concepts and implementation

Status: Current overview of the runtime model.
Audience: Library users, CLI users, and new contributors.
Scope: Core quantities, component selection, evaluator behavior, and scientific
interpretation boundaries.
Non-goals: This guide is not a validation report or a release checklist.

Night-sky background is photon radiance arriving from diffuse and unresolved
sources. NSB reports the sum over 300–650 nm in photons per square centimetre per
nanosecond per steradian.

## Query inputs

- observer: geodetic longitude, latitude, and ellipsoidal height;
- time: typed UTC instant;
- target: ICRS/J2000 right ascension and declination;
- components: a bit mask selecting physical contributors.

Siderust supplies time scales, coordinates, ephemerides, atmosphere primitives,
events, and HEALPix. NSB supplies component composition, empirical NSB assets,
atmospheric-transport orchestration (`nsb::transport`), planning searches,
maturity metadata, and CLI presentation.

Atmospheric propagation is conceptually separate from source emission and from
future instrument response. The reusable transport foundation lives in
`nsb::transport` (identity and direct Beer–Lambert paths). Existing components
may still apply component-specific propagation until generic transport coverage is defined
explicitly; see [Atmospheric transport](atmospheric-transport.md).

## Components

Zodiacal light is sunlight scattered by interplanetary dust. Airglow is
atmospheric emission varying with season, time of night, solar activity, and
viewing geometry. Moonlight is lunar light scattered in the atmosphere.
Twilight is sunlight scattered in the atmosphere while the Sun is below the horizon.
Integrated starlight is unresolved catalogue-star flux mapped in Galactic
coordinates. The map is measured above the atmosphere; `StarlightExtinction`
carries it to the observer with an approximate band-averaged model. See
[Integrated starlight](../nsb_components/starlight/README.md#atmospheric-propagation).

`MODEL_VERSION` is `nsb-model-v2` since that propagation became the default. In
`nsb-model-v1` the total added the unattenuated map value to the other
components, which are evaluated at the ground.

`ALL` includes Zodiacal, Airglow, Moonlight and the registered compact production
Starlight map. The exact runtime assets have conditional redistribution approval
under #103; this is separate from observational accuracy. Experimental spectral
maps, scattering and [twilight](../nsb_components/twilight/README.md) remain opt-in and do
not alter default predictions.
A validated external override
admits production metadata only after its map and provenance sidecar pass the
complete fail-closed contract.

## Point and window evaluation

`NsbEvaluator` loads immutable tables once. Point evaluation composes selected
components.

Window evaluation prepares a threshold context for the whole query:

```text
UTC query window
  -> TT/MJD search window
  -> Sun-altitude periods, with the Sun at -11° or lower when twilight is selected
  -> nights with airglow, when airglow is selected and the Sun may be above -10°
  -> target-visible periods
  -> Moon-up periods when moonlight is selected
  -> candidate windows
  -> smooth subwindows split where a component changes regime
  -> adaptive exact-sample search with bracketed crossing refinement
```

This context avoids recomputing the same solar and lunar event information for
every sampled time. It does not replace the physical component models: accepted
threshold crossings are still evaluated against the exact zodiacal, airglow,
moonlight, and starlight component functions. Point evaluation needs no
interval: airglow checks the altitude of the Sun at the time of the query.
The [adaptive search contract](adaptive-search.md) describes the subwindows and
what happens when one cannot be resolved.

## Scientific interpretation

Maturity metadata is part of the result, not documentation-only text. Generic,
planning, proxy, published-reference, experimental, and calibrated meanings
must remain distinct. B/V values are central-wavelength diagnostics until a
validated passband integration replaces them.
