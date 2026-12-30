# F10.7 solar-activity resolver

Status: Runtime + data-tools contract for issue #109.
Audience: Users and developers who need date-aware F10.7 for Airglow.
Scope: Quantity convention, store schema, precedence, online update,
offline resolution, provenance, reproducibility, and its use by PALACE v1.

## Goal

Given a UTC date, NSB deterministically chooses and reports the best available
F10.7 value from a **pinned local dataset**. Network acquisition is explicit and
lives only in `nsb-data-tools`. Normal Airglow evaluation remains offline and
reproducible.

```text
nsb-data-tools (network acquisition)
    -> versioned F10.7 store (checksum/snapshot)
    -> nsb offline resolver
    -> Airglow
```

## Quantity and units

- **Quantity**: monthly-averaged Penticton/DRAO 10.7 cm solar radio flux. This
  resolver was originally designed for the Noll/SkyCalc `msolflux` quantity.
- **Unit**: solar flux unit (**sfu**), \(1\,\mathrm{sfu}=10^{-22}\,\mathrm{W\,m^{-2}\,Hz^{-1}}\).
- **Convention id**: `penticton-f107-sfu-as-reported-by-noaa`.

PALACE was fitted using **centred 27-day** F10.7 averages. NSB currently feeds it
the resolver's established **monthly-mean planning approximation** and never a
raw daily observation or daily forecast value. Metadata and the PALACE
validation report disclose this cadence mismatch.

### Operational versus retrospective solar inputs

These quantities must not be confused in docs or validation tables:

| Quantity | Available at prediction time? | Role in NSB |
|---|---|---|
| Monthly planning mean (this resolver) | Conditional: forecasts require issue-time validity; observed finalized months selected from a later snapshot can be **retrospective** for the requested date | Automatic / Dataset input; not automatically a causal historical forecast |
| Latest daily observed F10.7 | Only after actual publication (not guaranteed by a one-day calendar offset) | Diagnostic / building block; **not** selected as Airglow input |
| Trailing historical average (e.g. prior 27 days) | Conditionally, if all observations were published before prediction time | Research candidate only; **not** an automatic substitute for PALACE's centred training statistic ([issue #295](https://github.com/VPRamon/NSB/issues/295)) |
| Centred 27-day mean | **No** — uses future days | Retrospective matched/diagnostic experiments only |
| Bundled climatology (~129.207 sfu) | Yes | Fallback when no time-valid monthly evidence exists (dates after the last monthly prediction) |

Issue #295 investigated causal alternatives on the Patat development cohort and
did **not** find a within-training-domain (67–166 sfu) justification to change
the default resolver. See
[`docs/lessons-learned/solar-activity-f107-cadence.md`](../../lessons-learned/solar-activity-f107-cadence.md).
A dedicated centred 27-day **runtime** mode remains out of scope unless new
in-domain evidence appears.

