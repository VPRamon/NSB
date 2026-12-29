# Solar spectrum

Zodiacal light and moonlight are scattered sunlight, and NSB calculates both from
the measured spectrum of the Sun. Starlight uses its shape inside the band, because
the star map has no colours.

## Source

| | |
| --- | --- |
| Product | CALSPEC solar reference spectrum, `sun_reference_stis_002.fits` |
| Reference | Colina, Bohlin & Castelli (1996), [AJ 112, 307](https://ui.adsabs.harvard.edu/abs/1996AJ....112..307C/abstract) |
| Measurements | Woods et al. (1996) below 410 nm, Neckel & Labs (1984) from 410 nm |
| Provider | Space Telescope Science Institute, MAST, [doi:10.17909/t9-khb7-4049](https://doi.org/10.17909/t9-khb7-4049) |
| Terms | [CC BY 4.0](https://archive.stsci.edu/hlsp/reference-atlases) |
| SHA-256 | `20133cdf2a402655e3726de6b334bf09d05c9429ebd27ebf5492dc37fc89cfd8` |

The sky models that NSB implements use this same spectrum: Noll et al. (2012) for
zodiacal light, and Jones et al. (2013) for the Moon.

## What NSB ships

`crates/nsb/data/solar_spectrum.dat` has one value per nanometre from 300 to 650 nm.
Each value is the mean of the source over the nanometre around it, so that narrow
absorption lines keep their area. Wavelengths are in vacuum. The source file does not
say for which distance to the Sun it holds. Its agreement with TSIS-1 shows that it
is 1 au.

The file has 351 values and SHA-256
`eb1ee7f316e928bef1532876d240ba5eeb31edcb7bd468ecf91d27fcdd4a4b80`. The irradiance
between 300 and 650 nm is 552.0 W m⁻². At 445, 500 and 551 nm it is 1.919, 1.932 and
1.871 W m⁻² nm⁻¹.

## Comparison with other spectra

TSIS-1 is a more recent and more precise reference (Coddington et al. 2021). NSB does
not ship it because its terms of redistribution are not clear. The last column is the
black body of 5772 K that NSB 0.3 used. Both columns are photons, relative to TSIS-1:

| Band | CALSPEC | 5772 K black body |
| --- | ---: | ---: |
| 300–350 nm | +2.1 % | +30.1 % |
| 350–400 nm | +1.2 % | +31.2 % |
| 400–450 nm | −0.8 % | −6.2 % |
| 450–500 nm | −2.1 % | −13.2 % |
| 500–550 nm | −1.4 % | −6.9 % |
| 550–600 nm | −0.4 % | −7.1 % |
| 600–650 nm | +0.8 % | −4.2 % |
| 300–650 nm | −0.5 % | −2.9 % |

In steps of 10 nm CALSPEC stays within 3.5 % of TSIS-1. The source declares a
systematic error of 4 %.

A second check does not depend on TSIS-1. Leinert et al. (1998), Table 19, give the
zodiacal light at 90° from the Sun both in S10 and in energy units. NSB gives 1 to 4 %
less energy than the table at 300, 400 and 500 nm. NSB 0.3 gave 80 % more at 300 nm.

## Reproduction

These commands work offline, from the original file in
`crates/nsb-data-tools/data/`:

```bash
cargo run --locked -p nsb-data-tools --bin nsb-data -- dataset solar-spectrum update --config crates/nsb-data-tools/config/solar-spectrum.toml
cargo run --locked -p nsb-data-tools --bin nsb-data -- dataset solar-spectrum build --config crates/nsb-data-tools/config/solar-spectrum.toml
cargo run --locked -p nsb-data-tools --bin nsb-data -- dataset solar-spectrum validate --config crates/nsb-data-tools/config/solar-spectrum.toml
cargo run --locked -p nsb-data-tools --bin nsb-data -- dataset solar-spectrum publish --config crates/nsb-data-tools/config/solar-spectrum.toml
```

`update` checks the SHA-256 of the source. `validate` builds the product again and
compares the bytes. `publish` copies the validated file and updates its entry in
`crates/nsb/data/manifest.toml`.

## Limits

- The spectrum does not change with solar activity. The variation is well below the
  errors above at these wavelengths.
- The source has a resolution of 1 nm. Single absorption lines are not resolved.
