# Adaptive NSB search contract

Normal Rust, Python and CLI threshold searches use one adaptive engine. It
supports every component mask with both Jones spectral and K&S lunar
models. In the current production build, `DEFAULT`/`ALL` includes the four
components (bits 15) because an approved Starlight map is bundled. A build
without an admitted bundled map retains the three-component default (bits 13);
explicit Starlight selection requires an admitted or experimental map.
Model formulas, spectral integration and atmospheric treatment retain their
scientific meaning.

## Responsibility boundaries

| Module | Responsibility |
| --- | --- |
| Scientific components | Authoritative geometry, radiance, spectra and atmosphere |
| `ephemeris` | Polynomials of the Sun, the Moon and the horizon of the observer over the window; when they rise and set |
| `prepare` | Query/context validation, model preparation and eligibility |
| `filters` | Physical regime and calendar partitions |
| `discovery` / `bounds` | Empirical numerical discovery / admitted strict enclosures |
| `intervals` | Split-time ordering, coalescing and inward native UTC conversion |
| Python results / CLI time adapter | Output representability and error mapping |

The numerical engine receives radiance and bounds callbacks; it does not select
models or implement ephemerides. Language limits belong to adapters, not native
Rust interval semantics.

## Upstream quantities and geometry

The lockfile resolves Siderust 0.15.1, Tempoch/core 0.11.1, Qtty/core 0.8.6 and
Affn 0.12.1. NSB consumes quantity/coordinate types through Siderust re-exports,
without adding another Qtty or Affn dependency. Wavelength densities and integrated
photon radiance have distinct types; Optica integration supplies the wavelength
factor. Scalars remain at interpolation, transcendental and empirical-calibration
boundaries with explicit units. SFU, S10 and nanolambert conventions are domain
calibrations; they must not be treated as generic SI conversions.

Rust queries accept [`TargetDirection`](../../crates/nsb/src/evaluator/target.rs):
fixed equatorial (`Direction<EquatorialMeanJ2000>`) or fixed geometric horizontal
Alt/Az. Python and CLI equatorial inputs are ICRS and transform into that native
type; horizontal inputs keep Alt/Az and resolve per sample time. The search for the
rises and sets of a target reads the direction that every evaluation reads, so a cut at
the horizon lies within the 1 ms inset of the jump that it marks. For horizontal
Starlight, adaptive discovery
inserts sampled HEALPix pixel-transition partitions before fitting smooth
interiors. Only eligible intervals are probed, and empty eligibility skips
partition discovery. The grid is streamed with constant sample memory and
bounded output (5,000,000 probes and 100,000 cuts per discovery call); the
search's separate 25,000 physical-window limit still applies.

HEALPix discovery probes at most 1/64 of a mean pixel transit apart, using
58.6/NSIDE degrees and 360.985612 degrees/day as its resolution scales (about
1.71 s at NSIDE=128). Mean width is not a minimum chord length: grazing visits
near vertices may be arbitrarily short. Midpoints are probed even when endpoint
pixels agree, and both halves of detected changes are recursively refined to
0.1 ms. Cuts within that resolution coalesce to avoid fitting artificial
sub-resolution intervals; the 1 ms open-interior inset covers their uncertainty.
Excursions wholly between discovery probes can still be missed. This
remains an empirical partition, not a geometric completeness guarantee.

Fixed Zodiacal targets keep their ecliptic latitude, so their first cuts are solar
longitudes: the 5-degree grid and elongations of 30/90 degrees. The Noll brightness
switches need times instead, because the brightness also depends on the distance to
the Sun. Between two cuts the brightness is linear in longitude and that distance
changes it by less than 0.07 % per day, so discovery probes are half a day apart. The
Rayleigh branches of the published fit differ by 0.00228 at their switch. The zodiacal
radiance jumps there by far more than the fit tolerance below, so an uncut switch
takes hundreds of evaluations to locate.

Moving Zodiacal targets use signed ecliptic latitude and wrapped relative
longitude to preserve the absolute-latitude and folded-longitude cusps, and have a
cut at every line of the 5-degree grid. Additional cuts
track true elongation at 30/90 degrees and the Noll brightness switches at
log10(I500 / (1e-8 W m^-2 sr^-1 um^-1)) = 2.244/2.255. Wavelength branches are
fixed during a query and introduce no temporal edges. Discovery probes are
15 s apart, with the same recursive refinement and empirical limitation for
unwitnessed return excursions. Solar longitude comes from the polynomials of the window.

Default Starlight follows the altitude of the target through the atmosphere, so
an equatorial target reads the map once (`PreparedStarlight::Propagated`) and
gets horizon cuts, like the other components.

