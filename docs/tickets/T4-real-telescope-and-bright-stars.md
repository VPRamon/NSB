# T4. Real telescope, single stars and comparison with nsb2

Status: not started. Builds on
[T3](T3-ground-bands-all-components.md), which gives the camera its total
background.

## Goal

Predict the background of a real camera and find out how close it is to `nsb2`
and to measurements.

## Proposal

- **A real telescope.** An LST-like camera with its pixel positions, effective
  area against field angle, and efficiency. Use only public data with a licence
  that allows it, and record source, version and checksum as for other assets.
- **Point-spread function and vignetting.** A second `Optics` implementation that
  returns more rays per pixel. The trait already allows it.
- **Single stars.** The bundled map spreads each star over a pixel of about
  0.46°, several times wider than a camera pixel. In the synthetic telescope
  example, δ¹ and δ² Gruis raise the starlight of about twenty pixels from 53 MHz
  to as much as 2371 MHz, when only one or two pixels should see them. Bright stars need catalogue
  positions and fluxes, and must be removed from the map so that they are not
  counted twice.
- **Comparison with `nsb2`.** Same telescope, place, time and pointing, component
  by component. Agreement between two models is not validation against the sky.

## Done when

- The sum over the pixels does not change when stars move from the map to the
  catalogue, within a stated tolerance.
- The comparison with `nsb2` can be repeated from one script and explains the
  largest differences.
- Any comparison with camera data follows the evidence rules of
  [Scientific validation](../scientific-validation.md).

## Open question

Which telescope data may be redistributed. Without a clear licence the values
must stay outside the repository.
