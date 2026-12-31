# NSB release automation

Create a **vX.Y.Z** tag after the release PR has merged and full CI succeeds on
the exact main commit. Run `python scripts/check-release-metadata.py --tag
v0.4.0` for the version prepared by this PR. Maturin derives the Python
version from the core Cargo manifest.

The tag-triggered [Release workflow](../../.github/workflows/publish.yml)
validates the frozen API, scientific assets and redistribution approvals, and
the crates.io package. It builds five ABI3 wheels, one Python sdist and ten
native archives. The native builds use Rust 1.95.0 with the tagged lockfile.
They build the CLI with MUSL and the GUI with GNU on Linux, and use native
MSVC and Apple targets on Windows and macOS. macOS binaries target 13.0 and
the Linux GUI has a glibc 2.39 ceiling on referenced symbols.

The native workflow also runs in pull requests and on main. Each job tests its
application extracted into a fresh directory with spaces, with network access
blocked and a PATH free of build tools. GUI jobs use Xvfb on Linux and a
checksum-pinned Mesa software driver on Windows. The driver is installed
only alongside the smoke-test copy. The release archives carry Cargo
dependency notices and the approved scientific-data notices. The per-platform
audits and supported runner baselines are described in the
[installation guide](../user-guide/getting-started.md#precompiled-applications).

The workflow verifies the complete inventory before any registry publishes.
The existing **crates.io** environment provides `CARGO_REGISTRY_TOKEN`, and
the **pypi** environment uses its existing Trusted Publisher. PyPI receives
only the six Python distributions. The final job checks the six hashes against
PyPI and verifies the crates.io version before publishing the GitHub Release.
Its 17 assets include the verified archives and the alphabetically sorted
`SHA256SUMS`. Release notes come from the matching tagged changelog section.

The scientific registry publication inventory is recorded after confirming
the registries. A separate inventory includes the GitHub channel only after
the public release assets and their hashes have been verified. Both are
workflow artifacts. The approval snapshot and review decision remain fixed.

## Recovery

Dispatch the **Release** workflow from main using the existing release tag.
Use **initial-release** when the tag exists and the version is absent from
crates.io, PyPI and GitHub Releases. Supply the successful main CI run for the
tagged commit as `ci_run_id`. The workflow also requires successful main CI
for the commit running the recovery. It validates the recorded Git publication
against the tagged Starlight approval, downloads the ten native packages from
the original CI and builds the Python distributions from the tagged commit.

If an initial run verified all 17 files and stopped before publication, pass
its ID as `verified_run_id` to reuse the complete set. The workflow checks the
original validation and assembly jobs, the source receipt, the Git publication
inventory and all archive checksums. Omit this input to build the Python
distributions again.

For v0.4.0, run 52867586381 verified the full release but skipped publication.
After the fix has merged and its main CI has passed, dispatch the following.

```bash
gh workflow run publish.yml --ref main \
  -f recovery_mode=initial-release \
  -f recovery_tag=v0.4.0 \
  -f ci_run_id=52846303292 \
  -f verified_run_id=52867586381
```

Check the outcome of **Publish to crates.io**, **Publish to PyPI** and
**Publish GitHub Release** individually. GitHub can report a successful run
when it skips jobs.

For partial recovery of v0.4.0 and later, enter the same original release run
ID in both `wheels_run_id` and `sdist_run_id`. That run must have uploaded
`verified-release` from the exact tagged commit. For an initial recovery,
use the run ID of the **Release** dispatch that built the Python distributions.
It can have failed later during publication. The recovery uses the original
Python and native files and verifies the complete inventory and hashes.

- **pypi-sdist** applies when all five wheels match PyPI and the sdist is
  missing. The workflow uploads the sdist, verifies registry state, and
  completes the GitHub Release.
- **github-release** applies when the crate and all six Python distributions
  are already published. The workflow verifies registry state and completes
  GitHub publication without writing to either registry.

Historical tags use the original wheel and sdist runs and their older six-file
inventory. Historical missing-sdist recovery requires distinct run IDs.
The workflow verifies the allowed packaging-only differences between historic
runs. Use retained artifacts from the original runs for either recovery mode.

Publication and recovery share a tag-specific concurrency group. An existing
GitHub Release is accepted only when its assets, hashes and notes match.
If an interrupted upload leaves a draft or unexpected assets, the workflow
fails and leaves the existing release for maintainer review.

For a new version, record the Git publication of the approved Starlight pair
first. After merge and successful CI on the exact new main commit, create and
push the new version tag with `version` set to the prepared Cargo version.

```bash
git switch main
git pull --ff-only origin main
git tag -a "v$version" -m "NSB v$version"
git push origin "v$version"
```

For offline preflight, run `python -m unittest discover -s scripts/tests -p
'test_release_*.py'`.
