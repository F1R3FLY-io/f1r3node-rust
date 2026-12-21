# End-to-end test at the casper level

Branch `f1r3lang-ca/E2E`, cut from `f1r3lang-ca/integration` at `f8cb7e2`.
This log cites no Glossary anchors. The STE Check and the reference checker
were not run.

## 1. The test

`casper/tests/batch1/f1r3lang_end_to_end_spec.rs`, with the `f1r3lang-ddl`
feature. A network of two validators from the test harness.

- Block 1: one deploy installs the theory `Lambda` through
  `rho:f1r3lang:theory:install`. `Lambda` has a binder:
  `Lam . ^x.b:[Term -> Term]`.
- Block 2: one deploy declares three channels at `Lambda`, sends the term
  `((lam x. x) (lam p. (lam q. p)))`, and receives it with the pattern
  `(${f} ${a})`. Two more receives match `f` and `a` against patterns that
  are written with other bound names.
- Validator 0 proposes each block. Validator 1 receives it, validates it,
  which replays it, and adds it to its DAG.
- For each validator the test then reads the state: the theory is bound
  after block 1 and not before; the receive fired; `f` matches `(lam y. y)`;
  `a` matches `(lam a. (lam b. a))` and does not match `(lam a. (lam b. b))`.
- For each validator the test also calls `replay_compute_state` on each
  block and requires the block's post state. That call fails on a cost that
  differs from the recorded one.

No stand-in theory and no entry point made for tests: the deploys are signed
and go through `Casper::deploy`, block creation and block validation.

## 2. A change the test needed: admission

Before the change the program deploy never reached a block. Deploy admission
(`block_admission.rs`) compiles the term to see that it parses. The compiler
alone refuses a typed channel and a term ("not yet checked"), because only
the runtime has the installed theories. Admission reported that as a parsing
error and dropped the deploy.

With the `f1r3lang-ddl` feature, admission now admits a deploy that the
compiler refuses with `TypedChannelNotYetChecked` or
`ForeignTermNotYetChecked`. Both come after the sort check, so admission
still applies the sort check. The theory check runs when the deploy executes.
Without the feature, admission is unchanged.

This is a mempool rule, not a validation rule: a block is valid or not as
before. It is logged here because Session A owns the theory check.

## 3. Each validator has its own tuple space store

The harness can give each validator its own store: `ShardOverrides` has
`own_rspace`, which copies the genesis tuple space into a new scope for each
node. The test now builds its network with it. Validator 1 therefore holds the
installed theory and the program's data only because it replayed the blocks
into its own store. The test asserts the separation. The proposer makes block 1 and adds it to
itself only. The proposer then reads the state after block 1, and the same
read on validator 1 must fail, because validator 1's store does not hold that
state. Only then does validator 1 take the block. With `own_rspace` set to
false the assertion fails (run once to check, then restored).

## 4. What the test does not show

- The parser, the block store and the transport are those of the harness, in
  one process.
- The parser image cache of the theory check is one for the process, so both
  validators use the same cache.
- One proposer. No merge of parallel blocks; that is in
  `merging/f1r3lang_theory_install_spec.rs`.
- No where clause and no modal condition.

## 4a. The same program under the v6 executor, with a second named wallet

`on_the_v6_executor::a_program_with_binder_terms_sealed_with_a_second_wallet_runs_and_replays`
is in the same file. It does not use the casper test network. It uses the v6
`EnvelopeExecutor` on a protocol 7 genesis, as the tests in `casper/tests/v6`
do, with its own copy of their small rig.

- Block 1 installs `Lambda`. The block is admitted, runs, binds the theory,
  and replays to the same root.
- Block 2 runs the program. Its send of the term and its receive by the term
  pattern stand in a region sealed by the deployer and a cosigner,
  `{% .. %}[d (*) c]`. The three later receives are outside the seal.
- The test requires: the gate admits the deploy and commits both wallets; the
  run does not fail and merges; the four channels hold what the casper test
  requires of them, the match up to renaming of bound variables included; the
  cosigner's wallet is charged and its balance falls by exactly that charge;
  the settlement is balanced; replay gives the same root and the same
  settlement.

The gate reads the deploy from its skeleton (Session A, `G-1.md`). The seal
`[d (*) c]` is the form G-1's own shard test uses with a theory that has no
binder; this test adds the binder theory and the read-back of the results.
A second test,
`a_program_with_binder_terms_sealed_by_the_cosigner_alone_runs_and_replays`,
runs the same blocks and the same requirements with the region sealed `[c]`.
A third test,
`a_where_condition_of_the_generated_logic_under_a_seal_guards_and_charges_the_seal`,
uses Session A's membrane lowering. Block 1 installs `RegexNullable`, the
theory of `rholang/tests/f1r3lang_oslf/regex_nullable.theory`, because
`Lambda` has no rewrites and so no modal condition to state. Block 2 has two
receives, each under `where {% c matches (<|..|> ..) %}[t1]` with t1 the
cosigner, one sent the pattern `.` and one sent `.*`. The test requires: the
deploy is admitted, runs and merges; the receive sent `.*` fires and the one
sent `.` does not; there are two guard-charge records, none starved; the
cosigner's wallet is debited exactly the sum of their phlo, at price 1, and
its balance falls by that; replay gives the same root and settlement.

