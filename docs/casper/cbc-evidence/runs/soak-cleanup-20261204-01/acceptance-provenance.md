# Acceptance provenance: soak-cleanup-20261204-01

One set approval of this package covers the 25 `CLAIM-SOAK-CLEANUP-001` artifacts and carries the principal `jltatbeach`.
The signature uses the ED25519 key `SHA256:x0VNUiWe2oa9bwUl6nySkpP26y/TwRZ2qMwefkVgjc8`.

This key is one of the `jltatbeach` keys in the `CBC_ACCEPTANCE_ALLOWED_SIGNERS` repository variable.
The signature was made on 2026-12-05, with the review reference https://github.com/F1R3FLY-io/f1r3node-rust/pull/876.
The maintainer signed the approval with their own key.

This package covers the merge of `master` into `ci/depin-runner-provider`, a branch that follows `dev`.
It replaces `soak-cleanup-20261203-02` from `master` (pull request #1250) and `soak-cleanup-20261203-01` from `dev`.
Neither package covered the merged tree.
The merged tree has the CbC runtime `e65d5a4` and the batch status check in `scripts/ci/check-soak-cleanup.sh` from `dev`.
It also has the slashing profile changes of pull request #1250 from `master`.

The control revision is `b2569c4db6e0a453116cb9fbd66c7a3eb3ddd871`.
The harness binary was built on Linux with `cargo build --locked -p casper-soak` at that revision.
The unsigned approval and the kit stayed outside the worktree.
`scripts/cbc.sh accept-set` imported the signed approval.
After the import, `scripts/ci/check-soak-cleanup.sh` reported status `accepted` with 0 gaps.
