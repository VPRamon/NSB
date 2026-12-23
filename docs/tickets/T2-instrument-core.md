# T2. Instrument core

Status: implemented on the local branch `feat/instrument-core`.

## Problem

NSB stops at the radiance of the sky. Planning and simulation of a telescope need
the photon rate of each pixel, which `nsb2` provides and NSB did not.

## What was done

- The `nsb-instrument` crate, on top of the public API of `nsb`. Its
  [README](../../crates/nsb-instrument/README.md) explains the model, its
  conventions and its limits.
- A synthetic telescope example. Its numbers do not describe a real instrument.
- `scripts/tests/test_release_metadata.py` now copies the manifests of `nsb-gui`
  and `nsb-presets`. Four of its tests failed without them.

## Left out

- **Starlight and moonlight.** They need sub-bands at the ground. That is ticket
  T3, on the starlight branch. The crate rejects them until then.
- **Real telescopes, point-spread functions and single stars.** See
  [T4](T4-real-telescope-and-bright-stars.md).
- **CLI, Python and GUI access.** Only the Rust library exists.

## Known cost

Each spectral bin calls `NsbEvaluator::integrate_band_components` once, and every
airglow call takes about 5.7 ms because it works out the phase of the night
again. That phase depends on the place and the time, not on the direction. Using
it once per instant inside `nsb` would make a camera image, and probably the sky
dome of `nsb-gui`, many times faster. It is a change of `nsb` and was left apart.
