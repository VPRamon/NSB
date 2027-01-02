# Validation matrix

Status: Current repository validation map.
Audience: Scientific reviewers, maintainers, and downstream users evaluating
fitness for use.
Scope: Evidence, units, tolerances, deviation classes, and known missing
external campaigns.
Non-goals: This document does not certify any future bundled starlight asset or
site-calibrated CTAO product.

NSB distinguishes implementation identities, published references, external
observations, and sanity envelopes. A broad envelope is not external validation.

| Area | Evidence | Units/band | Tolerance | Deviation class |
|---|---|---|---|---|
| Component sum | `end_to_end_validation.rs` | ph cm⁻² ns⁻¹ sr⁻¹, 300–650 nm | `1e-12 * max(total,1)` | Implementation error |
| Window classification | sampled public evaluator curve | typed radiance and UTC | classification identity | Implementation error |
| Event boundaries | independent Siderust interval intersection | UTC seconds | 120 s | Implementation error/upstream refinement |
| Position of the Moon and the Sun | JPL Horizons, eleven positions at six observatories from 1993 to 2025, without refraction | degrees | 0.001 for the Moon; 0.007 for the Sun, whose aberration is left out | Implementation error |
| Zodiacal table | Leinert et al. (1998), Tables 16 and 17 | S10 at 500 nm | exact at every published value | Implementation error |
| Noll extinction | numeric formula fixture | dimensionless transmission | `1e-12` absolute | Implementation error |
| KS91 full Moon | `external_reference_cases.csv` citing PASP 103, 1033 | approximate Johnson V mag arcsec⁻² | 0.7 mag | Model choice |
| Airglow Automatic (v0.2.0 Oxygen) | checksum-pinned PALACE continuum plus Og/Or line assets; selection/geometry/domain equivalence against explicit Oxygen; retrospective Patat development comparisons (not independent admission) | ph cm⁻² ns⁻¹ sr⁻¹, 300–650 nm; standard geometry, extrapolated beyond zenith distance 60° | exact Automatic/explicit Oxygen equality; zenith records down to the horizon | Implementation error or experimental-model limitation; LVM absolute admission pending |
| Airglow explicit continuum | checksum-pinned PALACE v1 continuum product; official PALACE continuum cross-check; month/time/F10.7/runtime regressions | R/nm source; ph cm⁻² ns⁻¹ sr⁻¹ runtime, 300–650 nm plus 445/551 nm diagnostics | byte-identical regeneration; PALACE integral relative difference `3.88e-7`; strict stored output tolerances | Implementation error, model-semantic difference, or documented planning limitation |
| Airglow vertical geometry | synthetic thin/broad/two-layer profiles; spherical LOS refinement; observer-height cases | dimensionless geometry factor | zenith exact; thin-shell relative tolerance derived from 20 m profile; refinement convergence | Implementation error; profile representativeness remains a data limitation |
| Experimental starlight | synthetic contrast and HEALPix completeness | proxy radiance plus S10 diagnostics | deterministic | Implementation error only; no science claim |
| Validated external starlight admission | caller map plus TOML sidecar | declared calibrated integrated band plus B/V diagnostics | exact integrity/header checks; plane/pole >= 1; seam jump <= 1; declared flux tolerance | Implementation error or rejected caller evidence |
| Lunar scattering | PythonicDISORT, shared aerosol phase grid | 305, 385, 475 and 640 nm, zenith angles up to 60° | <0.2% flat solver, <0.6% spectral path for black ground | Numerical comparison |
| Twilight | zenith brightness of Patat et al. (2006) in U, B, V and R, Sun from −11° to −15°; level at −12° of Yoachim et al. (2016) | mag arcsec⁻² | 0.2 mag; 0.13 mag | Model choice; the first is the data behind the model |
| Solar spectrum | CALSPEC solar reference spectrum (Colina et al. 1996), pinned by checksum; Leinert et al. (1998), Table 19 | W m^-2 nm^-1, 300–650 nm | exact regeneration; input/output checksums and redistribution terms; zodiacal radiance of Table 19 within 5 % | Implementation, provenance or licensing error |
| CTAO-N/S | explicit assumptions only | atmosphere and airglow profile | none | Data limitation |

## Threshold Window Contract

Threshold-window search uses prepared physical intervals to reduce repeated
event work:

- Sun-altitude and target-visible periods define candidate windows;
- nights, with the Sun more than 10° below the horizon, decide when airglow is
  evaluated;
- moonrises and moonsets are edges too, because moonlight jumps there. Whether the
  Moon is up is decided at each instant.

