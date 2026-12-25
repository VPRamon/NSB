# T3. Ground radiance in sub-bands for every component

Status: not started. Depends on T1 (starlight at the ground) and on the
instrument core of ticket T2, which lives on its own local branch and is the
first user of this work.

## Problem

`NsbEvaluator::integrate_band` and `integrate_band_components` accept zodiacal
light and airglow only. They reject starlight, and the Moon whenever it is not
zero. An instrument needs the spectrum of all four, because it multiplies each
wavelength by its own efficiency.

## Proposal

- **Moonlight.** The Jones 2013 model is already spectral inside. Expose the
  integral over a sub-band with the same samples that give the 300–650 nm total.
  The Krisciunas and Schaefer model is V-band only and must keep failing.
- **Starlight, bundled map.** It has one number per pixel. A sub-band needs the
  same assumed solar shape that T1 uses. The result must say so in its metadata,
  and the sub-bands of 300–650 nm must add up to the value of `evaluate`.
- **Starlight, spectral map.** Its native bins cover 360–570 nm. Use
  `evaluate_spectral_starlight` for them and never extrapolate outside.

## Done when

- The sum over any partition of 300–650 nm equals `evaluate` for each component,
  within the stated quadrature error.
- A band without a spectral basis fails with an explicit error, never zero.
- Every result names the spectral assumption behind it.

## Open question

Whether the assumed shape should be opt-in for sub-bands. An error in the shape
partly cancels over the full band, but not in a narrow filter.
