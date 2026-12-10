# Acceptance provenance: soak-cleanup-20261203-02

One set approval of this package covers the 25 `CLAIM-SOAK-CLEANUP-001` artifacts and carries the principal `jltatbeach`.
The signature uses the ED25519 key `SHA256:x0VNUiWe2oa9bwUl6nySkpP26y/TwRZ2qMwefkVgjc8`.

This key is one of the `jltatbeach` keys in the `CBC_ACCEPTANCE_ALLOWED_SIGNERS` repository variable.
The signature was made on 2026-12-03, with the review reference https://github.com/F1R3FLY-io/f1r3node-rust/pull/1250.
The maintainer signed the approval with their own key.

This package replaces `soak-cleanup-20261202-01` on the branch of pull request #1250.
Pull request #1250 changes `scripts/casper-soak/src/profiles/slashing.rs`, which is a cleanup source.
The change adds the `epoch_committee_exclusion` profile family and the committee check fixes from the pull request review.
The other 71 cleanup sources and the harness lock closure are the same as in `soak-cleanup-20261202-01`.

The control revision is `e657df5100926aebac2a02cd5c09d9b4e5998805`.
The harness binary was built on Linux with `cargo build --locked -p casper-soak` at that revision.
`scripts/ci/soak-cleanup-kit.sh` made the kit, and `scripts/ci/soak-cleanup-import.sh` imported the signed approval.
The unsigned approval and the kit stayed outside the worktree.
After the import, `scripts/ci/check-soak-cleanup.sh` reported status `accepted` with 0 gaps.