**Oxygen domain diagnostics (issue #294).** Experimental Oxygen evaluations
attach `oxygen_f107_domain` metadata that classifies the applied operational
scalar against the asset evidence interval (67–166 sfu, inclusive) without
claiming that monthly/climatological inputs equal the centred-27-day training
covariate. Example: Automatic climatology ≈129.2 sfu is
`numerical_range=within-training-interval`, with a `limitation` explaining that
this does not establish actual centred-27-day solar conditions. Source kind,
product and cadence stay in the existing solar provenance. An explicit 200 sfu
override is `above-training-interval`. See
[scientific metadata](../../specifications/scientific-metadata.md#experimental-oxygen-f107-domain-diagnostic).

NSB consumes F10.7 **as republished by NOAA**: products of the Space Weather
Prediction Center (SWPC), and the archive of the National Centers for
Environmental Information (NCEI) for older months. Every record names its product.

### Observed months

The bundled store has the observed mean of every month from January 1961, when UTC
starts, to July 2026.

| Months | Source | Value |
|---|---|---|
| 1961-01 to 2018-04 | NCEI listing of daily noon fluxes, product `penticton-noon-flux-monthly-mean` | Mean of the observed days |
| From 2018-05 | SWPC product `observed-solar-cycle-indices` | As published |

- NCEI removes radio bursts from the daily values. SWPC's own means before 2018 do
  not always do so: they are 32 sfu higher in October 2004, 18 in September 2005 and
  8 in March 2011. The NCEI listing ends in April 2018.
- Sixteen months lack one to six daily values, December 1962 most of all, and use the
  mean of the others. `observed_days` still gives the days of the month.
- The [source files](../../../crates/nsb-data-tools/tests/fixtures/f107-history/README.md)
  are in the repository, and the store is generated from them.

An observed month was not known during that month. It is the right input to compare
with a past observation. It is not what a forecast made at that time would have used.

### Observed and 1-AU-adjusted flux

Penticton publishes the flux as it arrives at the Earth (observed) and scaled to a
distance of 1 AU (adjusted). NSB uses the **observed** flux, which its producer
recommends
[when terrestrial phenomena are studied](https://www.spaceweather.gc.ca/solarflux/sx-3-en.php).

The NCEI listing is of observed fluxes. SWPC does not say which one its monthly
indices are, but they follow the observed one. From May 2018 to July 2026 they differ
from the monthly means of the
[observed daily fluxes](https://kp.gfz.de/app/files/Kp_ap_Ap_SN_F107_since_1932.txt)
by 0.15 sfu (median), with no annual cycle. Against the adjusted fluxes the ratio
follows the distance to the Sun, from 1.034 in January to 0.968 in July.

NSB never converts one into the other.

## Relationship to the PALACE runtime product

The bundled PALACE v1 continuum is trained on Cerro Paranal observations and is
a **generic/planning proxy**, not a globally calibrated site model:

- arbitrary-location evaluation remains supported as an explicit proxy;
- generic vs site-calibrated remain distinguishable;
- **a measured F10.7 value does not make Airglow site-calibrated**.

PALACE component scaling is referenced to 100 sfu. Automatic evaluation uses
this resolver; when no time-valid evidence exists it uses the bundled
planning climatology (≈129.207 sfu), which is deliberately **not** described as
neutral for PALACE. Site calibration (#38) remains separate follow-up work.
Effective Rayleigh/Mie airglow scattering is implemented in #114; molecular ASM
absorption is not.

## Precedence (tested)

1. Explicit caller override (`with_solar_radio_flux` / `--solar-radio-flux-sfu`), validated
   finite and positive
2. **Finalized monthly observed** covering the requested UTC date
   (`product=observed-solar-cycle-indices` or `penticton-noon-flux-monthly-mean`,
   month complete relative to store retrieval time — never month-to-date /
   provisional)
3. **Current month**: observed-to-date + forecast remainder with full coverage
   (`product=current-month-observed-plus-forecast-mean`, `kind=forecast`) —
   preferred over an all-forecast 45-day month when real observations exist
4. Complete calendar-month mean of SWPC 45-day daily forecasts when **every**
   day is present and each forecast satisfies
   `forecast_issued_at <= requested_time`
   (`product=45-day-forecast-monthly-mean`) — used for future months and for
   current months that still lack observations
5. Official monthly `predicted-solar-cycle` that is time-valid:
   - if `forecast_issued_at` is present: `issued_at <= requested_time`
   - else if `retrieved_at` is present: `retrieved_at <= requested_time`
     (retrieval is **not** treated as issuance)
6. Documented planning climatology (`climatology_sfu` ≈ 129.207 sfu;
   not neutral for PALACE, whose scaling reference is 100 sfu)
**Incomplete months never become `msolflux`.** A 2-day / 10-day subset of a
month must not be stamped valid for the whole month. Fall back to the official
monthly prediction (or climatology) instead.

Raw **daily** observations and daily 45-day rows may remain in the store for
diagnostics/CLI inspection but are never selected as the Airglow F10.7 input.

### Temporal no-future-information rule

Forecast-derived Airglow inputs require `forecast_issued_at <= requested_time`.
A forecast issued on 2026-08-27 cannot influence an automatic evaluation of
2026-08-01. **This restriction applies to forecasts, not to finalized observations.**
For example, using the 2026-08-27 bundled snapshot to resolve 2023-08-01
selects the observed August 2023 mean (153.92 sfu), finalized after that date.
Automatic is therefore deterministic against a snapshot, but historical values
need not have been available at the historical evaluation instant. There is no
separate retrospective source mode.

### Current-month SWPC monthly indices

SWPC `observed-solar-cycle-indices` entries for the incomplete current month are
recorded as `observed-solar-cycle-indices-month-to-date` and never count as
finalized monthly observations for Airglow.

`retrieved_at_utc` and `forecast_issued_at_utc` are distinct: products without an
issuance field (e.g. `predicted-solar-cycle`) leave issuance unset rather than
fabricating it from download time.

## Runtime API (network-free)

```rust
use nsb::solar_activity::{resolve_f107, SolarActivitySource};
use nsb::{NsbModelConfig, SolarFluxUnits};
use tempoch::{Time, UTC};

// By default: the bundled store, then the climatology.
let automatic = NsbModelConfig::generic_clear_sky();

// Your own value.
let fixed = automatic.with_solar_radio_flux(SolarFluxUnits::new(130.0));

// The value for one time, with its source.
let time = Time::<UTC>::from_chrono("2026-06-19T03:00:00Z".parse().unwrap());
let resolved = resolve_f107(time, &SolarActivitySource::Automatic).unwrap();
println!("{} sfu, {}", resolved.value.value(), resolved.record.product);
```

The evaluator performs **no network I/O**. Online updates must materialize a
local dataset first.

## Store schema (`nsb-f107-store-v1`)

JSON asset with `schema_version = 1`, `dataset_id`, `snapshot_id`, `convention`,
`climatology_sfu`, and `records[]` carrying `date`, `value_sfu`, `kind`
(`observed|forecast|climatology|explicit`), `provider`, `product`, temporal
fields, optional uncertainty/range, and source locator.

Validation rejects NaN/inf, non-positive values, invalid dates, contradictory
temporal fields, and conflicting duplicates without deterministic product
precedence. Checksums pin snapshot bytes.

The bundled offline snapshot is registered in `crates/nsb/data/manifest.toml`
as `f107_store.json` (`runtime_embedded = true`). Scientific provenance is owned
by the manifest; Rust only pins the embedded-byte checksum.

### Bundled asset validation

Embedded bytes must match the manifest SHA-256. CI loads and resolves against the
bundled store without network access. It also generates the store again from the
checked-in source files and compares the bytes.

## Online update vs deterministic freeze (`nsb-data-tools`)

```text
# Operational cache refresh (wall clock; may merge existing store)
nsb-data solar f107 update [--store PATH] [--fixture-dir DIR]

# Immutable scientific asset freeze (fixed time/id; clean store; bit-for-bit)
nsb-data solar f107 freeze \
  --fixture-dir crates/nsb-data-tools/tests/fixtures/swpc \
  --store crates/nsb/data/f107_store.json \
  --dataset-id nsb-f107-bundled-offline \
  --snapshot-id bundled-2026-08-27-history-1961 \
  --retrieved-at 2026-08-27T08:00:00Z \
  --history-dir crates/nsb-data-tools/tests/fixtures/f107-history \
  --history-retrieved-at 2026-12-26T12:45:00Z

nsb-data solar f107 status [--store PATH]
nsb-data solar f107 resolve --time <UTC> [--store PATH]
nsb-data solar f107 import <file> [--store PATH]
nsb-data solar f107 verify <asset> [--sha256 DIGEST]
```

`update` and `freeze` are intentionally distinct:

| | `update` | `freeze` |
|--|--|--|
| Purpose | operational local cache | immutable scientific asset |
| Clock | `Utc::now()` | caller `--retrieved-at`, and `--history-retrieved-at` for files downloaded at another time |
| Snapshot id | derived from now | caller `--snapshot-id` |
| Existing store | may merge | always starts clean |
| Checksum | varies over time | bit-for-bit reproducible |

Primary provider: **NOAA/NWS SWPC**.

| Product | Role |
|---------|------|
| `daily-solar-indices.txt` | Recent daily observed F10.7 (diagnostic / provisional building block) |
| `45-day-forecast.json` | Short-range daily forecast (complete-month mean only when full coverage) |
| `predicted-solar-cycle.json` | Longer-range monthly predictions + ranges |
| `observed-solar-cycle-indices.json` | Monthly observed indices (finalized vs month-to-date) |
| `listing_drao_noontime-flux-observed_daily.txt` (NOAA/NCEI) | Observed monthly means before May 2018; read by `freeze` and `--fixture-dir`, not downloaded by `update` |

Updates validate before activation, write atomically, retain previous snapshots
under `snapshots/`, and report dataset/snapshot/checksum. Network errors must
not corrupt a valid store. CI uses pinned fixtures under
`crates/nsb-data-tools/tests/fixtures/swpc/` (no live provider dependency).

### Fresh / stale status

`status` reports deterministic freshness using retrieval age, newest observation,
45-day issuance/horizon, and monthly forecast horizon. Values include
`fresh`, `stale`, `forecast`, `fallback` notes, `missing`, and `invalid`.
Bundled assets may be **reproducible but operationally stale** — that is stated
explicitly rather than pretending they are current.

Documented **cache refresh** thresholds (status only; does not change resolver
science):

| Product / path | Stale when |
|--|--|
| 45-day forecast present | horizon ended, **or** `retrieval_age_days > 7` |
| `predicted-solar-cycle` / monthly-forecast-only | monthly horizon ended, **or** `retrieval_age_days > 31` (monthly cadence) |
| Observation-only | newest observation lags `now` by **> 3** days |
| Climatology-only | always `stale` |

A monthly forecast whose published horizon still covers `now` but whose
snapshot was retrieved more than 31 days ago is therefore `stale`, not
`forecast`.

## Offline / local / explicit paths

- **Offline Automatic**: bundled `f107_store.json`.
- **Local dataset**: `--f107-store PATH` / `SolarActivitySource::Dataset`.
- **Import**: `nsb-data solar f107 import`.
- **Explicit**: `--solar-radio-flux-sfu` / `with_solar_radio_flux`.

## Reproducibility

`requested_time` + resolver policy + selected dataset `snapshot_id`/`checksum` +
selected record ⇒ the same F10.7 later. Updates create new snapshots; they do not
mutate prior snapshot files required for pinned runs.

## Forecast limitations

Short-range and monthly forecasts are planning aids with intrinsic uncertainty.
Metadata exposes issuance time when the upstream product provides it, product
identity, monthly completeness method, observed/forecast day counts, and ranges
when available. A complete 45-day calendar-month mean is an operational
approximation of `msolflux` for near-future planning; incomplete months never
masquerade as monthly means. Forecast/climatology/provisional inputs are
distinguishable from finalized monthly observations.

CLI / JSON point results report the F10.7 **actually applied** under
`model.solar_radio_flux_sfu` (from resolved Airglow metadata) and under
`components[].metadata.solar_activity`. Window JSON omits
`model.solar_radio_flux_sfu` for Automatic/Dataset sources because samples can
differ across the window.

## Examples

Historical (prefer monthly observation):

```bash
nsb-data solar f107 resolve --time 2026-08-01T12:00:00Z
```

Near future (45-day calendar-month mean when no monthly observation):

```bash
nsb-data solar f107 resolve --time 2026-09-05T12:00:00Z
```

Explicit override:

```bash
nsb-cli point --time 2026-08-01T12:00:00Z ... --solar-radio-flux-sfu 130
```

Update local dataset from fixtures (CI-safe operational update):

```bash
nsb-data solar f107 update --store /tmp/f107.json \
  --fixture-dir crates/nsb-data-tools/tests/fixtures/swpc
```

Regenerate the bundled scientific asset bit-for-bit (freeze):

```bash
nsb-data solar f107 freeze \
  --fixture-dir crates/nsb-data-tools/tests/fixtures/swpc \
  --store crates/nsb/data/f107_store.json \
  --dataset-id nsb-f107-bundled-offline \
  --snapshot-id bundled-2026-08-27-history-1961 \
  --retrieved-at 2026-08-27T08:00:00Z \
  --history-dir crates/nsb-data-tools/tests/fixtures/f107-history \
  --history-retrieved-at 2026-12-26T12:45:00Z
```

## Why no runtime network

Hidden fetches would make Airglow non-deterministic, break offline observatory
use, and couple scientific results to transient provider availability. Acquisition
is therefore an explicit data-tools operation; runtime only reads pinned bytes.
