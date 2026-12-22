# Protocol 7 state reads

Claim ID `CLAIM-PROTOCOL-7-STATE-READ-001`.

For a held, validated protocol 7 block with available state, the [Block API](../../casper/src/rust/api/block_api.rs) reads data and continuations for the requested names at the block's attested root.
The block can carry an empty deploy log.
A protocol 7 block carries an empty pre-state hash, and its post-state hash is the attested root.
For a protocol 7 block, `proto_util::pre_state_hash` selects the post-state hash, so a read at the pre-state uses the attested root.
Protocol 1 retains its log filter. It reads the selected pre-state or post-state root for a matching log.

The property applies to any name and any valid attested root.
The trusted inputs are the [validated block format](../../casper/src/rust/v6/validity.rs) and the runtime's lookup at the supplied root.
The claim covers the root and read decision, with binding tests at the public Block API.
See the [verification package](../../formal/rocq/protocol7/README.md).
