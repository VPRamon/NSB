# Zodiacal light

Status: Current runtime-model guide.
Audience: Users and developers interpreting zodiacal-light outputs.
Scope: Scientific source model, atmospheric propagation, provenance, and model limits.

## Public configuration

Normal applications configure Zodiacal light through `NsbModelConfig` and
evaluate it through `NsbEvaluator`. The first-release scientific selector is:

```rust
use nsb::{NsbModelConfig, ZodiacalExtinction, ZodiacalModel};

let config = NsbModelConfig::default()
    .with_zodiacal_model(ZodiacalModel::Leinert1998)
    .with_zodiacal_extinction(ZodiacalExtinction::Noll2012Approx);

assert_eq!(config.zodiacal_model().as_str(), "leinert-1998");
assert_eq!(
    config.zodiacal_extinction().as_str(),
    "noll-2012-approximation"
);
```

`ZodiacalModel` identifies the celestial scientific source model.
`ZodiacalExtinction` is an independent atmospheric-propagation choice. Changing
propagation does not change the selected source model.

The reusable `nsb::transport` layer is the long-term home for celestial
direct transmission. Zodiacal runtime evaluation still uses
`ZodiacalExtinction` in this release; see
[Atmospheric transport](../../specifications/atmospheric-transport.md).

## Default scientific model

`ZodiacalModel::Leinert1998` is the deterministic default. Its calculation path
is:

```text
UTC time + target direction
  -> target ecliptic latitude and longitude offset from the Sun
  -> Leinert et al. (1998) S10 brightness lookup
  -> multiply by (r / 1 au)^-2.3, with r the distance from the Earth to the Sun
  -> scale the bundled solar reference spectrum at 500 nm
  -> apply Leinert wavelength reddening
  -> apply the selected atmospheric propagation
  -> convert energy radiance to photon radiance
  -> integrate 300–650 nm
```

The Leinert lookup interpolates the brightness table in absolute ecliptic
latitude and absolute Sun-relative ecliptic longitude. B/V diagnostics are
central-wavelength S10 proxies at 445 nm and 551 nm. Ground-observer evaluation
returns zero for targets below the horizon.

## Atmospheric propagation

The default is `ZodiacalExtinction::Noll2012Approx`, the repository's existing
Noll et al. (2012)-style Rayleigh/Mie attenuation approximation.
`ZodiacalExtinction::None` applies no atmospheric attenuation. The latter is
useful when a caller intentionally wants the unattenuated contribution or
handles propagation outside NSB. It remains a ground-observer evaluation:
horizon visibility is still enforced, so `None` is not an exoatmospheric mode.

The Noll approximation is generic rather than site-calibrated. Selecting it
must not be interpreted as evidence for a local aerosol profile. Runtime
metadata records whether Noll attenuation or no attenuation was actually used.

## Inputs and provenance

The first-release `Leinert1998` model owns its bundled Leinert brightness
table and bundled solar reference spectrum as implementation/provenance inputs.
They are not independently replaceable through the stable application API.


A future custom grid, custom solar spectrum, alternative scientific model, or
site-calibrated extinction path should first define validation, admission, and
provenance semantics rather than re-exposing raw implementation dependencies.

## Scientific boundaries

The default model is an empirical directional brightness model, not a
site-calibrated all-sky measurement. Its atmospheric correction is an explicit
approximation. Results should be interpreted together with their returned
maturity and provenance metadata.

The wavelength colour correction follows Leinert et al. (1998), Eq. (22):
it is normalized at 500 nm, uses the published 220–500 nm and 500–2500 nm
branches, and is linear in `log10(lambda / 500 nm)`. The release-band
reconstruction is independently checked against the 400/500 nm spectral ratio
from Leinert Table 19. Because NSB uses its bundled 5772 K analytic Planck solar reference
(`nsb-planck-solar-reference`, NSB analytic solar reference v1), rather than
the historical solar spectrum behind that compilation,
the Table 19 check is a tolerance validation rather than an exact regression.

The table holds for an observer at 1 au from the Sun and in the symmetry plane of
the dust (Leinert et al. 1998, Eq. 14). The Earth moves in both respects.

- **Distance to the Sun: applied.** The brightness follows `(r / 1 au)^-2.3`. The
  Helios probes measured the exponent, −2.3 ± 0.05, between 0.3 and 1 au and from 16°
  to 160° from the Sun (Leinert et al. 1981). `r` comes from the VSOP87 ephemeris of
  Siderust. The factor goes from 0.963 in early July to 1.040 in early January, and
  the uncertainty of the exponent changes it by less than 0.1 %. It applies before the
  atmosphere, because the Noll extinction depends on the brightness.
- **Symmetry plane: not applied.** The plane of the dust is inclined to the ecliptic.
  The brightness near the ecliptic poles changes by about ±10 % during the year, and
  the effect fades towards the ecliptic (Leinert et al. 1998, Sect. 8.7). The model is
  therefore a planning model, not a complete seasonal prediction.

## References and related documentation

- Leinert et al. (1981), *A&A* 103, 177–188: brightness against distance to the Sun.
- Leinert et al. (1998), *A&AS* 127, 1–99: empirical zodiacal-light table.
- Noll et al. (2012), *A&A* 543, A92: atmospheric-extinction approximation.
- [Runtime component overview](../../user-guide/components.md)
- [Scientific metadata](../../specifications/scientific-metadata.md)

See the [Noll equation correction](noll-equation-correction.md) for the
500 nm brightness normalization, species optical depths, valid domain, and
why effective propagation can enhance faint fields.
