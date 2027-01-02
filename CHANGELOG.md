# Changelog

Release availability on crates.io and PyPI is confirmed only after the
tag-triggered publication workflow succeeds.

## [Unreleased]

### Known limitations

- The default moonlight model gives a moonlit sky that is 20 to 39 % too faint in the
  median against published measurements of Sutherland and Paranal (#300). Predictions
  have not changed; the documentation now says so.

### Added

- Planning presets for the atmosphere of MAGIC and FACT (`magic`, `fact`) and of
  H.E.S.S. (`hess`) in the command line, the desktop explorer and Python
  (`SiteProfile.MAGIC`, `SiteProfile.HESS`). The H.E.S.S. aerosol is derived from
  star transmissions of 2000, with an uncertainty as large as the value. None of
  them is a calibration of the site.

### Changed

- The default airglow model has a value down to the horizon (#363). It stopped 30°
  above it, and any evaluation or search there with airglow failed. Results above
  30° do not change. Below, the scattering is an extrapolation without
  observational validation: the airglow metadata has `airglow_zenith_domain`
  (`airglow_zenith_extrapolated` in Python), window JSON has
  `airglow_extrapolation_possible`, and `ThresholdQuery` has
  `may_extrapolate_airglow`. A target altitude floor of 30° gives the earlier
  search.

## [0.4.0]

### Native applications

- **Breaking:** the terminal command is now `nsb-cli`. Replace `nsb --help` with
  `nsb-cli --help` and update scripts that invoke the previous executable.
- `nsb` now opens the desktop explorer. GitHub Releases distributes both
  applications independently for Linux, Windows and macOS, with SHA-256 checksums.

### Changed

- **Default predictions change; `MODEL_VERSION` is now `nsb-model-v2`.** Starlight
  now goes through the atmosphere before it is added to the other components.
  Earlier versions added the top-of-atmosphere map value at every altitude, even
  below the horizon. For average Paranal conditions the sky-average contribution
  is about 10 % lower at the zenith and 19 % lower at 60° from it. The light that the
  air scatters comes from the stars above the observer at that instant. The new model
  assumes a solar spectral shape and has no observational validation, so the
  default Starlight component is now labelled `generic-clear-sky`.
  `StarlightExtinction::None`, `--starlight-extinction none` or
  `nsb.StarlightExtinction.NONE` restore the previous values exactly.
- The solar spectrum is now a measured one, the CALSPEC reference of the Space
  Telescope Science Institute (CC BY 4.0). It was the curve of a black body at 5772 K,
  with about 28 % too many photons below 400 nm and 5 to 11 % too few above.
  Zodiacal light falls by 4.7 % and moonlight by 1.9 %, starlight rises by about 1 %,
  and a dark sky is about 1 % fainter (#164).
- The default lunar model now calculates repeated scattering for the site and uses
  the aerosol single-scattering albedo instead of an empirical multiplier. The
  percentages below for aerosol changes describe the isolated profile change.
  The offline Moonlight pipeline now builds only the Mie phase grid (#318).
- The aerosol of the atmosphere comes from published measurements. It had an optical depth
  of 0.05 at 550 nm at every place, 1.8 times the published value for Paranal. By default
  it is now the clean continental aerosol of Hess et al. (1998) above the height of the
  site: 0.064 at sea level and 0.018 at 2,000 m. The CTAO presets have the pressure of the
  site and the aerosol measured at Paranal and at La Palma. With them moonlight falls by
  11 to 12 % and a dark sky changes by less than 0.2 %. With the default, moonlight falls
  by 22 % at 2,600 m and by 26 % at 4,200 m, and rises by 4 % at sea level (#38).
- The zodiacal light goes through the air and the aerosol of the site profile. It went
  through those of Paranal at every place. It falls by 2.6 % at sea level and rises by
  1.3 % at 4,200 m (#38).
- The aerosol of a site profile is optional, like its pressure, in the TOML file, in
  `SiteProfile::custom` and in `nsb.SiteProfile(…)`.
- Airglow no longer fails when solar activity is high. The linear PALACE fit of the
  red oxygen lines turns negative above 188 sfu in some months and hours; those
  lines now count as zero. In November and December 2024 the default evaluation
  failed for 30 to 100 minutes of every night at La Palma. A sub-band no longer
  fails because of a line outside it. Results that already worked do not change.
- An airglow evaluation checks the altitude of the Sun at its own time instead of
  searching for the whole night around it. One default evaluation takes 0.63 ms
  instead of 14 ms on the reference machine. The search could miss the start or the
  end of a night at high latitudes or near the 180° meridian. Airglow was then added
  in daylight or left out at night: 26 of 24,000 random evaluations, 24 of them
  above 48° of latitude. No other radiance changes.
- Airglow lasts until the Sun is 10° below the horizon, where the PALACE climatologies
  start, and not until 18°. A point between the two limits had none. Searches with the
  Sun below −18°, the default, give the same periods (#159).
- Airglow says why it is zero (#151). By day its outcome is the new
  `outside-model-domain`: NSB adds nothing, but the sky is not dark. It was
  `physical-zero`. A target at or below the horizon has no airglow, like the other
  components, with the new reason `target-below-horizon`. The continuum-only model gave it
  the airglow of the horizon. Sub-bands have an outcome too, and a direction outside a
  vertical profile is an error also by day.
- Window searches with zodiacal light or moonlight are faster. With the default
  components, one year of 40 targets takes 13.4 s instead of 20.1 s on 8 cores, and one
  night of one target 7 ms instead of 25 ms on one. The Sun and the Moon come from
  polynomials that repeat their series within the rounding of the series. The start and
  the end of a period move by less than 0.1 s.
- An evaluation finds the direction of its target once, not once for every component.
  One year of 40 targets takes 10.6 s instead of 13.5 s on 8 cores. The starlight that
  the air scatters now follows the precession of the equinoxes, which changes starlight
  by less than 0.05 % and moves the edges of a period by less than 4 s.
- Preparing a search of one year takes 0.1 s instead of 1.3 s, because the rises and sets
  come from the polynomials too. One year of 40 targets takes 8.3 s instead of 10.6 s.
- Zodiacal light, airglow and moonlight no longer compute the optical depths of the air
  again for every evaluation. One year of 40 targets takes 1.4 s instead of 8.3 s on
  8 cores, with the same periods. Radiances change by rounding only (#153).
- Creating the first evaluator of a program takes 23 ms instead of 78 ms. The checksum of
  the star map is computed twice instead of three times, with the SHA instructions of the
  processor where it has them.
- Certified window search no longer supports default Starlight, which now varies
  with altitude. It still supports `StarlightExtinction::None`.
- The observational notebook compares NSB with measured spectra and with a
  baseline fitted to a few local nights. Its receipts hold 618 rows instead of
  824. The NSB and baseline results are unchanged.
- An airglow calibration file stays valid while its replayed fit agrees with it
  within a thousandth of the uncertainty. The limit was 10⁻¹² of each value, so any
  correction of the model, however small, would have asked for a new fit.
- In Rust, an airglow calibration file that cannot be used is a `NsbError::DataParse`. It
  was an `OutOfRange`, like a query outside a calibration. The CLI names the file, and
  does not accept `--site-profile` together with `--airglow-calibration`, which replaced
  it without saying so.
- The Starlight map files have new checksums because their provenance text changed.
  All 786,432 radiances and uncertainties are identical. The redistribution
  approval now covers only the Starlight files. Their notices moved to
  `STARLIGHT_DATA_NOTICES.md` in the crate and the wheels.
- `nsb.SiteProfile` is a class with the same three constants, not an enumeration.
  `config.site_profile` works for every profile. It was an error after
  `with_airglow_calibration_toml`.
- Airglow from January 1961 to July 2023 uses the solar flux (F10.7) observed in
  each month. It used a fixed 129.2 sfu, which is 43 sfu away from the observed
  month in half of them. Later dates keep their values. The bundled store has a new
  snapshot identifier and checksum, and F10.7 stores now need dates written with ten
  characters, such as `2001-09-01`.

### Added

- `StarlightExtinction`, with a builder and getter on `NsbModelConfig`, a CLI
  option, a `starlight_extinction` field in the JSON model audit, a Python enum
  and a choice in `nsb-gui`.
- `NsbEvaluator::sky`, the night sky over one place at one instant. Its `Sky` gives the
  radiance, the components or a sub-band of any direction, exactly as separate
  evaluations do, in 5 to 15 µs instead of 0.34 ms. Threads can share it (#152).
  An `NsbEvaluator` can be cloned, and its clones share the model data.
- `nsb.Sky` in Python, from `evaluator.sky`. Its `radiance_horizontal` and
  `radiance_icrs` take NumPy arrays and use all the threads: a million directions take
  about one second with eight. NumPy is a new dependency of `nsb-py`.
- `TargetDirection::resolve_horizontal`, the altitude and azimuth where the sky models
  see a target.
- `NsbEvaluator::starlight_propagation`, the direct and scattered starlight of one
  place and instant in any direction, for whole-sky images.
- Sub-bands of moonlight in `NsbEvaluator::integrate_band` and
  `integrate_band_components`, with the Jones et al. (2013) model. A Moon above
  the horizon was an error before.
- `StarlightSpectrum`, in Rust and Python. `SolarShape` allows sub-bands of
  integrated Starlight maps under an assumed solar colour, which can be wrong by a
  factor of three in a narrow band. The default keeps them an error.
  `NsbEvaluator::starlight_band_propagation` gives their direct and scattered light.
- `multiple_scattering_views`, `projected_starlight_multiple_scattering_views` and
  `NsbEvaluator::evaluate_spectral_starlight_views` compute multiple scattering in
  many directions with one solve. 256 directions take about twice as long as one,
  and each result is the same as in its own call (#192).
- `ZodiacalExtinction::DirectRayleighMie`, `--zodiacal-extinction direct-rayleigh-mie`
  and `nsb.ZodiacalExtinction.DIRECT_RAYLEIGH_MIE`: direct transmission of the zodiacal
  light through the atmosphere of the site profile. It leaves out the light scattered
  into the view, so it gives less light than the default, which does not change (#191).
- `NsbEvaluator::spectral_starlight_errors` carries the statistical errors of a spectral
  Starlight map through the atmosphere. It gives the 1σ of the direct light and an upper
  limit for the scattered light. Other errors stay unknown (#263).
- `ComponentMask::TWILIGHT`, `--components all,twilight` and `nsb.ComponentMask.TWILIGHT`:
  the sunlight that the atmosphere scatters after dusk and before dawn, from the
  measurements of Patat et al. (2006) and Yoachim et al. (2016). It is experimental and
  opt-in, so the default sky does not change. It needs the Sun at −11° or lower. A point
  with a higher Sun is an error, and a window search never accepts it (#159).
- `nsb-instrument`, an unpublished library that turns ground radiance into photon
  rates per camera pixel, with an ideal synthetic telescope. A camera of 1801 pixels
  takes 18 ms on 8 cores. It has not been compared with camera data.
- `nsb-gui`, a native desktop explorer of the sky background by component, run
  from a checkout and not published on crates.io (#223). It needs Rust 1.95; the
  other crates keep Rust 1.89.
- The atmosphere of your own observatory from a TOML file, with its pressure and
  aerosol: `--site-profile FILE.toml` in the CLI, `SiteProfile::from_toml` in Rust and
  `nsb.SiteProfile.from_toml` in Python. `SiteProfile::custom` and
  `nsb.SiteProfile(…)` take the same values as arguments. The CLI and Python could only
  choose among three built-in profiles (#38).
- Example programs for the common questions: the brightness in one direction, the dark
  hours of a target, the share of each source of light, your own observatory, and the
  models and data behind a result (#125). `crates/nsb/examples/README.md` lists them.

### Fixed

- The Moon is where it should be. It was up to 1.8° away, because its parallax used the
  wrong sign of the rotation of the Earth. It is now within 0.0006° of the positions of
  JPL Horizons until 2028, and within 0.008° until 2033. Moonlight rises by 1.5 to 1.8 %
  on average and changes by −4 to +5 % in nine of ten directions. It changes by more when
  the Moon is low. Moonrise and moonset move by up to 9 minutes at the CTAO sites.
- Window searches no longer lose a moonrise, a night or a time when a target is visible.
  The event search of Siderust 0.15 can miss them. Of the moonrises and moonsets of a year
  it lost 2 in 1,000 at CTAO-South, and at 70° of latitude 6 % of the starts and ends of
  the astronomical nights.
- A point evaluation accepts both ends of every period. When airglow or moonlight started
  exactly there, the radiance of the end could be up to 1 % above the limit. It needed a
  search without a Sun filter.
- Window search no longer stops with "polynomial fit budget" when the Moon passes
  near the target. At the CTAO sites, 58 of 400 one-week searches with the Moon
  within 5° of the target failed, and 14 of 120 of thirty days. Searches that
  already worked do not change.
- Times after the end of the built-in Earth-rotation predictions (2033-10-01) are
  now an out-of-range error. Rust and the CLI panicked, and Python raised
  `PanicException`. `nsb-gui` offers only the nights that it can compute. Airglow
  in Rust gives the same error before 1961.
- Window search no longer fails at the lowest altitude of a model. With the default
  airglow model and its limit of 30°, 37 % of one-night searches at the CTAO sites
  stopped with an error, and so did half of the evaluations of a fixed pointing at
  exactly 30°. Without oxygen lines, 14 % of two-day searches down to the horizon
  failed. The evaluator read J2000 coordinates as ICRS ones, 0.023″ away, and the
  limits allowed no rounding. Radiances change by a few parts in a million at most.
- A target exactly at the zenith or at a celestial pole has an altitude at every place
  and time. Rounding could leave none, and the default model then failed.
- Zodiacal light follows the distance between the Earth and the Sun. It is up to 4 %
  brighter in January and 4 % fainter in July than before (#292).
- The table of the zodiacal light has the published brightness at every step. The
  previous one had a value 9 % too faint (65° from the Sun in longitude, 30° of
  latitude) and constants that replaced the published values within 30° of the Sun.
- Window search no longer stops with "unresolved fit" when the zodiacal light of
  a fixed target crosses a brightness limit of the Noll extinction fit. Searches
  now cut at those times. In one-year searches of 100 test targets, 9 failed at
  CTAO-South and 12 at CTAO-North. Radiances do not change.
- Window search no longer stops with "unresolved fit" when a fixed direction enters
  another cell of a map at an instant that no cut marked. It now finds the jump itself.
  5 of 2,000 random one-night searches failed.
- A window search can cross the steps that UTC took at some midnights until 1972. With
  airglow it stopped with "solar activity needs a UTC calendar date". An evaluation at an
  instant inside a step panicked.
- The statistical uncertainty of default Starlight is smaller. Independent errors of
  the map pixels were added as if they were one shared error, which made that of the
  sky mean 61 times too large: 1.03 % instead of 0.017 %. Systematic uncertainties
  and radiances do not change (#299).
- An airglow calibration file uses its Ångström exponent with the right sign. A
  positive exponent made the aerosol dim the red more than the blue. With a typical
  optical depth of 0.03, moonlight 30° above the horizon was 2 to 3 % too bright.
  Files written by earlier versions are rejected: fit their request again with
  `nsb-airglow-calibrate`.
- The planning example of the Python guide failed, because it searched below the
  altitude of 30° where the default airglow model ends. The tests now run every program
  of the Python guides.

## [0.3.0]

Horizontal targets, scientific diagnostics and opt-in evaluation capabilities
added since v0.2.0. This minor release includes intentional Rust and Python API
changes; production coefficients and default broadband model prescriptions are
unchanged.

### Added

- Opt-in Rust `NsbEvaluator::evaluate_spectral_starlight` for complete native
  Starlight bins in the experimental 360–570 nm domain, composing explicit
  observer geometry and atmospheric identity, direct, single-scattering or
  projected multiple-scattering modes. Keep top-of-atmosphere, transmitted and
  scattered quantities separate; partial/unavailable totals and physical
  uncertainties remain unavailable rather than zero (#312).
- Typed Oxygen F10.7 domain diagnostics in Rust, Python and CLI JSON: applied
  solar flux and the asset-derived 67–166 sfu training interval. Numerical
  membership does not certify physical conditions or scientific maturity (#309).
- Deterministic observational validation receipts with manifest, model/scenario
  predictions, per-night results, condition groups and source checksums,
  reproducible independently of the notebook (#307).
- Native horizontal (Alt/Az) targets across Rust, Python, CLI and planning:
  `TargetDirection` / `HorizontalTarget`, canonical Python `ICRS` / `Horizontal`
  directions, and CLI `--alt`/`--az` (#314).

### Planning and numerical robustness

- Resolve fixed horizontal pointings to equatorial coordinates at each instant;
  evaluate dynamic Starlight under Earth rotation and time-dependent Zodiacal
  regimes. Adaptive discovery partitions moving targets at Galactic HEALPix
  transitions and authoritative physical regimes (#314).
- Adaptive HEALPix discovery is not mathematically certified. Certified search
  continues to reject unsupported dynamic Starlight certificates rather than
  assuming constant Starlight for horizontal targets (#314).

### Rust, Python and CLI interfaces; breaking changes

- **Breaking (Python):** replace `siderust.Direction` with
  `from siderust.direction import ICRS, Horizontal`. Construct equatorial targets
  with `ICRS(ra_deg=..., dec_deg=...)` or fixed horizontal pointings with
  `Horizontal(alt_deg=..., az_deg=...)`; both use the existing `target` argument
  on `PointQuery` / `ThresholdQuery`. Requires `siderust>=0.6.0,<0.7` and the
  published Rust `siderust-py` 0.6.x bridge (protocol 2) (#314).
- **Breaking (Rust public fields):** `PointQuery::target` and
  `ThresholdQuery::target` now have type `TargetDirection`, representing either
  an equatorial `Target` or a `HorizontalTarget`. Constructors accept
  `Into<TargetDirection>`, preserving calls that pass existing equatorial
  targets. Struct literals, direct field assignments and code reading fields
  as `Target` must migrate using explicit conversion or enum matching. The
  reviewed four-signature migration is recorded in the API compatibility
  contract; unrelated SemVer protections remain strict (#314).
- Retain published Rust Siderust 0.15.1, Tempoch 0.11.1 and PyO3 0.30.1;
  Python Tempoch remains `>=0.5.0,<0.6`. Python `nsb-py` dynamically inherits
  version 0.3.0 from the core Cargo manifest. All three workspace packages are
  synchronized; `nsb-cli` and `nsb-data-tools` remain unpublished.

### Scientific validation and reproducibility

- Night-clustered signed-bias intervals, paired differences, night-weighted
  errors and predeclared solar/airmass condition summaries for the historical
  Patat/FORS1 development cohort; prevent pooled statistics from obscuring
  between-night variation (#293).
- Reproduce prospective-versus-retrospective F10.7 cadence diagnostics using
  checksum-verified scientific inputs. Smaller historical errors from trailing
  or previous-month solar proxies do not justify changing runtime defaults;
  centred-window inputs depend on future observations (#308).
- Add matched continuum and O I 557.7/630/636 nm window diagnostics, including
  air/vacuum wavelength conventions and integrated line-flux operators; retain
  the frozen cohort and distinguish developmental from independent evidence
  (#310).
- Verify the Starlight band operators against an independent implementation to
  floating-point accuracy in synthetic controlled cases. This does not
  demonstrate full-sky accuracy (#311).

### Fixed and clarified

- Keep Automatic Oxygen's planning release-policy fallback distinct from its
  experimental scientific status and the independent absolute admission gate
  (#302).
- Restore standalone execution of the observational notebook using released
  Python packages and a clean Jupyter setup (#284).
- Ensure tag-triggered publication validates successful main-branch CI for the
  exact release commit, allowing that CI to finish before checking status (#288).

### Scientific limitations

- The default four-component model remains a planning model, without new
  independent absolute astrophysical validation. Automatic PALACE Oxygen
  remains **Experimental**; numerical agreement does not establish
  observational accuracy. Spectral Starlight transport remains opt-in;
  production coefficients and approved scientific assets are unchanged.
- Historical Oxygen error changes were measured on data that informed model
  development, not an independent absolute admission sample. The full
  sky-to-detector accuracy experiment remains blocked by missing matched
  calibration and spectral coverage. CTAO site profiles remain planning
  presets, not calibrated instrument predictions.
- The separately maintained `nsb-validation` PRs #27 and #28 preserve public
  measurement provenance and instrument-admission NO-GO decisions; those
  observational data fixtures are **not** newly bundled in this NSB release.

## [0.2.0]

Release candidate; registry availability depends on the tag-triggered
publication workflow completing successfully.

### Added

- Component-separated restricted-band results and single-pass evaluation in Rust
  and Python, with explicit unsupported contributions and uncertainty semantics
  (#271).
- Registered Airglow calibration workflow and PALACE oxygen emission model;
  development diagnostics do not establish independent accuracy (#272).
- Standalone observational demonstration and focused CTAO public-API example
  under `examples/`; complete experiments remain in `nsb-validation`.
- Opt-in multiple-scattering transport, native spectral HEALPix boundary handling
  and scalable numerical verification (#269, #270).
- Scientific publication-candidate numerical/interface evidence and reproducible
  artifact checks (#274).

- Opt-in experimental native-bin Starlight single-scattering transport with
  explicit flat photon density, site/TT/UT1 geometry, bounded wavelength
  refinement, conservative HEALPix kernel subdivision and independent WGS84/MSL
  origins, with component-separated provenance; evaluator defaults remain
  unchanged (#268).

- Experimental opt-in `transport::single` scalar plane-parallel reference with
  separate direct/single contributions, explicitly uncomputed higher orders,
  deterministic convergence checks and independent analytical/SciPy validation.
  Defaults and existing component calculations remain unchanged.

- Source-level Gaia XP interval-report example using checksum-pinned inputs,
  canonical parsing and covariance-aware integration, with deterministic
  numeric source ordering (#258).

- One validated `StarlightMap` Rust/Python API for versioned spectral products
  with configurable bins, explicit capabilities, checksum-verified loading and
  optional statistical uncertainty channels (#257).

- Typed Rust and Python restricted-band integration for supported component
  spectra within 300–650 nm, including interpolated interval boundaries and
  explicit errors for unsupported spectral contributions (#254).

### Changed

- Automatic Airglow selects `ParanalPalaceOxygenV1`. The model is
  **Experimental** and supports standard continuum geometry at zenith distances
  no greater than 60°. Outside that domain evaluation fails explicitly.
  Select `ParanalPalaceV1` for the distinct continuum-only model.
- Public coordinate/time/photometry boundary types use published Siderust
  0.15.1 and Tempoch 0.11.1. Python requires compatible `siderust`
  (>=0.5.1,<0.6) and `tempoch` (>=0.5.0,<0.6).
- The release gate verifies scientific assets, licenses, CI status,
  crate packaging, Python wheels and source distribution before publishing.

### Fixed

- S10 photon-energy conversion uses exact SI `h*c`. This changes only S10
  diagnostics by approximately 2e-14 relative, not integrated radiance.
- Starlight spectral-map parsing rejects unsupported geometry, unavailable
  photometry and inconsistent uncertainty/covariance inputs explicitly.
- Scientific asset packaging preserves source-specific terms and
  checksum-pinned provenance independently of the AGPL software license.

### Compatibility and scientific scope

- Rust consumers must use the coordinated Siderust/Tempoch public type versions.
- The full four-component model has **not** been independently validated for
  absolute observational night-sky radiance. CTAO presets are planning models;
  Starlight implementation agreement is not absolute astrophysical validation.
  See [scientific validation](docs/scientific-validation.md) and
  [model maturity](docs/specifications/model-maturity.md).

## [0.1.1] 15/10/2026

### Changed

- Prepare the next coordinated `nsb` / `nsb-py` release by synchronizing
  the Rust workspace versions, lockfile and Python distribution metadata.
- Expose crates.io and PyPI publication as GitHub environment deployments with
  links to their package pages, including the PyPI sdist recovery job.
- Make the CI crate-size check independent of the release version.
- Preserve the frozen Rust API and scientific runtime behavior from `0.1.0`.

## [0.1.0] 15/10/2026

### Changed

- Activate the conditionally approved, lossless compact Starlight map for offline
  four-component Rust/Python defaults. Preserve source-specific scientific data
  terms, notices and Gaia noncommercial restrictions separately from AGPL code.

- Require released Siderust 0.14.1 throughout the workspace and use its typed
  lunar spectral irradiance API, including the inverse-square source correction.
- Keep optical depths, airmasses, phase densities, extinction coefficients,
  zodiacal wavelengths and fallback radiances typed through the corrected kernels.
- Correct first-order Jones scattering and local Rayleigh pressure handling,
  and the Noll zodiacal brightness units, optical-depth sign and species terms.
- Migrate planning inputs using independent millisecond references and add a
  precise test scanner that does not expand isolated endpoints into intervals.

- Make adaptive discovery the normal Rust/Python/CLI threshold search in the
  first release. Remove ignored Rust sampling fields/builders, Python sampling
  parameters and CLI step/adaptive flags; explicit adaptive methods remain
  available. Move the scanner and prior certificate-subdivision
  implementation to independent test-only references.

- Upgrade to registry Siderust 0.14.1, Tempoch 0.10, Principia 0.6 and Python
  interoperability/runtime packages 0.4; retain Rust 1.89.
- Fix adaptive low-fit aliasing with all interlaced and independent interior
  checks; retain exact physical refinement and strict certificate semantics.
- Add inclusive joint min/max adaptive bands in Rust and Python. CLI minimum
  constraints use this engine, replacing unsafe interval subtraction.
- Bound adaptive work across the whole query using deterministic Rayon batches.
- Preserve split temporal endpoints when joining fitted and certified regimes,
  fixing artificial UTC-midnight fragmentation.
- Add independently resolved Zodiacal, PALACE/Moonlight and twilight discovery
  regressions, complete schedule benchmarks and compatible installed-wheel tests.
- Refresh Paranal Zodiacal and Airglow numerical baselines for the upgraded
  time/geometry dependencies, retaining existing regression tolerances.

### Added

- Typed Rust `nsb` runtime for point night-sky-background evaluation and
  threshold-window planning over the 300–650 nm integrated photon-radiance
  contract.
- `nsb-py` Python distribution (Python 3.10+, import name `nsb`) using
  PyO3 `abi3-py310` wheels and canonical Siderust observer/direction types.
- `nsb-cli` application with point/window evaluation, observatory lookup,
  table/JSON/CSV output, configuration, and structured logging.
- Zodiacal light, Airglow, Jones 2013 and KS91 scattered Moonlight, and
  map-backed integrated-Starlight component contracts with provenance,
  maturity, validation-domain, uncertainty, and diagnostic metadata.
- Generic typed site profiles through `SiteProfileTag` and `SiteProfile<P>`.
- `nsb::transport` foundation for origin-checked spectral identity and direct
  Beer–Lambert transmission over Siderust atmospheric primitives.
- `nsb-data` maintainer tooling for reproducible scientific-asset acquisition,
  transformation, validation, reconciliation, checksums, provenance, and
  packaging.
- Deterministic PALACE v1.0 CC-BY-4.0 Airglow continuum product preserving
  separate HO2, FeO-like, unresolved O2, month, local-time, solar-activity, and
  residual-variability semantics.
- Scientifically reviewed Starlight candidate workflow with checksum-pinned
  technical validation and fail-closed production admission. The exact
  conditionally approved compact map and provenance sidecar are bundled for
  offline four-component defaults, subject to source-specific data terms.
  Repository-only candidate CSVs and reports are excluded from packages.
- Versioned scientific-asset manifests, checksum/header verification,
  independent scientific fixtures, end-to-end tests, coverage policy,
  manual benchmarks, and public API snapshot tooling.
- Tag-driven release workflow for `vMAJOR.MINOR.PATCH` that validates package
  metadata, builds Python wheels and an sdist, publishes `nsb` to crates.io,
  and publishes `nsb-py` to PyPI using Trusted Publishing/OIDC.

### Distribution

- Version `0.1.0` is shared by the publishable `nsb` crate, `nsb-py` wheels
  and sdist; `nsb-cli` and `nsb-data-tools` remain unpublished workspace crates.
- A `v0.1.0` tag on the reviewed commit triggers validation, all five Python
  platform wheels, the Python sdist, crates.io publication and then PyPI
  Trusted Publishing. Neither registry upload occurs before validation.
- The public Rust API snapshot is frozen and checked in CI; release metadata
  and cross-package versions are verified before and after tagging.

### Release boundaries

- Generic clear-sky components and CTAO application-layer presets are planning
  models, not site-calibrated products.
- Starlight production data is fail-closed and requires explicit provenance,
  validation, and redistribution approval before runtime admission.
- B/V magnitudes and S10 fields are central-wavelength diagnostics, not
  validated Johnson B/V passband integrations.
- Runtime evaluation is local and deterministic for fixed inputs and admitted
  assets; catalogue acquisition and data-product generation remain offline.
