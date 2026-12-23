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

- **Components:** zodiacal light and airglow only. `nsb` has no ground spectrum
  for starlight or for a Moon above the horizon. Selecting them is an error,
  never a silent zero, so the result is **not** the total background.
- **Sky directions:** the whole field must be above the horizon and inside the
  domain of the sky models. The airglow model with oxygen lines, which `nsb`
  selects by default, ends at 60° from the zenith.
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
depends on the field of view and not on the number of pixels.

Measured with a smooth efficiency curve, the default bins are wrong by up to
0.3 % for airglow, because its lines do not fall at the centre of a bin, and by
0.002 % for zodiacal light. With 1 nm bins the airglow error is 0.005 %. The
default grid adds less than 0.02 % over a 4° field.
