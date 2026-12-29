# Jones 2013 spectral moonlight validation

Status: Current validation notes for the default spectral moonlight model.
Audience: Scientific reviewers and maintainers changing moonlight behavior.
Scope: Validated domain, atmospheric assumptions, regression fixtures, and known
accuracy limits.
Non-goals: This document does not claim CTAO site calibration or independent
SkyCalc agreement for every geometry.

The `MoonlightModel::Jones2013Spectral` implementation computes
wavelength-resolved scattered moonlight using the Jones et al. 2013 lunar
reflectance/scattering formulation as provided through Siderust lunar photometry
plus NSB's bundled solar spectrum, Mie phase grid, and multiple-scattering
correction grid. Callers select this scientific model through `NsbModelConfig`
and evaluate it through `NsbEvaluator`; the concrete evaluator type is internal.

## Validated domain

The validation target is the optical planning band used by NSB:

- wavelength range: 300-650 nm;
- Moon above horizon;
- target above horizon;
- positive Moon-target separation;
- topocentric Moon distance greater than zero;
- clear-sky atmospheric conditions supplied by the selected site profile.

Outside that domain the implementation returns zero for non-observable geometry or propagates component errors through the evaluator.

## Atmospheric conditions

The Jones implementation uses the atmospheric properties carried by the selected
site profile: surface pressure, Rayleigh scale height, and Mie/aerosol optical-
depth parameters. Observer altitude remains a property of the query observer
rather than the site profile, so changing observer coordinates does not silently
change `MoonlightModel`.

`SiteProfile::<GenericClearSky>::generic_clear_sky()` supplies a pressure and an
aerosol that follow from the altitude. Application layers define `SiteProfileTag`
markers and call `SiteProfile::<P>::planning(...)`, or read a site-profile file. The
[CTAO presets](../../specifications/ctao-site-profiles.md) are such files, with the
published aerosols of Paranal and La Palma. That page also shows how much the
moonlit sky depends on the aerosol.

Callers select these assumptions with `NsbModelConfig::with_site_profile`.
There is no stable direct Jones constructor, extinction-scale override, or
model-specific atmosphere override in the Moonlight API. Scientific model
identity and site calibration/maturity remain separate concepts.

## Empirical Mie weight

`JONES_MIE_WEIGHT = 0.05` multiplies the aerosol/Mie phase term in the current implementation. It is an empirical calibration factor, not a physical constant. It compensates for the simplified single-scattering path and the bundled Mie grid used by NSB. Any change to that factor must be backed by quantitative reference spectra and should update the validation fixtures.

## Reference fixtures

`crates/nsb/tests/data/jones2013_reference_cases.csv` records the schema expected for external quantitative references:

```text
case_id,reference,phase_angle_deg,moon_target_sep_deg,moon_zenith_deg,source_zenith_deg,moon_distance_km,atmosphere,wavelength_nm,expected_ph_cm2_ns_sr_nm,expected_integrated_300_650,relative_tolerance
```

The CSV remains the schema and scientific-tolerance manifest for those geometry
cases. Its reference `expected_*` columns are not an independent SkyCalc or
Jones-table agreement campaign.

Numeric protection for the current spectral implementation uses regression pins
in `crates/nsb/src/components/moonlight/jones_2013_spectral.rs` for the same
fixture geometries. Those pins detect silent radiance changes in the spectral
model; they intentionally do not reuse the reference LUT expected columns,
which diverge from the present scattering path.

Calibration still requires independently generated spectral densities for
matching geometry and atmospheric profiles.

## Expected accuracy

The current fixture tolerances are capped at 20% to reflect the accuracy expected from the literature-level sky model comparison and the current lack of site-specific aerosol phase-function calibration. Tighter tolerances are appropriate only when the fixture source, units, solar spectrum, atmospheric profile, aerosol model, and integration convention are all pinned.
