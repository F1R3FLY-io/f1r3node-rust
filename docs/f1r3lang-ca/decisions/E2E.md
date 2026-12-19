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

## 5. Open item: the rest of the casper tests

The admission change was run against the casper unit tests (1,050 passed) and
the 244 casper integration tests whose names contain `deploy`, `admission` or
`admit` (241 passed, 3 ignored in the source). The other 1,266 casper
integration tests were not run. The manager accepted this for the merge into
`f1r3lang-ca/integration`. Running them is a condition for anything leaving
the `f1r3lang-ca` branches.

## 6. Figures

In this harness the install deploy costs 3,728 and the program deploy 10,995.
