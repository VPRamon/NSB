# Integrated starlight

Status: Current runtime and data-product guide.
Audience: Users selecting Starlight and maintainers producing maps.
Scope: Map-backed calculation, offline generation, production admission, and limits.

## What it is

Integrated starlight is the unresolved flux of catalogue stars along a line of
sight. NSB evaluates it from an immutable Galactic HEALPix map prepared offline;
runtime evaluation never downloads Gaia, Hipparcos, Tycho, or other catalogues.

A Starlight map is a scientific data product, not merely a cache. It carries
provenance, checksum, calibration, validation-domain, uncertainty, and licence
metadata.

## Runtime behaviour

The runtime path is:

```text
ICRS/J2000 target direction
  -> transform to Galactic coordinates
  -> HEALPix pixel lookup in the admitted map
  -> apply optional non-negative scale
  -> carry the radiance through the atmosphere to the observer
  -> return diagnostics and 300–650 nm photon radiance
```

The admitted HEALPix product is top-of-atmosphere radiance and is not modified.

## Atmospheric propagation

`StarlightExtinction` selects how a map value reaches the ground:

| Choice | Identity | Result |
| --- | --- | --- |
| `SolarShapeFirstOrder` (default) | `solar-shape-first-order` | Attenuated light plus an approximate scattered term; zero at and below the horizon |
| `None` | `none` | Top-of-atmosphere map value at any altitude, as in `nsb-model-v1` |

The default model is

```text
L_ground(pixel, z) = L_toa(pixel) · T(z) + mean(L_toa) · S(z)
```

- `T(z)` is the direct transmission `exp(−τ X(z))`.
- `S(z)` is the first-order scattering of a uniform sky of unit radiance.
- `τ` adds Rayleigh scattering at the local pressure (Bodhaine et al. 1999) and
  the aerosols of the site profile. `X` is the Young (1994) airmass. The aerosol
  phase function is the bundled Mie table of the moonlight component.
- Both factors are averages over 300–650 nm. The map holds one number per pixel,
  so its spectrum is not known; the photon spectrum of the bundled solar
  reference, a 5772 K Planck curve, is used instead.

B/V diagnostics, when the map has them, use the factors at 445 and 551 nm.

