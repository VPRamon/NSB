# Contributing to NSB

NSB is scientific software. Changes must preserve both numerical correctness
and the accuracy of scientific claims.

## Before submitting a pull request

1. Describe the scientific quantity, units, reference frame, input domain and
   affected component. State whether the change alters predictions.
2. Add a regression test or independently generated numerical/observational
   fixture where appropriate. Do not use the implementation under test to
   generate its own sole expected values.
3. Separate numerical verification from astrophysical/observational validation.
   Do not promote a model's maturity based on a passing implementation test.
4. Preserve scientific data provenance, licence terms and SHA-256 identities.
   Never modify checksum-approved assets without following the redistribution
   and scientific-admission procedures.
5. Update user-facing examples, scientific limitations and API documentation
   whenever behaviour or applicability changes.

## Commits and pull requests

NSB follows the Siderust Commitizen policy. Every commit in a pull request and
the pull request title must be an English
[Conventional Commit](https://www.conventionalcommits.org/) using one of
`build`, `bump`, `chore`, `ci`, `docs`, `feat`, `fix`, `perf`, `refactor`,
`revert`, `style` or `test`, with an optional scope and `!` or a
`BREAKING CHANGE:` footer for breaking changes. Scientific work uses these
types with a scope, for example `feat(airglow): …`, `fix(starlight): …` or
`test(validation): …`. There is no prefix bypass: rebase onto `main` instead of
merging it into your branch, and squash `fixup!` commits before review. The
CI **Commitizen** workflow checks the whole range, so one invalid older commit
blocks the pull request. On pushes to `main`, the audit checks the PR title
in the body of GitHub’s default merge commit and checks each incoming commit
in full. Keep the title intact when merging.

The policy is [`.cz.toml`](.cz.toml) and the hash-pinned tooling lives in
[`scripts/commitizen`](scripts/commitizen). Once per clone, with Python 3.12 on
`PATH`:

```bash
bin=$(bash scripts/commitizen/install-commitizen.sh "${XDG_CACHE_HOME:-$HOME/.cache}/nsb/commitizen-venv")
export PATH="$bin:$PATH"            # add to your shell profile
bash scripts/commitizen/install-hooks.sh
```

The `commit-msg` hook validates each message and the `pre-push` hook validates
the newly pushed range. Write commits with `cz commit`, or by hand and check
them with `cz check --rev-range origin/main..HEAD`. Fill in the
[pull request template](.github/pull_request_template.md).

## Checks

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --all-targets --all-features --locked
python scripts/check-release-metadata.py
```

For packaging and publishing use
[maintainer release procedures](docs/maintainer-guide/releases.md).
For the correct scope of scientific conclusions see
[scientific validation](docs/scientific-validation.md). Open an issue for
proposed changes to scientific assumptions before rewriting validated data.
