# Acceptance provenance: soak-cleanup-20261202-01

One set approval of this package covers the 25 `CLAIM-SOAK-CLEANUP-001` artifacts and carries the principal `jltatbeach`.
The signature uses the ED25519 key `SHA256:x0VNUiWe2oa9bwUl6nySkpP26y/TwRZ2qMwefkVgjc8`.

This key is one of the `jltatbeach` keys in the `CBC_ACCEPTANCE_ALLOWED_SIGNERS` repository variable.
The signature was made on 2026-12-02, with the review reference https://github.com/F1R3FLY-io/f1r3node-rust/pull/1242.
The maintainer signed the approval with their own key.

This package replaces `soak-cleanup-20261201-03`.
Pull request #1242 updates `pin-project-lite` from 0.2.17 to 0.2.19 in `Cargo.lock`, because crates.io yanked 0.2.17.
The crate is in the dependency closure of the `casper-soak` harness, so the earlier package no longer binds the current lock closure.

The harness binary was built on Linux with `cargo build --locked -p casper-soak` against the updated `Cargo.lock`.
`scripts/ci/soak-cleanup-kit.sh` made the kit, and `scripts/ci/soak-cleanup-import.sh` imported the signed approval.
The unsigned approval and the kit stayed outside the worktree.
After the import, `scripts/ci/check-soak-cleanup.sh` reported status `accepted` with 0 gaps.