Certified search refuses a constant-Starlight whole-interval certificate
for propagated Starlight and for horizontal targets
(`PreparedStarlight::Dynamic`); only equatorial Starlight with
`StarlightExtinction::None` retains that enclosure. Zodiacal geometry rotates targets into mean
J2000 ecliptic axes shared by solar longitude. Lunar positions start
geocentric/ecliptic. The rotation of the observer takes them to the horizon, and the
place of the observer is then subtracted. Moon/source separation uses Affn
direction geometry at the same observer; lunar distance is topocentric, while the
published phase triangle is geocentric. No tag-only center or frame substitution
is used.

Siderust's public phase API recomputes the ephemeris and cannot consume the Moon
position already used for horizontal geometry. The small position-based phase
kernel therefore remains: Vincenty elongation, Sun–Moon–Earth cosine triangle,
eastward elongation, and waxing on `(0, pi)`, following pinned upstream equations.
Qtty supplies the AU scale while preserving division order. An hourly full
lunation checks all phase fields against the authoritative upstream API, including
near-new/full Moon and both waxing conventions.

The Moon and the Sun go through the same rotation as a target. JPL Horizons gives where
they are for an observer without air. In 144 positions of each at six observatories, the
Moon is at most 0.0006° away from 1990 to 2028. The rotation of the Earth has no
measurement after that, and the prediction moves the Moon by up to 0.008° in 2033. The
Sun is up to 0.0061° away, because its aberration (0.0057°) is left out.

## Discovery

1. Prepare site-wide Sun/night/Moon visibility and solar activity once in a
   `SiteWindowContext`. Intersect Sun and target eligibility. Partition at
   physical horizons, PALACE night/hour/month transitions, UTC dates, F10.7
   transitions, and Zodiacal table/folding/reddening branches.
2. Fit smooth open interiors, with a 1 ms inset at regime edges. Evaluate all
   nine degree-eight Lobatto nodes. Fit degree four to the five alternating
   nodes; validate against all four interlaced nodes and two independent
   interior nodes. This minimum effort prevents the known opposite-aliasing
   regression. Physical intervals longer than six hours subdivide first.
3. When normalized residual exceeds `1e-5`, upgrade to degree eight and check
   four additional independent nodes. Subdivide if that fit remains unresolved.
   Normalization uses the largest observed absolute radiance and threshold,
   including the lower band threshold, with a `1e-12` floor. A piece of 0.1 s that still
   does not fit has a jump that no cut marked, such as a short visit to another cell of a
   map. It counts if the radiance is accepted wherever it is known.
4. Evaluate polynomial roots and derivative roots with the authoritative model.
   Near-threshold extrema use local exact golden-section searches to 0.1 ms.
   Indistinguishable extrema fail explicitly. Retain every interpolation,
   validation and candidate probe when constructing sign brackets.
5. Refine crossings with safeguarded Illinois/secant steps and periodic
   bisection until the authoritative bracket is at most 0.1 s. Export its
   accepted side, which stays inside the threshold by at least 1e-9 of it, more than
   the difference between a search and a point evaluation. A period that ends at a cut,
   where the radiance jumps, keeps 1 ms away from it. Inclusive minimum/maximum
   bands share the fit and exact cache; both final endpoints must satisfy both
   thresholds.
6. Preserve split coordinates through physical partitions. Native UTC, Python
   microseconds and CLI milliseconds project boundaries inward. An output
   boundary that cannot be represented within the contract returns an error.

## Polynomials of the Sun, the Moon and the observer

The series of Siderust for the Earth and the Moon (VSOP87 and ELP2000) take longer than
the rest of an evaluation, and every target needs the same positions. A context
evaluates each series once, at the nodes of Chebyshev polynomials with 12 terms, and
the search reads the polynomials. One polynomial covers 8 days of the Earth or 4 days
of the Moon. The Moon has them only when moonlight is selected.

One rotation per place and instant takes the stars to the horizon of the observer
(`evaluator::orientation`). It is the rotation of Siderust's `star_horizontal`, with
precession, the IAU 2000B nutation and apparent sidereal time. All the components read
the same direction. In a search the nine elements of its matrix are polynomials too,
over a quarter of a day.

The polynomials repeat the series within the rounding of the series themselves: about
1e-11 of the distance for the Earth, 1e-10 for the Moon and 1e-11 for the matrix. A test
compares them in five decades between 1961 and 2032, with limits of 1e-10, 1e-9 and
1e-10, and another one compares the radiance of a search with that of the direct series
(1e-9). A point evaluation always uses the series.

