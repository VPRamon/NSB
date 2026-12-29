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
grid, and multiple-scattering correction grid. The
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

The implementation includes `JONES_MIE_WEIGHT = 0.05`, an empirical correction
for its simplified scattering path and bundled phase grid. It is not a physical
constant and must be revalidated if changed.

## Scientific boundaries

The documented validation domain is 300–650 nm under clear-sky conditions with
the Moon and target above the horizon and positive separation. Existing
regression-fixture tolerances are capped at 20%; they do not demonstrate
independent SkyCalc agreement or dedicated CTAO aerosol calibration.

## Related documentation

- [Jones 2013 spectral moonlight validation](jones2013-validation.md)
- [NSB multiple-scattering correction v1](multiple-scattering-validation.md)
- [NSB Mie phase-grid reconstruction and validation](mie-phase-validation.md)
- [CTAO site profiles](../../specifications/ctao-site-profiles.md)
- [Validation matrix](../../specifications/validation.md)

The [scattering-column correction](scattering-column-correction.md) documents
the midpoint approximation, physical thin limit, local-pressure convention,
and remaining fixed-atmosphere multiple-scattering limitation.
