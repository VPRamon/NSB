# Restricted component-band radiance

`NsbEvaluator::integrate_band(query, lower_nm, upper_nm)` integrates a top-hat
sub-band wholly within 300–650 nm, returning photons cm^-2 ns^-1 sr^-1. Rust
bounds and results are typed quantities; Python accepts bounds in nm and returns
a scalar in those documented units. Existing point/planning APIs are unchanged.

For Zodiacal light and Airglow this method integrates the existing samples using
the same geometry, solar activity, climatology, atmospheric propagation, scale
and piecewise-linear interpolation as the original evaluator. It introduces no
new physical asset, emission line, fitted factor or calibrated photometric system.
The full band reproduces the current integrated evaluation for supported components.
Sub-band boundaries interpolate the already sampled radiance, never extrapolate.

Moonlight integrates the spectrum behind the Jones et al. (2013) total. The
Krisciunas and Schaefer (1991) model describes the V band only, so it fails unless
the Moon gives no light.

Integrated Starlight maps hold one 300–650 nm value per pixel, without colour.
Requests fail unless the caller accepts an assumed spectrum with
`NsbModelConfig::with_starlight_spectrum(StarlightSpectrum::SolarShape)`. Its error
is small over the full band and large in a narrow one; see
[Sub-bands](../nsb_components/starlight/README.md#sub-bands). Spectral maps always
fail here and keep their own evaluator. Bounds, geometry and component support are
validated before use.

The sub-bands of any partition of 300–650 nm add up to the value of `evaluate` for
every component, to rounding. Direct Starlight below about 10° of altitude is the
exception, where the difference can reach one millionth of the map value.

Missing emission lines, the assumed Starlight spectrum and the Paranal-derived continuum's
transfer to other sites remain limitations in prediction accuracy. They do not
change the meaning or units of a valid restricted-band prediction. Observations
must be independently calibrated to the same ground-level photon radiance and
wavelength interval before residuals can be interpreted. No Johnson/FORS/AB/Vega
photometric equivalence is implied by a top-hat band.

## Component-separated restricted observables

`NsbEvaluator::integrate_band_components(query, lower, upper)` returns a typed
`RestrictedBandResult`: bounds in nanometres, summed photon radiance and named
`RestrictedBandComponent` contributions with descriptor provenance and explicit
unknown statistical/systematic band uncertainties. Python exposes the same
records with `lower_nm`, `upper_nm`, `integrated_photons_cm2_ns_sr`, and
`components`. This avoids reusing the 300–650 nm `NsbResult` or its B/V proxies
for a different physical observable. It supports ablations without fitting any
component to observations. All requested components must pass existing gates;
an unsupported component never produces a partial successful result.

Propagation follows existing component configuration; selecting
`ZodiacalExtinction::None` still selects TOA zodiacal light. The API performs no
additional atmospheric propagation or instrument convolution. These integrals
must not be treated as new unattenuated sources. Descriptor metadata retains
model/site maturity, and Airglow adds the resolved F10.7 provenance and the outcome of
the evaluation; full-band uncertainty records are not relabelled as sub-band records.
No Airglow lines, DGL, calibrated response, or new model maturity are implied.

Both restricted APIs share one internal evaluation pass. A private exhaustive
contribution enum carries the Zodiacal, Starlight, Airglow and Moon results; public
names are presentation only. Each is integrated once, and F10.7 is resolved once
when Airglow is selected. The scalar path has no component-vector
or metadata construction. The structured path allocates only its result vector
and constructs metadata from the same physical values and resolved solar record.
Contributions are added in the component order of `evaluate`.

Airglow's restricted metadata includes the applied F10.7 record and the outcome in
both the typed fields and the provenance text. The outcome depends on the instant and
the direction, not on the band, and says why a zero is zero.
No aggregate uncertainty fields are added: component band uncertainties and their
cross-component covariance are unavailable, so extra aggregate fields would only
duplicate an unknown rather than express a scientifically usable total budget.