These intervals are search acceleration, not replacement science. When a sample
or crossing is evaluated inside a relevant interval, NSB calls the exact
component evaluator. Candidate windows are further split at the edges of a
night, at PALACE hour changes and at Moon-visibility boundaries before adaptive
search, so no smoothness assumption crosses a physical regime boundary. An
interval that the adaptive search cannot resolve is an error; there is no scan
fallback (see the [adaptive search contract](adaptive-search.md)). Boundary
refinements remain bounded by the documented crossing tolerance; changes
larger than that are treated as implementation defects unless a reviewed
change of a model explains them.

## Independent reference fixture

`crates/nsb/tests/data/external_reference_cases.csv` stores source, locator,
quantity, unit, band, expected value, tolerance, assumptions, and deviation
class. The current cleared case is the published Krisciunas & Schaefer (1991)
full-Moon reference. It validates the alternate analytic model, not the Jones
spectral default or CTAO site calibration.

Required classifications are:

- `implementation-error`: code or unit defect; blocks release;
- `model-choice`: difference caused by a documented physical model or band;
- `data-limitation`: missing provenance, catalogue depth, site data, or quality.

## Bundled asset validation

Run:

```bash
nsb-data dataset <dataset> validate --config <run.toml>
```

The verifier rejects an unsupported manifest schema, empty required metadata,
duplicate paths, missing/unregistered files, invalid or drifting SHA-256 values,
and configured asset-header mismatches. Runtime starlight loading repeats the
manifest/header contract check and uses a compile-time checksum assertion.

Unknown source releases or licenses are recorded explicitly in the manifest.
They are promotion blockers, not verifier exceptions.

## Experimental starlight

The generation pipeline validates complete HEALPix coverage, finite/nonnegative
values, flux conservation, Galactic plane/pole contrast, and longitude wrapping.
It can emit a JSON diagnostics report containing source/pixel counts, totals,
diagnostic pass/fail values, photometry model, maturity, and output checksum.

These diagnostics validate construction, not astrophysical calibration. The registered compact production map is distinct from these experimental
products; construction checks alone do not demonstrate observational accuracy.

## Validated external starlight

Caller-supplied production overrides undergo admission that verifies SHA-256,
manifest schema/completeness, exact header values, full Galactic HEALPix
coverage, finite/nonnegative values, plane/pole contrast, and longitude-wrap
continuity. If input B/V flux totals and tolerance are present together, flux
conservation is recomputed. Otherwise the sidecar must still attest that flux
conservation was validated and point to its report. Production admission also
requires a non-proxy photometry identifier and an independent comparison.

These checks establish a fail-closed evidence contract; they do not make an
unreviewed caller claim true. Scientific users remain responsible for reviewing
the referenced catalogue license, calibration, and comparison report.

## Bundled Starlight admission

The registered compact runtime map and sidecar are active in four-component
defaults, with checksum-specific conditional redistribution approval under #103.
The current decision and permitted channels live in
[the release-candidate bundle](../nsb_components/starlight/release-candidate/README.md).
The decision covers the Starlight files only and controls their distribution status.
Repository-only candidate CSVs remain excluded from runtime packages. Integrity,
redistribution approval and cross-implementation agreement do not establish
independent observational accuracy.

## Independent observational evidence

The [scientific validation and limitations guide](../scientific-validation.md)
summarizes the released product's fitness for use, observational comparisons
and their known applicability limits. Internal numerical regressions, synthetic
solver checks and cross-implementation comparisons must not be mistaken for
independent observational admission.

A previously evaluated NSB revision (`1b2556727205694c7765ef0d254c5d1b301582ec`,
**not v0.2.0**) was assessed on 94 held-out Patat/FORS1 spectra across 17
nights in 365–650 nm. Reported relative mean absolute errors were approximately
0.361 for that NSB revision and 0.152 for a calibration-night
baseline. That observation cohort subsequently informed Oxygen development,
so newer Oxygen scores on it are development diagnostics rather than fresh
independent validation. DESI comparisons cover three independent nights and do
not establish absolute predictions. LVM absolute equivalence remains unadmitted
because of diffuse calibration, uncertainty and complete-observable constraints.

No independent campaign in this release establishes CTAO site calibration or
general absolute optical predictive accuracy. The
[consumer protocol](validation-consumer.md) describes requirements for an
independent campaign without changing the interpretation of historical results.

## Commands

```bash
cargo test -p nsb --test end_to_end_validation --locked
cargo test -p nsb --lib components::moonlight:: --locked
cargo test -p nsb --test science_metadata --locked
cargo test --workspace --locked
```
