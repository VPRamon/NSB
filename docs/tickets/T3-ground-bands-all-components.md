# T3. Ground radiance in sub-bands for every component

Status: implemented on the local branch `feat/ground-bands`, which joins
`feat/starlight-atmosphere` ([T1](T1-starlight-atmosphere.md)) and
`feat/instrument-core` ([T2](T2-instrument-core.md)).

## Problem

`NsbEvaluator::integrate_band` and `integrate_band_components` accepted zodiacal
light and airglow only. An instrument needs the spectrum of all four components,
because it multiplies each wavelength by its own efficiency.

## What was done

- **Moonlight.** Sub-bands integrate the spectrum behind the Jones 2013 total. The
  V-band model of Krisciunas and Schaefer still fails.
- **Starlight.** `StarlightSpectrum::SolarShape` divides the map value with the
  solar shape that T1 already assumes. The rules and the size of the error are in
  [Integrated starlight](../nsb_components/starlight/README.md#sub-bands).
- **Consistency.** The sub-bands of any partition of 300–650 nm add up to
  `evaluate` for each component.
- **Camera.** `nsb-instrument` accepts the four components. It reads the star map
  at every ray, because the map changes faster than the grid of directions.

## Decision

The assumed shape is opt-in. In a narrow band it can be wrong by a factor of two,
so a sub-band of starlight stays an error until the caller accepts it. Each result
names the assumption in its provenance.

## Left out

- **Spectral maps.** They cover 360–570 nm, cannot reproduce `evaluate`, and keep
  their own evaluator, `evaluate_spectral_starlight`. The camera rejects them.
- **A colour for each pixel.** It would remove the largest error of this work. The
  bundled map has no B or V values to estimate it from.
- **Comparison with observations.** None has been made.
