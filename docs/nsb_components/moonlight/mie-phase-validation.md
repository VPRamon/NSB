# NSB moonlight Mie phase grid v1

## Scientific objective and Jones context

`moonlight_mie_nsb_v1.dat` is an independently calculated, NSB-owned aerosol
phase-function table for the Jones et al. (2013) scattered-moonlight runtime.
The runtime grid is NSB-owned; the ESO-lineage `mie_m15s1.dat` bytes are neither
an input nor a generation target.

The grid supplies the angular redistribution of a single scattering event.
The site profile sets the optical depth. See the [runtime calculation](README.md)
for how NSB combines molecular and aerosol scattering.

## Published assumptions and independent choices

Jones et al. (2013), Sect. 2.6 and Table 2, explicitly publish remote-continental
lognormal modes and select real refractive index 1.5 with relative mode amounts
100%, 45%, 5%, and 100%. The admitted model is:

| Mode | number density (cm^-3) | modal radius (um) | log10(s) | admitted fraction |
|---|---:|---:|---:|---:|
| Tropospheric nucleation | 3200 | 0.010 | 0.161 | 1.00 |
| Tropospheric accumulation | 2900 | 0.058 | 0.217 | 0.45 |
| Tropospheric coarse | 0.300 | 0.900 | 0.380 | 0.05 |
| Stratospheric | 4.49 | 0.217 | 0.248 | 1.00 |

The paper attributes the mode parameters to Warneck & Williams (2012), states
that they are number distributions, and describes the selected mixture as the
combination matching the Patat et al. (2011) Paranal extinction curve. Jones
uses a single refractive index for the selected reconstruction; no wavelength
dependence or absorptive imaginary part is published for this calculation.

NSB interprets the paper's tabulated `log s` as base-10 logarithmic width, so
the standard deviation in ln(radius) is `ln(10) log10(s)`. It uses a constant
complex refractive index `1.5 + 0i`. These are explicit implementation choices
where the paper does not specify log base or dispersion. No value was tuned to
the reference LUT. The altitude profiles in Jones control column optical depth,
not the normalized phase function, and are consequently not generator inputs.

## Solver, equations, and licensing

The generator is a small Rust implementation of the spherical-particle Mie
amplitude recurrences in Bohren & Huffman (1983), equations 4.74 and 4.88. It is
part of `nsb-data-tools` under AGPL-3.0-only and uses `num-complex` 0.4.6
(MIT/Apache-2.0) for complex arithmetic. There is no external solver or input
dataset. Per-particle intensities are combined using number density times Mie
scattering cross section, `n(r) pi r^2 Q_sca`, before normalization.

The convention is

```text
integral over 4pi of P_M(theta, lambda) dOmega = 4 pi
g(lambda) = (1 / 4pi) integral P_M cos(theta) dOmega
```

This matches the Jones single-scattering equation, which applies `P/(4 pi)`.
The generated rows use the analytic coefficient normalization; validation
independently checks the resulting grid using trapezoidal quadrature of
`P(theta) sin(theta)` at the native angle nodes. This is not the exact
solid-angle integral of the runtime piecewise-linear `P(theta)` interpolant.
The latter has a measured maximum relative normalization deviation of
`1.685e-4` (about 0.017%).

NSB divides the tabulated phase by 4π for a probability density per steradian.
The aerosol single-scattering albedo is 0.97.

## Numerical grid and integration

The artifact schema is `nsb-moonlight-mie-phase-v1`. It contains 36 wavelengths
from 300 through 650 nm at 10 nm spacing and 355 scattering angles from 0 through
180 degrees on a refined, non-uniform grid. The grid uses 0.0125-degree spacing
at the forward edge, progressively coarsening to 1 degree between 10 and 170
degrees, then refining symmetrically to 0.125 degrees at the backward edge.
Rows are wavelength-major and retain the compact text format understood by
`ScatterGrid`; runtime evaluation remains bilinear LUT interpolation.

Each mode is integrated in ln(radius) with composite Simpson quadrature over
plus/minus eight lognormal standard deviations and 1280 even intervals. All
axes, bounds, formatting, ordering, and solver inputs are pinned in
`crates/nsb-data-tools/config/moonlight-aerosol-nsb-v1.toml`.

### Convergence evidence

The ignored `production_quadrature_convergence` test records expensive sensitivity
runs. Relative to the admitted ±8σ/1280 production configuration:

| Perturbation | maximum pointwise phase change | maximum absolute change in g |
|---|---:|---:|
| seven instead of eight radius sigmas, 1120 intervals | 0.019768% | 1.184209e-9 |

