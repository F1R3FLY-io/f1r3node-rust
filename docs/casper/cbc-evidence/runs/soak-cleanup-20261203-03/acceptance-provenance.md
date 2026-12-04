# Acceptance provenance: soak-cleanup-20261203-03

One set approval of this package covers the 25 `CLAIM-SOAK-CLEANUP-001` artifacts and carries the principal `jltatbeach`.
The signature uses the ED25519 key `SHA256:x0VNUiWe2oa9bwUl6nySkpP26y/TwRZ2qMwefkVgjc8`.

This key is one of the `jltatbeach` keys in the `CBC_ACCEPTANCE_ALLOWED_SIGNERS` repository variable.
The signature was made on 2026-12-03, with the review reference https://github.com/F1R3FLY-io/f1r3node-rust/pull/1253.
The maintainer signed the approval with their own key.

This package replaces `soak-cleanup-20261203-01` and `soak-cleanup-20261203-02`.
Pull request #1253 merged the branch of pull request #1250 at commit `5deefbc916`.
Pull request #1253 changes `.github/workflows/merge-recovery-soak.yml`, and pull request #1250 changes `scripts/casper-soak/src/profiles/slashing.rs`.
Both files are cleanup sources, and each earlier package covers only one of the changes.
This package covers the merged tree.

The harness binary was built on Linux with `cargo build --locked -p casper-soak` at commit `5deefbc916`.
The ledgers record commit `9c006e0a12`, which differs from `5deefbc916` only in `docs/ToDos.md`.
`scripts/ci/soak-cleanup-kit.sh` made the kit, and `scripts/ci/soak-cleanup-import.sh` imported the signed approval.
The unsigned approval and the kit stayed outside the worktree.
After the import, `scripts/ci/check-soak-cleanup.sh` reported status `accepted` with 0 gaps.
