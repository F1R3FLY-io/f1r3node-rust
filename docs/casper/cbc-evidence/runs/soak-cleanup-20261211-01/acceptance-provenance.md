# Acceptance provenance: soak-cleanup-20261211-01

One set approval of this package covers the 25 `CLAIM-SOAK-CLEANUP-001` artifacts and carries the principal `jltatbeach`.
The signature uses the ED25519 key `SHA256:x0VNUiWe2oa9bwUl6nySkpP26y/TwRZ2qMwefkVgjc8`.

This key is one of the `jltatbeach` keys in the local allowed-signers file that `cbc.acceptanceAllowedSigners` names.
The signature was made on 2026-12-11, with the review reference https://github.com/F1R3FLY-io/f1r3node-rust/pull/1343.
The maintainer signed the approval with their own key.

This package covers the `master` hotfix of pull request #1343.
The hotfix pins the "Upload checkpoint" step of `.github/actions/soak-segment/action.yml` to the full commit SHA of `actions/upload-artifact` v4.6.2.
That file is a cleanup source, so its digest changed.

The other cleanup source digests, the harness binary digest, and the lock closure digest are the same as in `soak-cleanup-20261208-01`.
This package replaces `soak-cleanup-20261208-01`.

The control revision is `58452a2cdb359d78e7d9e25016422a446cbe893c`.
The harness binary was built on Linux with `cargo build --locked -p casper-soak` at that revision.
The unsigned approval and the signature stayed outside the worktree.
`scripts/cbc.sh accept-set` imported the signed approval.
After the import, `scripts/ci/check-soak-cleanup.sh` reported status `accepted` with 0 gaps.

`admission-accepted.json` retains that result for the 25 artifacts, from a run at control revision `0f24c29977`.
`status.json` retains the earlier diagnostic from the record run, which started outside the worktree root.