The bound sensitivity is concentrated in the very narrow forward peak produced
by the mathematically unbounded coarse-mode lognormal tail; the asymmetry
integral is stable. Eight sigma is retained as the explicit production bound
because the physical large-particle cutoff is not published. This forward-angle
limitation is part of the v1 model uncertainty.

The lifecycle's direct-solver interpolation probes report a worst relative
error of `1.781e-3` for the admitted refined angular grid. This check includes
sub-cell probes at the forward and backward edges and remains independent of
the artifact interpolation implementation.

The lifecycle also evaluates the direct solver at every 10 nm spectral
midpoint from 305 through 645 nm, at representative forward-lobe,
low/intermediate, near-90-degree, and backward angles. It compares those
values with the runtime-equivalent bilinear interpolation of the published
grid. The production result is a worst relative error of `3.691e-1` (36.91%),
concentrated in the narrow forward lobe. The validation gate therefore uses an
explicit `0.4` (40%) upper bound for this known v1 discretization limitation;
it is separate from the `3.0e-3` angular interpolation bound and detects any
future spectral degradation beyond the measured production behavior.

## Physical and integral validation

The lifecycle validation checks finite/non-negative values, strictly increasing
axes, exact domain endpoints, the 4-pi integral, a physical asymmetry range, and
forward scattering at every wavelength. For the admitted artifact:

- worst relative 4-pi trapezoidal normalization error: `7.371e-5`;
- asymmetry-factor range: `0.573705` to `0.675937`;
- worst absolute coefficient-vs-grid asymmetry difference: `1.513e-5`;
- worst direct-solver interpolation probe error: `1.781e-3`;
- worst off-grid spectral/bilinear interpolation error: `3.691e-1` (gate:
  `< 0.4`);
- `P(0 deg) > P(90 deg)` at every wavelength;
- output SHA-256: `8ac2548e2699dee1448f60d867d4c2fd5a49b4702dba63297972e81cb3cb4bbc`.

Jones Fig. 9b provides only a graphical primary-reference comparison. The NSB
result reproduces the reported strong forward lobe, much weaker intermediate
and backward scattering, and modest wavelength dependence. No quantitative
curve values are published, so exact numerical agreement is not claimed.

## ESO reference diagnostic

After the model and production settings were fixed independently, the generated
grid was compared offline with the reference LUT where the domains overlap.
That comparison is diagnostic only: the reference solver details, radius
cutoffs, refractive-index treatment, normalization processing, and exact bytes'
provenance are not fully documented. The historical `mie_m15s1.dat` bytes are
not a generator input and are not shipped by NSB.

The discrepancy is expected because the reference solver details, radius
cutoffs, refractive-index treatment, normalization processing, and exact bytes'
provenance are not fully documented. No generator input was changed in response.

## Integration policy and limitations

See the [scattering tests](README.md#numerical-validation) for the numerical
checks of this grid in the current runtime.

Spherical particles, constant real refractive index, the eight-sigma cutoff, and
the paper's underspecified log-width notation are known limitations. Jones also
notes that Mie spheres can underrepresent nonspherical large-angle backscatter.

## Reproduction

Run, in order:

```bash
cargo run --locked -p nsb-data-tools --bin nsb-data -- dataset moonlight-scattering update --config crates/nsb-data-tools/config/moonlight-scattering.toml
cargo run --locked -p nsb-data-tools --bin nsb-data -- dataset moonlight-scattering build --config crates/nsb-data-tools/config/moonlight-scattering.toml
cargo run --locked -p nsb-data-tools --bin nsb-data -- dataset moonlight-scattering validate --config crates/nsb-data-tools/config/moonlight-scattering.toml
cargo run --locked -p nsb-data-tools --bin nsb-data -- dataset moonlight-scattering publish --config crates/nsb-data-tools/config/moonlight-scattering.toml
```

The pinned model-input SHA-256 is
`d63543d5b168e27669479fc0004f0a9c21f94de81b83920981e4a61c8ae24e82`.
Running build twice produces the identical output checksum above.

## References

- Jones et al. 2013, A&A 560 A91, DOI 10.1051/0004-6361/201322433.
- Patat et al. 2011, A&A 527 A91, Cerro Paranal extinction curve.
- Warneck & Williams 2012, *The Atmospheric Chemist's Companion*.
- Bohren & Huffman 1983, *Absorption and Scattering of Light by Small Particles*.
