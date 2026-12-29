# Site scattering and search measurements, 29 December 2026

These comparisons use the integrated model at `a15cc53`. They measure changes
in predictions and execution cost. They provide no new observational calibration.

## Scattered moonlight

Compare the Jones spectral component against `a756a0b`, which already has the
new site aerosols but still uses the fixed correction table. Use the bundled
CTAO North and CTAO South coordinates and their respective planning profiles.
At 03:00 UTC on each day of September 2023, evaluate horizontal pointings
at 35°, 55° and 75° altitude with azimuths every 45° starting at 0°.
The observable is lunar photon radiance integrated from 300 to 650 nm.

| Site | Nonzero pairs out of 720 | Mean change per nonzero pair | Range | Change in summed radiance |
| --- | ---: | ---: | ---: | ---: |
| North | 360 | +9.77% | −33.64% to +38.02% | +16.85% |
| South | 336 | +11.01% | −27.68% to +36.37% | +16.53% |

Both revisions returned zero in exactly the same cases. The summed comparison
weights brighter pointings more heavily. This sampling does not represent the
distribution of any observatory's exposures. See the [independent numerical
comparison](../nsb_components/moonlight/README.md#numerical-validation).

## Cost of preparing an atmosphere

Run `python3 scripts/count-instructions.py` with Rust 1.89.0 and Valgrind 3.27.1.
The same workload at `a756a0b` and `a15cc53` produced these Callgrind counts.

| Call | Before | After |
| --- | ---: | ---: |
| First evaluation with Moon above horizon | 735,379,478 | 851,232,844 |
| Repeated evaluation | 6,148,144 | 5,931,482 |
| Radiance in 1,000 directions of a prepared sky | 116,614,965 | 87,245,754 |
| One month of planning | 1,207,165,736 | 1,175,371,388 |

The first moonlit evaluation now constructs a table for the site's atmosphere.
Repeated directions reuse that calculation. The first evaluation and map are
the two reviewed baselines that changed by more than 10%. The CI tolerance
stays at 10%.

## Weekly search versus main

Compare `7da551e` and `a15cc53` with each revision's locked dependencies,
default features and default model. Use Rust 1.101.0 in release mode on an
Intel Core Ultra 5 325, pinned to one logical CPU with one Rayon thread.
Warm the evaluator first. Run two series of seven samples for each revision.
Times below are medians with the observed range in parentheses.

| Workload | Main | Integrated |
| --- | ---: | ---: |
| Point, µs per direction over 200 queries | 633 (630–726) | 358 (357–361) |
| Seven days, ms per search | 257.8 (256.1–290.6) | 16.22 (16.17–16.33) |

Use El Paranal and the mean J2000 target (266.41683°, −29.00781°).
The point is at 2023-09-04 01:48 UTC. For the search, run the
[weekly example](../../crates/nsb/examples/threshold_window.rs) from June 15
to June 22, 2026 at 12:00 UTC with a 30° altitude floor, −18° solar ceiling
and limit of 0.4 photons cm⁻² ns⁻¹ sr⁻¹. Both searches found seven intervals.
All seven grew, from 89,290.61 to 91,989.33 seconds in total. The largest
start shift was 402.82 seconds earlier and the largest end shift was 563.07
seconds later. This includes changes in the physics and cannot isolate the
effect of the search algorithm.

For a check against the same physics, run
`cargo test --release --locked -p nsb --lib physical_boundary_accuracy_reference -- --ignored --nocapture`.
Over 64 cases (two sites, two lunar models and 16 masks), both the integrated
search and the 30-second reference returned 407 intervals. All reference
boundaries were paired. The largest paired error was 0.09375 seconds.
A sampled reference can miss excursions between its probes.
