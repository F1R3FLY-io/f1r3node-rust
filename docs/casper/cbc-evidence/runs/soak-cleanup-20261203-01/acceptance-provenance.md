# Acceptance provenance: soak-cleanup-20261203-01

One set approval of this package covers the 25 `CLAIM-SOAK-CLEANUP-001` artifacts and carries the principal `jltatbeach`.
The signature uses the ED25519 key `SHA256:x0VNUiWe2oa9bwUl6nySkpP26y/TwRZ2qMwefkVgjc8`.

This key is one of the `jltatbeach` keys in the `CBC_ACCEPTANCE_ALLOWED_SIGNERS` repository variable.
The signature was made on 2026-12-03, with the review reference https://github.com/F1R3FLY-io/f1r3node-rust/pull/1242.
The maintainer signed the approval with their own key.

This package replaces `soak-cleanup-20261201-04` and `soak-cleanup-20261202-01`.
The merge of `master` into `dev` (`c85cecc6c7`) brought the `pin-project-lite` 0.2.19 update of pull request #1242 into `dev`.
The merged tree has the cleanup sources of `soak-cleanup-20261201-04` and the harness lock closure of `soak-cleanup-20261202-01`, so neither package binds it.
The merge of `dev` into `ca-canary` (`739933ab90`) has the same 72 cleanup sources and the same lock closure.
This package binds both trees.

The harness binary was built on Linux with `cargo build --locked -p casper-soak` against the merged `Cargo.lock`.
`scripts/ci/soak-cleanup-kit.sh` made the kit, and `scripts/ci/soak-cleanup-import.sh` imported the signed approval.
The unsigned approval and the kit stayed outside the worktree.
After the import, `scripts/ci/check-soak-cleanup.sh` reported status `accepted` with 0 gaps.
