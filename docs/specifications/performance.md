# Performance contract

Status: Current correctness and performance evidence for long-horizon threshold
searches. Timings are reference measurements, not portable pass/fail thresholds.

`NsbEvaluator` owns immutable parsed component data. Planning owns
`SiteWindowContext`, the target-independent reuse boundary for workloads with
one evaluator, site, UTC window, component mask, and Sun filter. Target,
target-altitude floor, radiance threshold, and sample step may vary. The context
validates its owner and invariant fields before every reuse.

A `Sky` is the same idea for one instant: it owns the orientation of the observer, the Sun,
the Moon, the solar activity and the air, and answers for any direction. It repeats
`NsbEvaluator::evaluate` exactly. On the reference machine, one takes 0.32 ms. A direction
then takes 5 µs for the radiance alone, 8 µs with its components and their metadata, or
13 µs for a sub-band, instead of 0.34 ms for each separate evaluation.

## Correctness contract

Normal Rust/Python threshold methods and CLI `window` use physics-partitioned,
step-free adaptive discovery. Checked Chebyshev fits guide exact integrated NSB
probes, extrema searches and crossing refinement. Crossing brackets are at most
0.1 seconds and export their accepted sides. Inclusive bands share the search
for both thresholds. Numerical ambiguity or exhaustion returns an error without
a partial schedule.

This is an empirical model-resolution contract, not continuous-time proof.
Strict certified methods use the same engine but accept only sound interval
enclosures; active dynamic models remain unsupported by that stronger contract.
See the [adaptive search contract](adaptive-search.md) and
[scientific validation](adaptive-validation.md). The 2026-10-13
three-way timing study and 204-scenario engineering audit are
[archived at a fixed commit](https://github.com/VPRamon/NSB/blob/421cf9db5ab08ffe158120193fa8af40f2ea642b/docs/specifications/adaptive-performance.md);
they describe their historical binaries and dependency graph, not the
performance of every future release.

## Performance-neutral implementation rules

- Bundled and external production Starlight maps use the same canonical
  admission checks: sidecar validation, checksum/header verification, HEALPix
  geometry validation, finite value/uncertainty validation, flux conservation,
  and map diagnostics.
- Resolved F10.7 values may be cached by stable UTC date; issue/retrieval
  transition dates bypass unsafe reuse.
- A `SiteWindowContext` may be reused across targets and thresholds when its
  invariant fields match. Its polynomials of the Sun, the Moon and the observer must
  repeat the series within the rounding of the series.
- One evaluation finds the direction of its target once. Every component receives that
  direction, and what depends only on the place is prepared before a search.
- Zodiacal light, airglow and moonlight are summed at the same 351 wavelengths, one
  per nanometre, without allocations. See below what is computed once.
- The search for rises and sets steps over the time in which an altitude cannot change
  its sign. A faster search must keep that guarantee.
- Adaptive fits require authoritative validation and cannot substitute for interval
  certificates.

## Sums over wavelength

A sum takes about 2 µs. The optical depths and powers of 351 wavelengths took more than
ten, so what does not change between evaluations is computed once:

| Computed once | What | Used by |
| --- | --- | --- |
| Per process | Photons of the Sun at each wavelength | Zodiacal light, moonlight |
| Per process | Logarithms of the reddening; atmosphere of the Noll et al. (2012) fits | Zodiacal light |
| Per process | Light of the full Moon; scattering tables at each wavelength | Moonlight |
| Per evaluator | The three PALACE templates | Airglow |
| Per atmosphere | Vertical optical depths of the air and of the aerosol | All three |

What depends on the direction, the time or the solar activity is computed for every
evaluation: the length of the path through the air, the brightness and the colour of
the zodiacal light, the weights of the templates, the phase and the distance of the
Moon. The atmosphere belongs to the site profile and to the altitude of the observer, so
another site gets other depths. The process keeps those of the last 16 atmospheres.

A calibration of the airglow only changes a factor and its uncertainty. Its benchmark is
separate (`airglow_calibration`).

## General benchmark commands

```bash
cargo bench -p nsb --bench threshold_window
cargo bench -p nsb --bench threshold_window -- sky
cargo bench -p nsb --bench airglow_geometry
cargo bench -p nsb --bench airglow_calibration
cargo bench -p nsb --bench multiple_scattering
cargo bench -p nsb-instrument --bench camera
```

Normal CI compiles and smoke-runs benchmark binaries through
`cargo test --workspace --all-targets --locked`; the full adaptive acceptance
matrix is an explicit release run. Do not use historical scanner/adaptive timing results as current
performance assertions or automated pass/fail budgets. Record fresh
measurements for performance-sensitive changes, with the toolchain,
workload, dependency graph and hardware stated explicitly.

## Instruction counts

A time depends on the machine and on what else it is doing, so continuous integration does
not compare times. It counts the instructions of six typical calls, which are the same in
every run, and compares them with the reviewed counts in
`crates/nsb/benches/instructions.json`:

| Call | What it does |
| --- | --- |
| `load` | Creates the first evaluator of a program |
| `first-evaluation` | Evaluates one direction in moonlight, with the tables of the air of the site |
| `evaluation` | Evaluates it again |
| `map` | Gives the radiance in 1,000 directions of one sky |
| `bands` | Gives the radiance between 400 and 450 nm in the same directions |
| `search` | Finds the periods of one target in one month |

```bash
python3 scripts/count-instructions.py            # needs Valgrind and Rust 1.89.0
python3 scripts/count-instructions.py --update   # writes the new counts
```

The check fails when a count is more than 10 % above or below the reviewed one, so the
review of a change shows what it costs. The version of Rust is fixed because another one
changes the counts by up to 30 %. The check also uses the baseline C library: the amd64v3
library of the Ubuntu 26.04 runner changes `map` by more than 10 %, because much of that
call is the exponential of the mathematical library. Fewer instructions do not always take
less time. For a change that is meant to be faster, measure times too.
