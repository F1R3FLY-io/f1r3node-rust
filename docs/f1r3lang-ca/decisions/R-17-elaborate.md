# R-17-elaborate decisions

Base: `f1r3lang-ca/integration` at `0aa713c0`, after the merge of
R-16-unwind. Session R. For review by Session S; Session D merges.

This file cites no Glossary anchors. The STE Check and the reference
checker were not run.

## The gap

`elaborate::within` set the thread's elaboration (the seal origin, the
deployer, whether to elaborate), ran a closure, and put the old value back
after it. It did not restore on unwind. `source_to_adt_elaborated` and
`source_to_adt_explicit` call the parser inside it, so a parser panic
(inherited bugs RR-01, RR-02, CA-21) left the panicking deploy's
elaboration on the thread, with `pass` set. It is the defect of
R-16-unwind in the cost-accounting compiler, and it is not behind the
f1r3lang feature.

## What was built

One guard in `elaborate::within` whose `Drop` puts the previous
elaboration back. Nothing else in the file is changed.

## Where the stranded state is reached: run, not read

A casper test node, one thread, the two panicking sources.

| path | panics | elaboration left on the thread |
|---|---|---|
| `BlockExecutor::execute` on a block that holds the deploy | yes | **no** |
| `RuntimeManager::compute_state` (play, seals not recorded) | yes | **no** |
| the test node's proposer, `add_block_from_deploys` | no | **no** |
| `RuntimeManager::compute_state_gated` with a `SystemGate` and the deploy as a user deploy | yes | **yes**: `pass` set, one signer |
| interpreter: `set_deploy_data`, then `evaluate`, with seal records on | yes | **yes**: Alice's origin, `pass` set |

**Block execution of a deploy does not strand it on the unfixed code.**
Every entry of the v6 executor reads the gate first (`gate_inputs` in
`execute_held`, `replay_held` and `void_before_runs`), and the gate
compiles every deploy plainly. The plain compile parses the same source,
so the panic comes there, before any elaborated compile and outside
`elaborate::within`. The play that does not record seals never elaborates.
The executor's own calls of the gated play pass no user deploys (read:
`executor.rs`, the two `compute_state_gated` call sites).

The state is reached only where an elaborated compile is the first compile
of the source: the interpreter with seal records on, and the gated play
when it is given a user deploy. Both are public interfaces. No caller in
the node does the second today.

The replay entries of the executor were read, not run.

## What a later compile on the thread does with it: run

Unfixed code, after the gated play of a panicking deploy, same thread,
state root of genesis, a good deploy `@"r17"!(1)`:

| | before the panic | after it |
|---|---|---|
| admission of the good deploy | admitted | admitted |
| gate entry of the good deploy (delta, admitted) | 90,000, false | **0**, false |
| exploratory deploy `new return in { return!(1) }` | 1 result | **refused** |
| play of the good deploy (`compute_state`) | not failed, cost 107 | **error** |
| the proposer, a block of the good deploy | built, cost 107 | **error** |

The three refusals are the same: `an elaborated seal is refused: it names
a signer by index outside the origin that wrote it`. The play and the
proposer report it as `SystemRuntimeError(UnexpectedSystemErrors(..))`.
The gate entries are refused for funds in this harness before and after
(the deployer's wallet is not funded for the gate); the committed delta is
what differs.

Interpreter level, unfixed code, after Alice's deploy panics:

| | before | after |
|---|---|---|
| a plain compile of `@"plain"!(1)` | no sealed term | **one sealed term, the deployment seal of Alice's origin** |
| plain source run under Bob's deploy data | runs, cost 131 | **refused** (signer by index outside the origin) |
| plain source run under empty deploy data | runs, cost 137 | **refused** (a term from a deployment runs outside every seal) |
| plain source run under Alice's own deploy data (same envelope) | runs, cost 137 | runs, cost 137, **as Alice's elaborated deployment** |
| Bob's own deploy, compiled with elaboration | runs, cost 113 | runs, cost 113 |

## The wrong-deployer consequence

**It does not happen in the sense feared.** Nothing ran or was charged
under a deployer other than the one whose deploy data was set.

- `Elaboration::deployer` is read by no code (searched `rholang/src`).
  What a stale elaboration carries into a later compile is its origin
  (envelope, signers, price, limit) and `pass`.
- A later *elaborated* compile replaces the stale value, so another user's
  deploy is compiled and run as its own. Run: Bob's deploy is the same
  before and after.
- A later *plain* compile is wrapped in the stale deployment seal. When it
  is run, the reducer checks the seal's origin against the running record
  and refuses it under any other deploy data or under none. Run.
- It runs only under the deploy data of the very envelope that panicked.
  That is the one case where a plain source runs as a user's deployment.
  I found no path in the node that keeps a panicked envelope's deploy data
  and then runs plain source on the same runtime; this last part is read,
  not run.

**What does happen is refusal, and a wrong gate reading.** On a thread
left in this state, plain source does not run: exploratory deploys, the
play and the proposer all fail until the thread ends, and the gate commits
0 for a deploy where it commits the full limit on a clean thread. That is
a stopped thread, not a wrong payer. On the unfixed code no path of the
node reaches the state; the guard closes it for the two interfaces that
do.

## Tests

- `rholang/tests/elaboration_unwind_spec.rs` (builds with and without the
  feature)
  - `a_caught_panic_in_an_elaborated_compile_leaves_no_elaboration_on_the_thread`:
    the interpreter table above, every row equal before and after.
  - `a_panic_inside_within_restores_the_previous_elaboration`: the
    function directly, nested.
- `casper/tests/batch1/elaboration_unwind_spec.rs`, registered in
  `casper/tests/batch1/mod.rs`:
  `a_panicking_deploy_leaves_no_elaboration_for_later_compiles_on_the_thread`.
  It pins the first three rows of the path table (they hold before and
  after the change) and asserts the casper table, every row equal before
  and after the gated play.

The two interpreter tests and the casper test fail without the guard and
pass with it.

Run with the guard, feature `f1r3lang-ddl`: `elaboration_unwind_spec` (2),
`elaboration_spec` (9, 1 ignored), `cost_syntax_spec` (4),
`hash_seal_spec` (11), `seal_wiring_spec` (9),
`sealed_comm_admission_spec` (4), `sealed_continuation_spec` (8),
`seal_record_spec` (20), `guard_seal_spec` (17), `f1r3lang_unwind_spec`
(2); the 42 unit tests of the `rholang` library whose names match
`cost_accounting`, `seal` or `elabor`; in the casper crate
(`RUST_MIN_STACK=8388608`, `--test mod`) the new test, R-16's test, the 16
tests of `v6::forms_spec`, and
`direct_deploy_refuses_a_term_the_parser_panics_on_without_persisting_it`
(19 in all). With the feature off: `elaboration_unwind_spec` and
`elaboration_spec`.

These ran on the tree of `22b1b667` plus this change. Integration at
`0aa713c0` differs from `22b1b667` in two decision records and
`rholang/tests/f1r3lang_oslf.rs` only, and nothing was run again after the
fast-forward. No other casper test and no node test was run.

## Not done

- No change to the parser, the gate, admission or the executor.
- The four thread-locals listed in R-16-unwind that only a panic in
  normalization could strand are unchanged.
- No test of the executor's replay entries with a panicking deploy.
- No test of the gate with a funded wallet.
