# Regenerated Starlight files

The numbers of the Starlight map have not changed since it was frozen for #207. Its
files were regenerated twice because their descriptive text changed. New checksums
need a new decision from the maintainer each time.

## December 2026: provenance text and scope of the approval

- The map and its sidecar identify their external comparison only by its validation
  run.
- The approval covers only Starlight. It pins the Starlight entries of
  `crates/nsb/data/manifest.toml` instead of the whole registry, and
  `crates/nsb/STARLIGHT_DATA_NOTICES.md` instead of the notices of every component.
  New data for another component no longer need a new Starlight approval. The rights
  documents no longer describe the data of the other components.
- The evidence of the earlier approvals moved out of this repository. See
  [Earlier approvals](#earlier-approvals).

| File in `crates/nsb/data/` | Before | Now |
|---|---|---|
| `starlight_nside128.release.csv` | `d649def4ca3c36036177f35816f3defc57e365d3f341c22a4f0dbf79051367e8` | `2c88ec210e9e40537ea99a969945329ee2841eb9586249d8bf13d7fda7a92606` |
| `starlight_nside128.manifest.toml` | `9cd78ea9c0729fdc5c694aef2fccbc7c2dd7c01c8fa0ed0a079c4dc49b97a67d` | `fba3b2a17f1acce985f408dbd8dc602851eaf31263acc92512954e784bfec80a` |
| `starlight_nside128.compact.release.bin` | `11479bd0b6838d06df884b76dd74575bbc42d424ec85defecf847257c0f64d7f` | `f460fe310d3abb5b12f176429a003017bfaff882a2f2959e6cf6f0c92f6664ef` |
| `starlight_nside128.compact.manifest.toml` | `1fdaa3536520f74dd88a1ade37419234667de1cbb978b4539b4b8988b28a0cb8` | `228a3af3e5e5f854260a857b7aebdc324f44d6c4249379a4af405448b2c1a3f4` |

The candidate map and the merge report are the same files as before.

All 196,608 rows of the CSV and all 786,432 values of the binary are identical, bit
for bit. The only header line that differs is `independent_comparison`. A script that
uses no NSB code read both versions and found the same values in the CSV and in the
binary.

The external comparison was not run again. It evaluated the same numbers.

## October 2026: first public schema

All NSB formats restarted at version 1 before the first public release. Only format
identifiers, checksums and their references changed.

| Artifact in `crates/nsb/data/` | Original SHA-256 | Regenerated SHA-256 |
|---|---|---|
| `starlight_nside128.csv` | `7e903ff289e76d07c018933b8f97fcf264cead73999912ff63f34b9d1e01b37d` | `e8d31d0a04a18314e3273ffc9e2ad449014adca8710b11bda2f3b6cf2c811526` |
| `merge_report.json` | `37ca25a4c684fba4818c54bea24652631e6b1cbde3f11d478b3cc13f11a96720` | `60a18ca8b92b6587ce23ffff718b115a22e38e67c2c6c952bc568dbfb7b0063c` |
| `starlight_nside128.release.csv` | `70069d81b02c48a588cce35bbf4bef2a12546d2885994e3eb43c66a66d734f6b` | `d649def4ca3c36036177f35816f3defc57e365d3f341c22a4f0dbf79051367e8` |
| `starlight_nside128.manifest.toml` | `b8d362b166ef15fedf6fc0b6875710d859cb11facc1507d43f119310053b17cd` | `9cd78ea9c0729fdc5c694aef2fccbc7c2dd7c01c8fa0ed0a079c4dc49b97a67d` |
| `starlight_nside128.compact.release.bin` | `ffd4642ca95a4efdc0e4b512838d7130fca11952a4f023d66a1ca8553a702784` | `11479bd0b6838d06df884b76dd74575bbc42d424ec85defecf847257c0f64d7f` |
| `starlight_nside128.compact.manifest.toml` | `b1b528ed6afe3fbc9f515efe66e0c0120b0bb90398d7eb91e0b175cf5f43681b` | `1fdaa3536520f74dd88a1ade37419234667de1cbb978b4539b4b8988b28a0cb8` |

The merge report changed only its format identifiers and the checksum of the map.

## Reproduction

Run the staging command once for the CSV and once for the binary. It needs no
approval and changes no registry:

```bash
cargo run --locked -p nsb-data-tools --bin nsb-data -- dataset starlight stage-runtime \
  --repository-root . \
  --release-candidate docs/nsb_components/starlight/release-candidate/release-candidate-v1.toml \
  --output-csv crates/nsb/data/starlight_nside128.release.csv \
  --output-sidecar crates/nsb/data/starlight_nside128.manifest.toml
cargo run --locked -p nsb-data-tools --bin nsb-data -- dataset starlight stage-runtime \
  --repository-root . \
  --release-candidate docs/nsb_components/starlight/release-candidate/release-candidate-v1.toml \
  --output-csv crates/nsb/data/starlight_nside128.compact.release.bin \
  --output-sidecar crates/nsb/data/starlight_nside128.compact.manifest.toml
```

`cargo test -p nsb-data-tools compact_runtime_matches --locked` repeats the
comparison between the CSV and the binary.

## What these changes do not claim

- `release-candidate-gates-v1.json`, `combined-300-650-validation.json` and
  `issue-207-external-cross-validation-v1.json` record runs on the files of that
  time. Their numbers still apply because the map has the same values. No new run is
  claimed.
- Approval of a checksum does not mean that the file was published.
- The approval is a project decision. It is not a licence from the owners of the
  source data.

## Earlier approvals

The maintainer approved the original files on 2026-10-14 at 19:50:19 UTC and the files
of the first public schema the same day at 21:17:15 UTC, with the same conditions. Both
decisions, with their inventories, review bundles and assessments, are unchanged in the
private repository `VPRamon/nsb-validation`, in `evidence/nsb-starlight-approvals/`.
Its `SHA256SUMS` file has the SHA-256
`c1c6ff24700cfa1df5173a21cf50693b3ed4dfeecaf3d7effa94f30e02d5cc8a`.
The same files are in this repository at commit
`96da7bc0c70c2391c5e05fe36bd9fb3db83a663f`.

They authorize only the files that they name.
