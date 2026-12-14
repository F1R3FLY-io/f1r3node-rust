# Acceptance provenance: soak-cleanup-20261207-01

One set approval of this package covers the 25 `CLAIM-SOAK-CLEANUP-001` artifacts and carries the principal `jltatbeach`.
The signature uses the ED25519 key `SHA256:x0VNUiWe2oa9bwUl6nySkpP26y/TwRZ2qMwefkVgjc8`.

This key is one of the `jltatbeach` keys in the `CBC_ACCEPTANCE_ALLOWED_SIGNERS` repository variable.
The signature was made on 2026-12-07, with the review reference https://github.com/F1R3FLY-io/f1r3node-rust/pull/1284.
The maintainer signed the approval with their own key.

This package covers the `master` hotfix of pull request #1284.
The hotfix updates `serde_json` from 1.0.151 to 1.0.157 for RUSTSEC-2026-0649 and RUSTSEC-2026-0650.
The `casper-soak` harness depends on `serde_json`, so the harness dependency closure changed.

The cleanup source digests are the same as in `soak-cleanup-20261204-01`.
This package replaces `soak-cleanup-20261204-01`.

The control revision is `3616d8c811c01b4a5c13c451ceea2614bac4e24b`.
The harness binary was built on Linux with `cargo build --locked -p casper-soak` at that revision.
The unsigned approval and the signature stayed outside the worktree.
`scripts/cbc.sh accept-set` imported the signed approval.
After the import, `scripts/ci/check-soak-cleanup.sh` reported status `accepted` with 0 gaps.
