# Acceptance provenance: soak-cleanup-20261208-01

One set approval of this package covers the 25 `CLAIM-SOAK-CLEANUP-001` artifacts and carries the principal `jltatbeach`.
The signature uses the ED25519 key `SHA256:x0VNUiWe2oa9bwUl6nySkpP26y/TwRZ2qMwefkVgjc8`.

This key is one of the `jltatbeach` keys in the `CBC_ACCEPTANCE_ALLOWED_SIGNERS` repository variable.
The signature was made on 2026-12-09, with the review reference https://github.com/F1R3FLY-io/f1r3node-rust/pull/1315.
The maintainer signed the approval with their own key.

This package covers the `master` hotfix of pull request #1315.
crates.io yanked `serde`, `serde_core`, and `serde_derive` 1.0.229, and the hotfix updates them to 1.0.230.
The `casper-soak` harness depends on `serde`, so the harness dependency closure changed.

The cleanup source digests are the same as in `soak-cleanup-20261207-01`.
This package replaces `soak-cleanup-20261207-01`.

The control revision is `79d2336b721cb735dea44629f42b9863b13b9e4d`.
The harness binary was built on Linux with `cargo build --locked -p casper-soak` at that revision.
The unsigned approval and the signature stayed outside the worktree.
`scripts/cbc.sh accept-set` imported the signed approval.
After the import, `scripts/ci/check-soak-cleanup.sh` reported status `accepted` with 0 gaps.
