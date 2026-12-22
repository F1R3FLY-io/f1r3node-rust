# Protocol 7 execution boundaries

Claim ID `CLAIM-PROTOCOL-7-EXECUTION-BOUNDARIES-001`.

The decision functions in the [verification package](../../formal/rocq/protocol7/README.md)
preserve these boundaries:

- Protocol 7 exploratory evaluation retains stored origins. Protocol 1 keeps its previous configuration.
- A fresh executor is anchored at the chain's actual genesis. An approved block is not presumed executed at its body's earlier attested root.
- A checkpoint import accepts only the root that the approved block attests. It accepts a block window only when the window reaches each height at which a pending deploy could already have run.
- Restore accepts the approved execution checkpoint only when canonical execution has the same target and root. A report returns only after canonical replay validates its record and root.
- A void block cannot produce a successful deploy report, even if an individual user phase completed before close failed.
- A historical report uses only prior deploy dispositions before its canonical position and within the computed lifespan bound.

The decision proofs use unbounded integers for identities, roots, and positions.
They trust validated chain identity, canonical executor records, the replay
implementation, and runtime seal handling. They do not prove those dependencies
or network availability. An import also trusts the positions and roots that the
bootstrap sends, after the checks in the
[design](../designs/protocol-7-execution-repairs.md#3-restore-execution-without-moving-the-lfb). The Rust regressions exercise the dependencies through
the affected paths. Maintainer review of this new claim remains pending.

See [implementation and verification evidence](../cbc-evidence/protocol-7-execution-repairs.md).
