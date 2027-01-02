# Scientific metadata and uncertainty

Status: Current metadata contract for API and CLI outputs.
Audience: Users interpreting NSB results and maintainers changing output
metadata.
Scope: Component maturity, provenance, uncertainty, B/V diagnostics, and asset
audit fields.
Non-goals: This document does not promote any component beyond the evidence
listed in [Validation matrix](validation.md).

Every `NsbComponent` includes a maturity status, provenance, validated domain,
band diagnostic, and optional relative uncertainty. Airglow additionally carries
structured scientific-model, solar-activity, and geometry identity where
applicable. Zodiacal metadata records the selected source model and atmospheric
propagation truthfully in provenance; the CLI model audit exposes their stable
machine-readable identities separately. CLI JSON preserves the structured
Airglow fields; CSV output retains scientific provenance and geometry audit
columns.

## Status vocabulary

| Status | Meaning |
|---|---|
| `Production` | Validated for a stated release domain |
| `GenericClearSky` | Generic atmosphere/sky assumptions, not site-calibrated |
| `PlanningPreset` | Named assumptions suitable for planning only |
| `Proxy` | Approximate conversion or diagnostic |
| `PublishedReference` | Supported published comparison model, not the default |
| `Experimental` | Capability without a production validation contract |

Default Automatic Airglow resolves to experimental PALACE Oxygen and reports
`Experimental` **component** maturity even when the independent site-profile
status is `GenericFallback` or `PlanningPreset`. Other default components
retain their own maturity statuses. No CTAO profile is currently calibrated.
Selection metadata is a runtime routing record, **not** a scientific-admission
record: `selection_kind`,
`resolved_model`, `used_automatic_fallback`, and `fallback_reason` do not
confer `Production`. Consumers must use the component's own `status` and
`validated_domain` alongside its resolved model. The missing independent
absolute oxygen-line calibration is tracked in
[NSB #280](https://github.com/VPRamon/NSB/issues/280).

## Physical integrated band and B/V diagnostics

`integrated` is photon radiance over 300–650 nm. `b_flux_s10`, `v_flux_s10`,
`b_mag`, and `v_mag` use `BandDiagnostic::MONOCHROMATIC_S10_PROXY`:

- B reference: 445 nm;
- V reference: 551 nm;
- surface-brightness zero point: 27.78;
- convention: `monochromatic-central-wavelength-s10-proxy`.

These are diagnostics, not Johnson passband integrations. Starlight's
V-S10-to-integrated factor is additionally a proxy and remains outside defaults.
Zodiacal, airglow, and Jones moonlight integrated values are derived from
wavelength-resolved spectra, while their B/V fields still use central samples.

## Component uncertainty

Airglow exposes relative one-sigma uncertainty when the empirical temporal and
spectral tables support it. Twilight exposes 0.3, the difference between its published
model and the images behind it. Zodiacal, moonlight, and starlight currently expose
`None`; consumers must propagate maturity and provenance instead of interpreting
missing uncertainty as zero.

Validated external starlight metadata includes dataset/release/license, source
selection and checksum, map checksum/resolution, photometry model, generation
command, validation report, independent comparison, and calibration status.
The library and CLI emit `Production` only after the strict external manifest
contract passes. A photometry model containing `proxy` or `experimental` is
rejected from that path and can only use experimental APIs.

Principal unquantified terms are catalogue completeness, aerosol/atmosphere
mismatch, intrinsic airglow variability, solar-spectrum provenance, scattering
approximations, and target geometry near model boundaries.

## Asset provenance

`crates/nsb/data/manifest.toml` is authoritative for file schema, SHA-256,
source, license, generator, generation command, validation report, calibration
status, and runtime inclusion. Runtime JSON exposes checksums for every embedded
asset. Incomplete inherited provenance is an explicit scientific limitation.
External starlight uses the equivalent sidecar contract because its bytes are
not part of the bundled registry.

## Zodiacal scientific model and propagation

Zodiacal source identity and atmospheric propagation are separate configuration
dimensions. `ZodiacalModel::Leinert1998` identifies the current scientific
source model. `ZodiacalExtinction::Noll2012Approx`, `DirectRayleighMie` and `None`
select propagation independently.

The component's provenance string includes the selected source identity, the
Leinert table and its scaling to the Earth-Sun distance, the bundled solar
spectrum, and the propagation actually applied.
When extinction is `None`, metadata must not claim Noll-2012 attenuation. The other
choices name the site profile and the origin of its atmosphere, and the component keeps
the maturity `generic-clear-sky`: a site profile does not calibrate the zodiacal light.
It must also describe the actual ground-observer semantics: horizon gating remains
active and `None` does not select an exoatmospheric evaluation mode.
The top-level CLI model audit exposes `zodiacal_model` and
`zodiacal_extinction` as separate stable identifiers.

No Zodiacal-specific field is added to `NsbComponentMetadata` in this
pre-freeze change. This follows the narrow metadata strategy already used for
Moonlight and avoids growing a component-specific field for every selector.
A future cross-component structured model-identity design can address that
symmetrically if required.

## Airglow scientific model identity

Airglow component metadata includes nested `airglow_selection` with the
resolved `AirglowModel` identity (`resolved_model`) actually selected by the
evaluator, plus selection kind and typed fallback reason. The first-release
Automatic v0.2.0 identity is `paranal-palace-oxygen-v1` (experimental
Paranal-derived planning fallback). This combines the checksum-pinned PALACE v1.0
continuum with experimental Og/Or oxygen emission lines, requires the standard
continuum geometry, and does not constitute independent
absolute observational admission. The explicit `paranal-palace-v1` selection
retains the historical continuum-only model, without oxygen lines; it also
preserves wider zenith-angle and custom-geometry workflows. Metadata identifies
Automatic versus explicit Oxygen separately despite identical numerical results.

An evaluated airglow component also has `airglow_zenith_domain`: its zenith
distance and whether it lies beyond the 60° of the scattering fit. Descriptors, the
day and targets below the horizon have none.

Physical outcomes live in a separate `airglow_evaluation` field present only
after a time-dependent evaluation, of the whole band or of a sub-band. Descriptors from
`describe_components` populate selection metadata without inventing an evaluation outcome.

| `physical_outcome` | `physical_zero_reason` | Meaning |
|---|---|---|
| `evaluated` | none | The model gives the radiance |
| `physical-zero` | `target-below-horizon` | No airglow reaches the observer from there |
| `outside-model-domain` | `outside-astronomical-night` | NSB adds nothing. The sky is not dark |

Everything else that cannot be evaluated is an error. The
[airglow guide](../nsb_components/airglow/README.md#what-a-result-or-an-error-says)
lists the cases.

This identity is not the geometry model, site profile/maturity, F10.7 source, or
repository-wide `MODEL_VERSION`. Implementation/data provenance remains pinned
separately by the Airglow asset schema/checksum and provenance fields. This
separation allows later supported scientific models to coexist without changing
the configuration or result-metadata shape.

## Airglow F10.7 solar activity

Airglow component metadata may include a structured `solar_activity` field with
`value_sfu`, `kind` (`observed|forecast|climatology|explicit`), provider,
product, requested date, observation/forecast timestamps, dataset/snapshot
checksum identity, and resolution step. Forecast and climatology values are
never labelled as observations. A measured F10.7 does not promote Airglow to
site-calibrated status; see
[F10.7 resolver](../nsb_components/airglow/f107-resolver.md).

### Experimental Oxygen F10.7 domain diagnostic

When the resolved Airglow model is experimental PALACE Oxygen
(`paranal-palace-oxygen-v1`) and an F10.7 value was applied for the evaluation,
metadata may also include `oxygen_f107_domain`. Continuum-only Airglow omits it.
Descriptors from `describe_components` omit it when no F10.7 was resolved.

The Rust diagnostic stores only `applied_sfu`, `training_range_low_sfu` and
`training_range_high_sfu`. `numerical_range()` derives `below-training-interval`,
`within-training-interval` or `above-training-interval`; both endpoints are
inclusive. Bounds come from the evaluator's already-loaded continuum asset,
without reparsing it per evaluation. CLI JSON exposes those three scalars,
`numerical_range` and `limitation`; Python exposes the same five values as
`oxygen_f107_*` properties. Rust exposes the interpretation as
`OxygenF107DomainDiagnostic::LIMITATION`.

**Numerical membership is not scientific validation.** The limitation states
that operational monthly planning inputs, climatology and caller scalars do not
establish actual centred-27-day training-domain membership. Automatic climatology
≈129 sfu is numerically inside `[67, 166]` but supplies no evidence of actual
solar conditions (merged #295 / #308). Even observed monthly means do not match
the centred-27-day training statistic. Explicit scalar provenance is caller-owned;
NSB cannot infer its temporal convention. Forecasts remain planning inputs. The
limitation also states that values outside the interval extrapolate the linear
PALACE fit, which stops at zero where it would be negative.

Use the existing `solar_activity` record (Python: `solar_activity_provenance`)
for source kind, product, cadence, completeness and resolution step. There is no
second source classification or redundant extrapolation/actual-conditions flag.
The diagnostic does not change radiance, maturity (`experimental`), or
site-calibration status; see also [#280](https://github.com/VPRamon/NSB/issues/280).

## Airglow geometry and attenuation

Airglow component metadata includes a structured `airglow_geometry` record.
For `van_rhijn` it identifies the explicit emission height, implementation
version, thin-shell assumptions, provenance, and validated zenith domain. For
`vertical_profile` it additionally records the profile identifier and schema,
canonical SHA-256 checksum, normalization, altitude bounds, wavelength/band
applicability, assumptions/reference state, provenance/reference, licence, and
validated zenith domain.

This record is independent of `atmospheric_model`: the former describes path
length through emitting volume and the latter describes Noll effective
Rayleigh/Mie transmission. It is also independent of the continuum asset and
`solar_activity` record. None of these selections changes an uncalibrated
Airglow component's maturity.

## Starlight data product and propagation

The Starlight product and its atmospheric propagation are also separate.
`StarlightProduct` selects the map, and `StarlightExtinction` selects the
propagation, reported as `starlight_extinction` in the CLI model audit. The
component provenance names the propagation and the atmosphere that were used.
With the default propagation, a production map is reported as
`generic-clear-sky`, because the value at the ground depends on an approximate
model without observational validation.
