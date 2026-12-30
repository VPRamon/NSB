# Twilight

Status: Current runtime-model guide.
Audience: Users and developers planning or interpreting observations near dusk and dawn.
Scope: Physical source, model, limits, window searches, and what is not validated.

## What it is

After sunset the Sun still lights the upper atmosphere, and the air scatters part of that
light down to the observer. The sky fades by a factor of about 2.5 for each degree that the
Sun goes down. With the Sun at −12° the zenith has some eight times the light of a dark
sky. At −18° twilight is 3 % of it.

Twilight is opt-in. `ComponentMask::DEFAULT`, `ComponentMask::ALL` and `--components all`
do not contain it, so they give the same results as before:

```rust
use nsb::ComponentMask;

let sky = ComponentMask::ALL | ComponentMask::TWILIGHT;
```

```bash
nsb-cli point --components all,twilight ...
```

## How NSB calculates it

The model is empirical: a formula adjusted to measurements of the sky from the ground.
Extinction and multiple scattering are already in it, so no transport is applied.

```text
time + site → altitude and azimuth of the Sun
  → brightness of the zenith for that altitude, per wavelength
  → multiply by the pressure of the site / 743 hPa
  → correct for the airmass and the azimuth of the target
  → integrate 300–650 nm
```

| Part | Value | Source |
|---|---|---|
| Zenith with the Sun at −12° | U, B, V and R brightness at Paranal, minus its dark sky | Patat et al. (2006), Table 1; Patat (2003), Table 4 |
| Fading with the Sun | 22.4, 22.6, 22.3 and 24.4 powers of ten per radian in U, B, V and R | Yoachim et al. (2016), Table 4 |
| Colour of the light | Measured [solar spectrum](../solar-spectrum-validation.md), and its magnitudes | Colina et al. (1996); Bessell et al. (1998), Table A3 |
| Airmass | 10^(0.30 (X − 1)), with X of Young (1994) | Yoachim et al. (2016), Table 1 |
| Azimuth φ from the Sun | 10^(0.32 (X − 1) cos φ) on the side of the Sun, 1 on the other | Yoachim et al. (2016), Table 1 |
| Pressure | Proportional. Paranal and a site at 600 m differ by 0.27 ± 0.03 mag, and 0.28 follows from their pressures | Patat et al. (2006), Sect. 4 |

Between the filters the model interpolates the ratio of the sky to the Sun and the rate of
fading. Below 366 nm and above 641 nm it keeps the values of the last filter.

300–650 nm radiance at Paranal, in photons cm⁻² ns⁻¹ sr⁻¹. A dark sky has about 0.25.

| Altitude of the Sun | Zenith | 30° high, towards the Sun | 30° high, away from it |
|---:|---:|---:|---:|
| −11° | 4.8 | 20 | 9.5 |
| −12° | 1.9 | 7.9 | 3.8 |
| −14° | 0.31 | 1.3 | 0.61 |
| −16° | 0.050 | 0.21 | 0.099 |
| −18° | 0.008 | 0.033 | 0.016 |

## Limits

- **The Sun must be at −11° or lower.** Above that, the law of Yoachim et al. breaks down.
  The evaluation is an error, never a dark sky.
- **The target must be 24° above the horizon or higher**, 2.44 airmasses. The published
  model fails above 2.5.
- Below −20° the same law continues without data. There it adds less than 1 % to the zenith
  of a dark sky.
- There is no ozone in the model, so it has too much light below 350 nm. That part is 9 %
  of the total.
- The aerosol and the ozone of the site do not change the result. Only its pressure does.
- Airglow, the other component that depends on the Sun, exists while the Sun is below −10°.

`relative_uncertainty` is 0.3. At the zenith, the model of Yoachim et al. and their images
differ by 0.26 to 0.29 mag in twilight (Table 3). They give no value for other directions.

## Searching for observing windows

A search with twilight looks only at times when the Sun is at −11° or lower. When it is
higher, the sky is brighter than the zenith at −11°, 4.8 at Paranal. A threshold above that
value is therefore an error, unless you also ask for a Sun at −11° or lower.

`sun_altitude_ceiling` stays an independent condition, −18° unless you change it. With
`None` in Rust and Python, or −11 in the CLI, the brightness of the sky alone decides when
the night starts. Without twilight that same search accepts daylight, because no other
component knows that it is day.

```bash
nsb-cli window --components all,twilight --sun-altitude-max -11 --target-altitude-min 30 ...
```

Hours accepted in 2026 for 40 targets at CTAO-South, more than 30.5° above the horizon:

| Components | Sun | Limit 0.3 | Limit 0.5 |
|---|---|---:|---:|
| `all` | −18° or lower, the default | 10,491 h | 24,675 h |
| `all,twilight` | −18° or lower | 10,452 h | 24,669 h |
| `all,twilight` | any | 10,671 h | 26,003 h |
| `all` | −11° or lower | 11,795 h | 28,010 h |

Twilight opens 2 % and 5 % more hours than the default search. The last row shows the error
of a higher Sun without the component: 10 % and 7 % of those hours have a sky above the
limit.

## What has been checked

- **Against the data of the model.** From −11° to −15° the zenith plus the dark sky stays
  within 0.17 mag of the measured curves of Patat et al. (2006) in the four filters. Their
  own points scatter by 0.12 to 0.29 mag.
- **Against another fit.** The brightness at −12° agrees within 0.13 mag with the one that
  Yoachim et al. (2016) give in units of the dark sky. The model does not use that value.
- **Not checked:** measurements of another site or another author, and the colour between
  the filters. The component is labelled `experimental`.

`crates/nsb/src/components/twilight/tests.rs` contains these comparisons.

## References

- Bessell, M. S., Castelli, F. & Plez, B. 1998, A&A 333, 231.
- Colina, L., Bohlin, R. C. & Castelli, F. 1996, AJ 112, 307.
- Patat, F. 2003, A&A 400, 1183.
- Patat, F., Ugolnikov, O. S. & Postylyakov, O. V. 2006, A&A 455, 385.
- Yoachim, P. et al. 2016, Proc. SPIE 9910, 99101A.
- Young, A. T. 1994, Applied Optics 33, 1108.
