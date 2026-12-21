# Note for Session Q: when the committed amount changes within a block

Question: when does the committed amount read in
`casper/src/rust/v6/surface.rs` change within a block? Asked to class
"remember a wallet's funding limit per deploy".

Answer, by reading `surface.rs`, `gate.rs` and `executor.rs` at opt-S
`ba373819`: after the gate has run, never.

1. The committed amounts are a `CommitmentTable`. Its only mutator is
   `CommitmentTable::add`, which is private to `gate.rs` and is called in one
   place: `Gate` adds an admitted envelope's commitments, envelope by
   envelope in block order, inside `gate_block`.
2. `gate_block` finishes before any envelope runs. `execute_held`
   (`executor.rs:629`) and `replay_held` (`:717`) then clone the finished
   table into a `BlockPurses`. `BlockPurses::held` is a private field with
   no method that changes it.
3. `BlockPurses::free(purse)` is the wallet's balance less
   `held.committed(wallet)`. The balance is read from the pre-state root on
   first use and kept in `balances` for the life of the `BlockPurses`; a
   failed read is kept as a failure. Runs do not write to it.
4. `EnvelopeFunding::limit(wallet)` is `free(wallet) / runs`, with `runs`
   the number of admitted runs of the block, fixed when the funding is made.

So during the user phase of one block, `limit(wallet)` is one number per
wallet for every envelope and every call: it does not differ between
deploys, and it does not move as runs draw on the wallet. What a run has
drawn is kept elsewhere (the meter's holds), not here.

The close is a second phase with its own objects: `close_gate`
(`executor.rs:927`) builds a new `BlockPurses` from the same table and the
same pre-state root, and `CloseFunding::limit(wallet)` is `free(wallet)`
less what the runs drew, summed once when `CloseFunding` is made. It too is
constant for the whole close.

## Class

Remembering `limit(wallet)` per deploy is class 1: the remembered number
cannot differ from a fresh one. It could be remembered per block per phase,
not only per deploy. The one thing to keep is the failure case: a wallet
whose balance cannot be read has limit 0 for the whole block, and a memory
must give 0 as well.

What each call costs now, by reading: the wallet's channel id is derived,
one mutex is taken, one map is asked with a cloned key, and the table is
asked once.

Not run.
