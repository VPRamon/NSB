# T1. Carry default starlight through the atmosphere

Status: implemented on the local branch `feat/starlight-atmosphere`.

## Problem

`NsbEvaluator::evaluate` added the bundled starlight map to the other components
without any atmosphere. The map is top-of-atmosphere radiance, while zodiacal
light, airglow and moonlight are evaluated at the ground. The total was therefore
too bright, by more the lower the target, and a target below the horizon still
gave starlight. `integrate_band` already refused that same sum.

## What was done

- `StarlightExtinction`, active by default. The model, its values and its limits
  are in [Integrated starlight](../nsb_components/starlight/README.md#atmospheric-propagation).
- `StarlightExtinction::None` reproduces NSB 0.3.0 bit for bit.
- Rust, CLI, Python and `nsb-gui` expose the choice. `MODEL_VERSION` is
  `nsb-model-v2`.

## Left out

- **Sub-bands.** Done later in [T3](T3-ground-bands-all-components.md).
- **The real sky as diffuse source.** Done later: the scattered term used the map mean
  and now follows the sky of the observer.
- **A spectrum per pixel.** It would remove the assumed solar shape, which is the
  largest known error. It needs a full-sky spectral map over 300–650 nm; the
  available one covers 360–570 nm.
- **Comparison with observations.** None has been made.
