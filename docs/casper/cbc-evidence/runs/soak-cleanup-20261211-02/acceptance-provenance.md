# Acceptance provenance: soak-cleanup-20261211-02

One set approval of this package covers the 25 `CLAIM-SOAK-CLEANUP-001` artifacts and carries the principal `jltatbeach`.
The signature uses the ED25519 key `SHA256:x0VNUiWe2oa9bwUl6nySkpP26y/TwRZ2qMwefkVgjc8`.

This key is one of the `jltatbeach` keys in the local allowed-signers file that `cbc.acceptanceAllowedSigners` names.
The signature was made on 2026-12-12 (UTC), with the review reference https://github.com/F1R3FLY-io/f1r3node-rust/pull/1352.
The maintainer signed the approval with their own key.

This package covers three changed cleanup artifacts.
`scripts/cbc-runtime.lock.json` pins CbC runtime revision `2cfd9faff91e021e1ac3c754278c3ead15973468` and adds `cbc-history-prune.py`.
`scripts/ci/install-cbc-runtime.sh` requires the new file.
`scripts/ci/verify-soak-cleanup.sh` removes `model.json` and `regressions.json` after it writes `report.json`, because the report contains both.

The other cleanup source digests, the harness binary digest, and the lock closure digest are the same as in `soak-cleanup-20261211-01`.
This package replaces `soak-cleanup-20261211-01`.

The control revision of the record run is `024f8868bf44b89ddd5899412e8d1a86bd3bb47b`, with the three changes in the working tree.
Commit `8f85538cb4` contains those changes and this package.
The unsigned approval and the signature stayed outside the worktree.
`scripts/cbc.sh accept-set` imported the signed approval with `CBC_HISTORY_PRUNE=off`.

After the import, `scripts/ci/check-soak-cleanup.sh` reported status `accepted` with 0 gaps at control revision `8f85538cb4`.
This package does not retain a copy of that result. The gate gives the same result from the committed files.
`status.json` retains the earlier diagnostic from the record run, which started outside the worktree root.