Contexts never change after their preparation, so targets and threads share them without
locks, and clones share the polynomials. Component radiances are still evaluated at each
instant.

Preparation and the start and end of a query check the identity of Tempoch's time
data. A refreshed bundle requires a new context. Keep the time data fixed while a query
runs: the checks see a change, but they do not pin the bundle inside the upstream calls
and cannot see an update that was undone between two checks. Concurrent searches have
the same condition. Python result validation and its lazy datetime getter additionally
share one immutable upstream `TimeContext` for consistent civil representation.

## Rises and sets

The Sun filter, the nights with airglow, the moonrises and the visibility of a target
come from one search on these polynomials. It cannot lose a rise or a set, because the
speed of an altitude has a limit. The Earth turns 361° per day, and less counts for an
observer or a target near a pole. The motion of the Moon adds up to 16° and its parallax
up to 7°. An altitude 10° above its limit therefore keeps its sign for at least half an
hour, and the search steps over that time. Near the limit the steps shrink to one
millisecond, so only a change of sign shorter than that can go unseen. One year of one
body takes about 4 ms.

Whether the Moon is up and whether there is airglow is decided at each instant from the
same positions. The rises and sets only cut the search, because the radiance jumps there.

## Resource bounds

Each initial physical interval owns a bounded cache of authoritative radiance probes,
with both parts of Tempoch's TT instant as the key.

A query admits at most 25,000 physical windows. With
`C = sum(max(1, ceil(window_days / 0.25)))`, query limits are
`min(2,000,000, 64*C + 65,536)` exact probes and
`min(250,000, 8*C + 4,096)` fits. Each initial window additionally limits work to
4,096 probes, 256 fits and depth 32. Each window of a deterministic batch of at most
64 may use its limits in full, up to what the query has left before the batch. The last
batch can therefore exceed the query limits, by at most the limits of its windows.
Indexed collection selects the first error in physical order. Exhaustion,
non-finite radiance, unresolved fits or numerical uncertainty return an error;
no partial schedule is exposed as complete.

## Temporal and error contracts

TT search instants retain Tempoch split coordinates. Coalescing, physical-boundary
ordering and deduplication compare instants directly, including their low words.
Numerical discovery and solar-regime roots use local elapsed-day scalars, added
to the precise TT origin; day/second constants inside those kernels are explicit
unit boundaries, not timestamp identity. Search radii use typed durations.

Native accepted-side brackets avoid exporting rejected threshold values. Python
projects starts upward and ends downward to microseconds, stores the validated
projection, checks actual exported civil ordering, and rejects collapsed periods,
leap-second endpoint labels and years outside 1–9999 with `Unsupported`. A civil
round trip must remain inside the accepted native period on both UTC and TT axes;
the adapter never skips a leap second to satisfy its 0.1 s displacement limit.
CLI uses inward milliseconds and fallible UTC parsing. Neither adapter restricts
native Rust precision or imposes Python's year range on Rust.

Public point/planning entry points reject non-finite observer/target coordinates
and altitude filters before eligibility or zero shortcuts can hide invalid input.
Non-finite lunar geometry/radiance returns `OutOfRange`, rather than masquerading
as physical inactivity. A target below the horizon has no zodiacal light, propagated
starlight, airglow or moonlight, and the search cuts its windows where the target
crosses the horizon.
Stale contexts, unsupported certificates, unrepresentable output and unresolved
searches return explicit errors; no partial schedule is published as complete.

## Guarantees and limitations

Adaptive discovery has an empirical resolved-model contract. Agreement at fit
nodes is not a continuous-time enclosure. Arbitrarily hidden sub-node events
remain possible; local extremum searches assume a resolved unimodal basin.
Physical partition correctness is conditional on the represented branch boundaries. The
validation corpus provides observed scientific coverage, not universal mathematical
completeness.

Strict certified methods reuse the same orchestration and accept only sound
whole-interval enclosures. They remain useful for the empty sum, the cached
Starlight scalar without atmospheric propagation, and the time when the Moon is down.
An interval that touches a moonrise or a moonset cannot be certified as zero.
Active Zodiacal, Airglow and either Moon model lack validated temporal envelopes
and return `Unsupported`; sampling never substitutes for proof. No second
certificate search engine is maintained.

## Public search interfaces

Normal threshold methods and the explicit adaptive methods use the same search.
Adaptive resolution is selected internally. CLI `window` uses adaptive discovery
by default. Strict certified methods and CLI `--certified` provide whole-interval
guarantees under their supported enclosures.

See [scientific validation](adaptive-validation.md) for evidence and reproduction.