The test also requires that the gate commits the deployer's wallet and does
not commit the cosigner's: the gate does not read a guard's seal (`G-1.md`,
rule 4), though that wallet pays for the checks.

## 5. The casper tests, run by hand

These branches have no CI, so the suites are run by hand before hand-off.

### 5.1 What was run before the merge

The admission change was run against the casper unit tests (1,050 passed) and
the casper integration tests whose names contain `deploy`, `admission` or
`admit` (244 selected, 241 passed, 3 ignored in the source), at `0186531`.
The manager accepted this for the merge into `f1r3lang-ca/integration`.

### 5.2 The rest, in ten batches

At integration `1d177f1` the casper integration test binary has 1,513 tests.
245 have `deploy`, `admission` or `admit` in their names. The other 1,268 are
split by module into ten batches. Each test is in exactly one batch.

| Batch | Tests | Pattern on the test name |
| --- | --- | --- |
| B1 | 146 | `^(add_block\|api\|batch1\|blocks\|compute_parents_post_state_regression_spec\|differential\|helper)::` |
| B2 | 103 | `^(merging\|multi_node\|fork_choice\|finalized_floor)::` |
| B3 | 137 | `^batch2::` |
| B4 | 159 | `^engine::` |
| B5 | 141 | `^v6::` |
| B6 | 133 | `^util::` |
| B7 | 121 | `^genesis::` |
| B8 | 126 | `^slashing::[a-h]` |
| B9 | 104 | `^slashing::[i-p]` |
| B10 | 98 | `^slashing::[q-z]` |

To run a batch again, build the binary with the feature on, list its tests,
drop the 245, keep the names the pattern matches, and run exactly those:

```bash
cargo test --locked -p casper --features f1r3lang-ddl --test mod --no-run
cd casper
BIN=<the mod-* test binary that cargo names>
$BIN --list | grep ': test$' | sed 's/: test$//' \
  | grep -vE 'deploy|admission|admit' | grep -E "$PATTERN" > names.txt
RUST_MIN_STACK=8388608 $BIN --test-threads=2 --exact $(cat names.txt)
```

`RUST_MIN_STACK=8388608` is the value the repository's cargo configuration
sets; a test binary run directly does not get it. The run is from `casper/`,
as cargo runs it. On two cores a batch takes about 70 minutes.

### 5.3 Results

| Batch | Passed | Failed | Ignored | Time |
| --- | --- | --- | --- | --- |
| B1 | 146 | 0 | 0 | 72 min |
| B2 | 99 | 1 | 3 | 31 min |
| B3 | 132 | 0 | 5 | 85 min |

The three tests ignored in B2 are perf benchmarks, and the five ignored in B3
are diagnostics, soaks and one heavy build test. All are ignored in the source.

These batches are for finding real failures early. The sign-off run is on
Meredith's machine. Integration moved past `1d177f1` while the batches ran;
the batches stay on the `1d177f1` build.

### 5.3a Restart at a later head

Integration moved while B1 to B3 ran, so the batches are run again on a build
of a later head, `v6` and `util` first. The patterns of 5.2 are unchanged; the
number of tests in a batch can differ, because the head has more tests. The
results on `1d177f1` above stand as early evidence.

| Batch | Commit | Passed | Failed | Ignored | Time |
| --- | --- | --- | --- | --- | --- |
| B5 (v6) | `0fe7a26` | 140 | 0 | 9 | 24 min |
| B6 (util) | `0fe7a26` | 130 | 0 | 3 | 17 min |
| B4 (engine) | `0fe7a26` | 159 | 0 | 0 | 13 min |
| B7 (genesis) | `0fe7a26` | 120 | 1 | 0 | 35 min |
| B8 (slashing a to h) | `0fe7a26` | 126 | 0 | 0 | 17 min |
| B9 (slashing i to p) | `0fe7a26` | 104 | 0 | 0 | 17 min |
| B10 (slashing q to z) | `0fe7a26` | 98 | 0 | 0 | 2 min |

| B2 | `388e7ed` | 99 | 1 | 3 | 26 min |
| Deploy/admission set | `388e7ed` | 243 | 0 | 3 | 41 min |
| B1 | `388e7ed` | 149 | 0 | 0 | 65 min |
| B3 | `388e7ed` | 132 | 0 | 5 | 81 min, in two runs |

B3 was stopped by this workspace's two-hour limit on a background command
after 105 of its 137 tests. The other 32 were run on their own, by name, on the
same build.

So every casper integration test has been run once on `0fe7a26` or `388e7ed`:
1,525 tests at `388e7ed`, of which B4 to B10 (890) were run at `0fe7a26` and
not again. Two failures, both timeouts (5.4).

### 5.3b The other suites, at `388e7ed`

