# Acceptance provenance: soak-cleanup-20261203-01

One set approval of this package covers the 25 `CLAIM-SOAK-CLEANUP-001` artifacts and carries the principal `jltatbeach`.
The signature uses the ED25519 key `SHA256:x0VNUiWe2oa9bwUl6nySkpP26y/TwRZ2qMwefkVgjc8`.

This key is one of the `jltatbeach` keys in the `CBC_ACCEPTANCE_ALLOWED_SIGNERS` repository variable.
The signature was made on 2026-12-03, with the review reference https://github.com/F1R3FLY-io/f1r3node-rust/pull/1253.
The maintainer signed the approval with their own key.

This package replaces `soak-cleanup-20261202-01`.
Pull request #1253 changes `.github/workflows/merge-recovery-soak.yml`, a cleanup artifact.
The `ca-item` and `ca-release` gate soaks now run their integration preflight and capacity escalation at protocol 7.
The change does not alter the cleanup steps.

The harness binary was built on Linux with `cargo build --locked -p casper-soak`.
`scripts/ci/soak-cleanup-kit.sh` made the kit, and `scripts/ci/soak-cleanup-import.sh` imported the signed approval.
The unsigned approval and the kit stayed outside the worktree.
After the import, `scripts/ci/check-soak-cleanup.sh` reported status `accepted` with 0 gaps.
