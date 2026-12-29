# T2. Instrument core

Status: implemented on the local branch `feat/instrument-core`.

## Problem

NSB stops at the radiance of the sky. Planning and simulation of a telescope need
the photon rate of each pixel, which NSB did not provide.

## What was done

- The `nsb-instrument` crate, on top of the public API of `nsb`. Its
  [README](../../crates/nsb-instrument/README.md) explains the model, its
  conventions and its limits.
- A synthetic telescope example. Its numbers do not describe a real instrument.
- `scripts/tests/test_release_metadata.py` now copies the manifests of `nsb-gui`
  and `nsb-presets`. Four of its tests failed without them.

## Left out

- **Starlight and moonlight.** Added later in
  [T3](T3-ground-bands-all-components.md).
- **Real telescopes, point-spread functions and single stars.** See
  [T4](T4-real-telescope-and-bright-stars.md).
- **CLI, Python and GUI access.** Only the Rust library exists.

## Cost

The camera takes one `Sky` of `nsb` per pointing, which finds what all its directions
share only once. With all the components, 1801 pixels and 70 spectral bins take 18 ms on
eight cores (`cargo bench -p nsb-instrument`).
