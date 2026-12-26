# Protocol 7 adoption

Claim ID `CLAIM-PROTOCOL-7-ADOPTION-001`.

The [startup adoption path](../../casper/src/rust/casper.rs) uses the header version of the approved block on a normal node launch.
The startup configuration has the order-then-execute flag clear before adoption.
It adopts legacy execution for version 1 and order-then-execute for version 7.
Any other version is rejected before the node enters the running state.

For protocol 7, the node adopts the lower of the chain's maximum phlo limit and the policy demand cap.
The proposer envelope limit comes from the resource policy, with a cap at the largest `u32` value.

The node reads the resource policy at the post-state of its last finalized block, as it reads the other chain parameters.
The state of the stored approved block is not a valid source, because the history GC can sweep that state before a restart.
A policy that the node cannot read stops the startup with an error.

The claim covers version dispatch and the limits supplied to the running node.
Genesis approval, activation authorization and resource policy decoding supply the validated inputs.
See the [verification package](../../formal/rocq/protocol7/README.md).
