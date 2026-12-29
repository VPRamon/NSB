# nsb-instrument

Photon rates that the night-sky background produces in each pixel of a telescope
camera. `nsb` gives the brightness of the sky; this crate adds the instrument.

```text
rate(pixel) = ∫ dΩ A(pixel, direction) ∫ dλ ε(λ) L(λ, direction)
```

| Part | Type | Meaning |
| --- | --- | --- |
| Geometry | `Camera`, `Pixel` | Focal length, pixel positions and shapes, camera rotation |
| Effective area `A` | `Optics` trait, `IdealOptics` | Area of each pixel towards each patch of sky |
| Efficiency `ε` | `Bandpass` | Mirrors, windows, light guides and photodetectors together |
| Result | `CameraSignal` | Incident and detected rate per pixel and per component, in Hz |

Run the synthetic telescope from the repository root:

```bash
cargo run --release -p nsb-instrument --example synthetic_telescope
```

## What it covers

- **Components:** zodiacal light, starlight, airglow and moonlight.
- **Colour of the stars:** the star map has none, so starlight is an error until
  the sky model accepts an assumed colour with
  `NsbModelConfig::with_starlight_spectrum`. With the efficiency of the example,
  light with the colour of a 4500 K or 10000 K blackbody would change the detected
  starlight by −7 % or +5 %. A narrow filter can be wrong by
  [a factor of three](../../docs/nsb_components/starlight/README.md#sub-bands).
- **Bright stars:** the map spreads each star over about 0.46°. Pixels around a
  bright star share light that one or two of them should receive.
- **Sky directions:** every pixel must be completely above the horizon, and the
  field inside the domain of the sky models. The airglow model with oxygen lines,
  which `nsb` selects by default, ends at 60° from the zenith.
- **Wavelengths:** 300–650 nm. A wider bandpass is refused;
  `Bandpass::clipped_to_model` cuts it and reports how much is lost.
- **Optics:** `IdealOptics` has sharp images and no vignetting or shadowing. A
  point-spread function or a ray-traced map can be added through `Optics`.
- **Evidence:** numerical tests only. No real telescope is included and nothing
  has been compared with camera data.

## Conventions

- `x` grows towards larger azimuth and `y` towards the zenith. Positions say
  where a pixel looks, so physical camera coordinates may need a sign change.
- The camera stays upright, as on an altitude-azimuth mount, unless
  `Camera::with_rotation` turns it.
- *Incident* counts the photons within the limits of the bandpass that reach the
  effective area. *Detected* applies the efficiency.

## Resolution

`Sampling` sets the spectral bins (5 nm) and the grid of sky directions (1°).
Efficiency points are always bin edges, and `nsb` integrates the airglow lines
inside each bin. Radiance is interpolated between directions, so the cost
depends on the field of view and not on the number of pixels. Starlight is the
exception: the map is read at every ray of the optics. With 1801 pixels
over 5° an image takes 18 ms on eight cores. The first one of a program takes 0.1 s,
because it also prepares the scattering of starlight in its air.

Measured with a smooth efficiency curve, the default bins are wrong by up to
0.3 % for airglow, because its lines do not fall at the centre of a bin, and by
0.002 % for zodiacal light. With 1 nm bins the airglow error is 0.005 %. The
default grid adds less than 0.03 % over a 4° field, except near the Moon. There
the moonlight is wrong by up to 0.1 % at 6–12° from it, 0.5 % at 4°, 2 % at 3° and
10 % at 2°; use a finer grid for those fields.
