# Scattered moonlight

Status: Current runtime-model guide.
Audience: Users and developers selecting or interpreting moonlight models.
Scope: Model choices, calculation geometry, atmospheric inputs, and validation limits.

## What it is

Moonlight is solar light reflected by the Moon and then scattered through
Earth's atmosphere into the target line of sight. It depends strongly on lunar
phase, Moon-target separation, the Moon and target zenith distances, lunar
distance, wavelength, and atmospheric aerosol properties.

Jones/KS91 already embed atmospheric scattering in the observable. Do **not**
feed Moonlight radiance through `nsb::transport::TransportModel::Direct` or a
future scattered path without an explicit transport change that removes the component-specific
scattering terms; that would double-count atmosphere. See
[Atmospheric transport](../../specifications/atmospheric-transport.md).

## How NSB calculates it

For both available models, NSB derives the observing geometry internally from
the UTC time, observer location, and ICRS/J2000 target:

```text
time + site + target
  -> lunar phase, topocentric distance, Moon/target zenith distances, separation
  -> reflected lunar source radiance
  -> Rayleigh and aerosol (Mie) atmospheric scattering
  -> 300–650 nm photon radiance and B/V diagnostics
```

`MoonlightModel` is the stable scientific selection contract. Its
`Jones2013Spectral` variant is the deterministic default wavelength-resolved
model used by integrated NSB evaluation. It combines the Jones et al. (2013)
lunar formulation supplied by Siderust with NSB's solar spectrum, Mie phase
grid, and a scattering calculation for the selected atmosphere. The
`KrisciunasSchaefer1991` variant remains a deliberately supported published
analytic V-band reference and comparison model.

Concrete evaluator implementation types are internal. Library callers select a
model through `NsbModelConfig::with_moonlight_model` and evaluate Moonlight
through `NsbEvaluator`; component-specific `compute` and range-search APIs are
not part of the supported contract.

For non-observable geometries, including a Moon or target below the horizon,
the component returns zero.

### Where the Moon is

The Moon goes through the same rotation to the horizon of the observer as every target,
and then the place of the observer is subtracted. The light time and the refraction of
the air are left out. In 144 positions of JPL Horizons at six observatories, the largest
error is 0.0006° from 1990 to 2028. The rotation of the Earth is only predicted after
that, and the error reaches 0.008° in 2033.

NSB does not use the horizontal position of the Moon of Siderust 0.15.1. It subtracts the
place of the observer with the wrong sign of the Earth's rotation, which moves the Moon by
up to 1.8°.

## Atmospheric inputs and site profiles

The two scientific models deliberately treat atmospheric configuration
differently.

Jones uses the selected site profile's surface pressure, Rayleigh scale height,
and Mie/aerosol parameters wavelength by wavelength. Its geometric altitude
remains the actual query observer altitude.

Krisciunas & Schaefer remains the published analytic V-band reference
parameterization validated by the repository regression fixture. It uses the
fixed `k = 0.172 mag/airmass` reference extinction used by that validation;
selecting a different site profile does not rewrite this parameter or change
the K&S numerical result. The selected profile may still be reported alongside
the model in provenance so callers can audit the complete evaluator
configuration without implying that the profile calibrates the K&S reference.

Named CTAO profiles remain planning assumptions rather than site-calibrated
aerosol models. Site-profile selection and `MoonlightModel` scientific identity
are independent configuration concepts.

## Scattering in the spectral model

At each of ten wavelengths between 300 and 650 nm, NSB integrates the light
scattered once along the path through the atmosphere. The pressure sets the
molecular column. The aerosol column follows the profile's optical depth and
Ångström exponent. The aerosol scale height is 1.2 km and its single-scattering
albedo is 0.97 (Jones et al. 2013, section 2.4.1). The [Mie grid](mie-phase-validation.md)
describes the angular distribution. The former empirical weight of 0.05 is gone.

For subsequent scattering NSB doubles and adds layers with boundaries at
0, 0.9, 2.5 and 6 km above the observer, with the last layer extending to
infinity. The ground is black. NSB interpolates a table for the selected air
column in the directions of the Moon and the observer's line of sight.
The directional air masses follow Young (1994). This replaces the fixed
multiple-scattering multiplier. A change of site can now change both the
first and higher orders of scattering.

## Comparison with measured skies

**The default moonlight model gives a moonlit sky that is too faint.** On 2 January 2027
NSB was compared with published UBV and uvby photometry of Sutherland
([Winkler 2022](https://doi.org/10.1093/mnras/stac1387)) and FORS1 spectra of Paranal
([Patat 2008](https://doi.org/10.1051/0004-6361:20079279)): 531 values of 19 nights with the
Moon at least half lit and at least 20° high. The selection and the measures were fixed
before any brightness was compared with a model.

| Filter or band | Median error of the total brightness |
| --- | ---: |
| U, u | -20 %, -21 % |
| B, v, b | -30 %, -33 %, -33 % |
| V, y | -30 %, -37 % |
| 365–440, 450–550, 560–650 nm | -33 %, -39 %, -31 % |

- The measured moonlight is 1.3 to 2.2 times the predicted one. The ratio grows with
  wavelength.
- The error is larger close to the Moon and with a high Moon. In V it is -43 % within 30°
  of the Moon and -22 % beyond 60°.
- The values are for the generic atmosphere. With the published atmosphere of each site the
  median error is between -18 % and -37 %.
- The difference between measurement and prediction is counted as moonlight, although the
  other components have errors too. The aerosol of each night is unknown. Only these two
  sites were compared, and only the default model.

A limit on the sky brightness under moonlight therefore accepts times that these data would
reject. No correction factor is applied.

## Numerical validation

Run `cargo test --locked -p nsb --lib components::moonlight::`. To reproduce the
reference with NumPy and PythonicDISORT 2.0.4, run
`python scripts/generate-moonlight-scattering-reference.py > reference.json`
from the repository root and compare the result with
`crates/nsb/tests/data/moonlight-scattering-reference.json`.

The reference solves 56 plane-parallel layers by discrete ordinates. It shares
the Mie grid and uses a separate integration of the first scattering order.
At 305, 385, 475 and 640 nm the flat-atmosphere solver must agree within
0.2%. With a black ground, the spectral model integrated over 1 nm and divided
by lunar irradiance must agree within 0.6%. These are numerical tolerances for
the sampled directions up to 60° from zenith. They do not bound errors near
the horizon or validate the lunar irradiance against observations.

The model assumes clear air and omits ozone absorption and polarization.
Treat the [CTAO profiles](../../specifications/ctao-site-profiles.md) as
planning presets. Independent measurements are still needed to quantify
site-specific errors. See the [validation matrix](../../specifications/validation.md).