Map uncertainties go through the same factors. Statistical errors of different
pixels are independent and add in quadrature, so they almost vanish in the mean:
in the bundled map a pixel has 0.6 % (median) and the mean 0.017 %. Systematic
errors add linearly, as errors that every pixel shares, and the mean keeps 6.3 %.
Neither includes the error of the propagation itself. The
[uncertainty contract](uncertainty-contract.md#8-runtime-evaluation) has the details.

For average Paranal conditions:

| Zenith distance | `T` | `S` | `T + S` |
| ---: | ---: | ---: | ---: |
| 0° | 0.816 | 0.084 | 0.900 |
| 45° | 0.756 | 0.103 | 0.859 |
| 60° | 0.682 | 0.126 | 0.808 |
| 75° | 0.509 | 0.178 | 0.687 |

Known limits:

- **Assumed spectrum.** Real pixels are redder or bluer than the assumed curve.
  With blackbodies of 4500 K and 10000 K, `T + S` moves by +2 % and −5 % at the
  zenith, +4 % and −9 % at 60°, and +7 % and −14 % at 75°. This is a
  sensitivity, not a calibrated uncertainty.
- **Uniform diffuse sky.** The scattered term uses the average of the map, so it
  is too low near the Milky Way and too high far from it.
- **Simplified air.** Aerosols do not absorb, the ground is black, and ozone and
  higher scattering orders are left out.

The model has numerical checks only: an independent quadrature
(`scripts/generate-starlight-propagation-reference.py`) and, for Rayleigh
scattering, the layered solver of `nsb::transport::single`. It has not been
compared with observations, so the component is labelled `generic-clear-sky` by
default. With `None`, an admitted map keeps its `production` label.

### Sub-bands

`NsbEvaluator::integrate_band` and `integrate_band_components` need to know how
the light of a pixel is divided among wavelengths, and the map does not say.
`StarlightSpectrum` selects the answer:

| Choice | Identity | Result |
| --- | --- | --- |
| `Unknown` (default) | `unknown` | Sub-bands of starlight are an error |
| `SolarShape` | `solar-shape` | Every pixel has the photon spectrum of the solar reference |

`SolarShape` is the assumption that the default propagation already makes, but
here its error is much larger. It partly cancels over the full band and not in a
narrow one. If the light had the colour of another blackbody, the source light in
each band would differ from the assumed one by:

| Band | 4500 K | 5000 K | 7000 K | 10000 K |
| --- | ---: | ---: | ---: | ---: |
| 300–350 nm | −52 % | −33 % | +51 % | +152 % |
| 400–450 nm | −21 % | −12 % | +11 % | +21 % |
| 500–550 nm | +7 % | +5 % | −8 % | −23 % |
| 600–650 nm | +32 % | +17 % | −19 % | −42 % |

These are sensitivities, not uncertainties. Each result names the assumed spectrum
in its provenance. `evaluate` does not use this choice.
`NsbEvaluator::starlight_band_propagation` gives the two factors of a sub-band for
one altitude.

Spectral maps do not use this approximation. They have their own bins and go
through the experimental evaluator listed at the end of this page.

## Approved, registered and published configurations

The active [redistribution decision](release-candidate/redistribution-review-decision-v1.json)
is `approved_with_conditions` for the exact regenerated v1 artifact hashes.
The approved compact binary and provenance sidecar are registered for offline
four-component Rust/Python defaults. Approval remains scoped to the recorded
channels, Gaia noncommercial restrictions and source-specific attribution; it
is separate from the AGPL code license and does not establish publication.
`validated_external` and explicitly experimental map APIs remain available.
See the [reset record](release-candidate/schema-reset-v1.md) for the recorded
byte equivalence and the checksum-bound external evidence still required before
release.

Production registration does not claim an upload. The immutable approval
inventory records planned channels; the current inventory records registration
and, after publication, the channels actually used. See the
[activation and publication procedure](release-candidate/README.md#approval-and-publication-lifecycle).
Published release facts are established from the tagged registry, checksums,
notices and successful distribution checks.

## Producing and admitting a map

The frozen combined 300–650 nm scientific product uses candidate-v1,
196,608 Galactic HEALPix pixels and checksum-pinned validation/provenance.
Its packed CSV is a scientific comparison reference. Production uses
`nsb-healpix-starlight-binary-v1` and a
`nsb-starlight-runtime-manifest-v1` sidecar: all radiances and uncertainty f64
values are lossless, with declared RING/NESTED ordering, units and SHA-256.
The [format and evidence contract](release-candidate/README.md#compact-runtime-transport-binary-v1)
describes the exact encoding and admission checks. Older CSV/external contracts
remain supported but are not the compact release product.

Production requires technical/independent scientific evidence and the separate
human redistribution decision. Software is AGPL-3.0-only; protected Gaia data
retain BY-NC conditions and all source-specific notices. No software licence
waives those restrictions. Only the exact approved compact pair may enter the
Git/crates.io/PyPI channels named in the decision.

## Related documentation

- [Starlight data-product pipeline](map-generation.md)
- [Starlight science requirements](science-requirements.md)
- [Starlight map validation](map-validation.md)
- [External Starlight manifest](external-manifest.md)
- [Redistribution and attribution](licensing/README.md)
- [Atmospheric transport](../../specifications/atmospheric-transport.md)

## Archived validation provenance

The pinned candidate gates and validation reports are historical evidence.
Their references to `performance-v1.json`, `documentation-wording-audit-v1.md`,
`starlight-final-promotion.yml` and the retired CSV benchmark describe earlier
runs, not current tools. Retrieve those inputs from the
[pre-reset revision](https://github.com/VPRamon/NSB/tree/3b3a59ca33e1396d6cf879226efc5cb232cd315e).
Current publication checks live in `publish.yml`; numerical validation and
compact runtime performance remain covered by the maintained tests/benchmarks.

The explicit experimental native-bin atmospheric workflow is documented in
[the evaluator integration guide](../../validation/spectral-starlight-evaluator-304.md).
It is separate from ordinary broadband evaluation and preserves uncomputed orders.
