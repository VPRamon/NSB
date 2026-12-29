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

## Default scientific model

`ZodiacalModel::Leinert1998` is the deterministic default. Its calculation path
is:

```text
UTC time + target direction
  -> target ecliptic latitude and longitude offset from the Sun
  -> S10 brightness from the tables of Levasseur-Regourd & Dumont (1980)
     and Leinert et al. (1998)
  -> multiply by (r / 1 au)^-2.3, with r the distance from the Earth to the Sun
  -> multiply the solar spectrum by it: 1 S10 is 6.61·10⁻¹² of the Sun per steradian
  -> apply Leinert wavelength reddening
  -> apply the selected atmospheric propagation
  -> convert energy radiance to photon radiance
  -> integrate 300–650 nm
```

The lookup interpolates the brightness linearly in absolute ecliptic latitude and
absolute Sun-relative ecliptic longitude, in steps of 5°. It returns every value of
Table 16 of Leinert et al. (1998). [Source tables](source-table-audit.md) gives the
origin of the other steps and says what happens close to the Sun. B/V diagnostics are
central-wavelength S10 proxies at 445 nm and 551 nm. Ground-observer evaluation
returns zero for targets below the horizon.

## Atmospheric propagation

The atmosphere scatters light out of the view and, from the rest of the sky, into
it. `ZodiacalExtinction` offers three treatments:

- **`Noll2012Approx`, the default.** The effective extinction of Noll et al. (2012)
  accounts for both directions. It depends on the brightness, and a faint field can
  gain light. The air and the aerosol are those of the site profile. The fit was made
  for Cerro Paranal, so it is an extrapolation for a site with much more air.
- **`DirectRayleighMie`.** `exp(-τ X)` from
  [`nsb::transport`](../../specifications/atmospheric-transport.md), with the air and
  the aerosol of the site profile and the airmass of Young (1994). The light
  scattered into the view is not added, so the result is too low. Use it when
  another calculation adds that light, or to compare atmospheres.
- **`None`.** No attenuation, for callers that handle propagation outside NSB. It is
  still a ground-observer evaluation: a target below the horizon gives zero.

Direct transmission removes much more light. Fractions of the unattenuated
300–650 nm radiance at 2,635 m with the generic clear-sky profile: median and range
of 3,432 directions per altitude, over the nights of 2026.

| Altitude | `Noll2012Approx` | `DirectRayleighMie` | Direct / Noll |
|---:|---:|---:|---:|
| 85° | 0.95 (0.93–1.00) | 0.87 | 0.91 (0.86–0.93) |
| 60° | 0.95 (0.91–1.02) | 0.85 | 0.89 (0.83–0.93) |
| 45° | 0.94 (0.88–1.02) | 0.82 | 0.87 (0.80–0.94) |
| 31° | 0.93 (0.82–1.03) | 0.77 | 0.82 (0.74–0.94) |
| 20° | 0.90 (0.72–1.05) | 0.68 | 0.76 (0.65–0.95) |
| 10° | 0.81 (0.51–1.11) | 0.51 | 0.63 (0.46–1.01) |

With the default components, direct transmission lowers the total by 2 to 3 % in the
median and by 6 % at most, down to 31° of altitude. For an observer at sea level the
fractions at 85° and 10° are 0.93 and 0.73 with Noll and 0.79 and 0.33 with direct
transmission.

No option includes the absorption by ozone. It would remove about 2 % of the light at
the zenith, 4 % at 31° and 11 % at 10°.

None of these choices is a calibration. Runtime metadata names the treatment that was
applied, the site profile and the origin of its atmosphere. The maturity of the component stays `generic-clear-sky` with any profile.

## Inputs and provenance

The `Leinert1998` model owns its brightness table and uses the bundled
[solar spectrum](../solar-spectrum-validation.md). They are not independently
replaceable through the stable application API.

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
branches, and is linear in `log10(lambda / 500 nm)`.

Tests compare the spectrum with Table 19 of the same paper: the brightness at 90° from
the Sun in the ecliptic. The six printed values in S10, from 300 nm to 1 µm, agree.
In energy units NSB is 1 to 4 % below the table at 300, 400 and 500 nm. The table has
two digits and used an older measurement of the Sun. The unit of brightness is defined
in Sect. 2 of the paper.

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

- Levasseur-Regourd & Dumont (1980), *A&A* 84, 277–279: brightness table in steps of 5°.
- Leinert et al. (1981), *A&A* 103, 177–188: brightness against distance to the Sun.
- Leinert et al. (1998), *A&AS* 127, 1–99: update of the brightness table.
- Noll et al. (2012), *A&A* 543, A92: atmospheric-extinction approximation.
- [Runtime component overview](../../user-guide/components.md)
- [Scientific metadata](../../specifications/scientific-metadata.md)

See the [Noll equation correction](noll-equation-correction.md) for the
500 nm brightness normalization, species optical depths, valid domain, and
why effective propagation can enhance faint fields.
