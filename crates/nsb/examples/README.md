# Rust examples

The examples run without a network, with the data in the repository:

```bash
cargo run --locked -p nsb --example point_query
```

CI runs those of the first table after every change and compiles the rest.

## Common questions

| Question | Example |
| --- | --- |
| How bright is the sky in one direction? | [`point_query`](point_query.rs) |
| When is it dark enough to observe a target? | [`threshold_window`](threshold_window.rs) |
| Which part of the sky is the darkest? | [`sky_map`](sky_map.rs) |
| How much does each source of light add? | [`select_components`](select_components.rs) |
| How do I describe my own observatory? | [`custom_observatory`](custom_observatory.rs) |
| Which models and data are behind a number? | [`inspect_diagnostics`](inspect_diagnostics.rs) |

They use the [recommended API](../../../docs/developer-guide/public-api.md#recommended-application-path)
and the default models:

- `ComponentMask::DEFAULT` adds every source of light of a night after the end of
  twilight. `ComponentMask::TWILIGHT` is added by name. If a selected source has no
  value for a query, the result is an error and not a smaller sum. Their maturity
  differs: `NsbEvaluator::describe_components` gives it without evaluating them.
- The default airglow model is experimental and has no value below 30° of altitude.
  `AirglowModel::ParanalPalaceV1`, without oxygen lines, reaches the horizon. Name
  the model that you chose next to the result.
- The position, the atmosphere and the airglow calibration of a site are three
  separate choices. The airglow models come from Paranal, and coordinates do not
  calibrate them for another site.

## Advanced settings

| Task | Example |
| --- | --- |
| Change the height of the layer that emits the airglow | [`airglow_geometry`](airglow_geometry.rs) |
| Fit the airglow continuum to measurements of a site | [`airglow_calibration`](airglow_calibration.rs), with its [guide](../../../docs/user-guide/airglow-calibration.md) |
| Carry starlight to the ground, wavelength by wavelength | [`spectral_starlight_evaluator`](spectral_starlight_evaluator.rs), [`starlight_transport`](starlight_transport.rs) |
| Scatter light once, or many times, in the atmosphere | [`single_scattering`](single_scattering.rs), [`multiple_scattering`](multiple_scattering.rs) |

Their input data are invented. The scattering solvers are references for research and
take no part in the default predictions.

## For maintainers

`starlight_multiple_scattering` compares the solvers on the full spectral map of Gaia,
which is not in the repository. Its commands are in
[`gaia-xp-factorized.md`](../../../docs/validation/gaia-xp-factorized.md). Timings are
in [`benches`](../benches).