| Suite | Command | Passed | Failed | Ignored |
| --- | --- | --- | --- | --- |
| Node crate, feature on | `cargo test --locked -p node --features f1r3lang-ddl --no-fail-fast` | 588 | 0 | 1 |
| Casper unit tests, feature off | `cargo test --locked -p casper --lib` | 1,054 | 0 | 1 |
| Workspace check, feature off | `cargo check --locked --workspace` | exit 0, no warnings | | |

The node crate's tests are its 518 unit tests and 12 integration test files.

B1, B2, B3 and the deploy/admission set were not run at `0fe7a26`. They are
run at `388e7ed`, which has Session A's membrane merge. The deploy/admission
set is the 246 tests whose names contain `deploy`, `admission` or `admit`. The
one failure in B2 is the `protocol_7` timeout of 5.4, at the same line.

At `0fe7a26` the binary has 1,523 tests; 1,277 are outside the
deploy/admission set, which was not run again at this head. The ignored tests
are measurements and perf runs, ignored in the source. No test with a where
guard failed replay: Session C's replay walk is in this head.

### 5.3c The candidate, integration `6b5996f4`

The canary is merged into this head. Its binary has 1,532 casper integration
tests: 247 in the deploy/admission set and 1,285 in the ten batches. Each
background run is kept under two hours, so B3 is run as its first 70 names
and its other 67.

| Batch | Commit | Passed | Failed | Ignored | Time |
| --- | --- | --- | --- | --- | --- |
| B2 | `6b5996f4` | 100 | 1 | 3 | 28 min |
| Deploy/admission set | `6b5996f4` | 244 | 0 | 3 | 45 min |
| B1 | `6b5996f4` | 152 | 0 | 0 | 69 min |
| B3 | `6b5996f4` | 132 | 0 | 5 | 77 min, in two runs |

The one failure in B2 is the `protocol_7` timeout of 5.4, at the same line.
Not yet run at this head: the node crate, and B4 to B10.

### 5.3d The candidate, integration `1042c560`

Run 2026-12-20. The binary has 1,532 casper integration tests. B1 to B3 and
the deploy/admission set were not repeated at this head, by the manager's
order. `f00523f55`, the later head, adds one document to `1042c560` and no
code (`git diff --stat`: one file under `docs/`); nothing was run again there.

| Suite | Commit | Passed | Failed | Ignored |
| --- | --- | --- | --- | --- |
| Node crate, feature on (13 test binaries) | `1042c560` | 590 | 0 | 1 |
| B4 engine | `1042c560` | 161 | 0 | 0 |
| B5 v6 | `1042c560` | 140 | 0 | 9 |
| B6 util | `1042c560` | 130 | 0 | 3 |
| B7 genesis | `1042c560` | 120 | 1 | 0 |
| B8 slashing a to h | `1042c560` | 126 | 0 | 0 |
| B9 slashing i to p | `1042c560` | 104 | 0 | 0 |
| B10 slashing q to z | `1042c560` | 98 | 0 | 0 |

The one failure in B7 is the `tree_hash_map_spec` timeout of 5.4, at the
same line with the same message. Run alone at this head it passes.

For about 15 seconds the end of B4 and the start of B7 ran together, by my
mistake in starting them. B7 was stopped and started again after B4 ended;
the B7 row is that second, whole run. B4 passed.

### 5.4 Failures that are timeouts: to confirm on a faster machine

A test that fails by passing its own time limit in this workspace (two cores,
debug build) goes here, with the command to run it. Any other failure is
checked once on base `8c96f71`.

| Batch | Test | Where it stops | Status |
| --- | --- | --- | --- |
| B2 | `multi_node::v6_order_then_execute::protocol_7_exposes_attested_data_continuations_and_a_completed_verdict` | `casper/tests/multi_node/v6_order_then_execute.rs:389`: a round's propose and broadcast passes the test's 10-second limit | Fails here 5 of 5, feature on and off. Meredith ran it on base `8c96f71` on her machine: it passes, in 23.6 seconds. Not yet run on her machine at the integration head. |

| B7 at `0fe7a26` | `genesis::contracts::tree_hash_map_spec::tree_hash_map_spec` | `casper/tests/genesis/contracts/tree_hash_map_spec.rs:32`: "Timeout of 60s expired in phase 'eval-test-source'" | Failed once in the batch, beside another test. Passes alone here, in 45 seconds. Failed again in B7 at `1042c560`, and passes alone there. |

```bash
cargo test --locked -p casper --features f1r3lang-ddl --test mod -- --exact \
  multi_node::v6_order_then_execute::protocol_7_exposes_attested_data_continuations_and_a_completed_verdict
cargo test --locked -p casper --features f1r3lang-ddl --test mod -- --exact \
  genesis::contracts::tree_hash_map_spec::tree_hash_map_spec
```

The 245 tests of 5.1 were run at `0186531`, not at `1d177f1`.

## 6. Figures

In this harness the install deploy costs 3,728 and the program deploy 10,995.
