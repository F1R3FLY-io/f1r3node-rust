# Deploy Admission Refuses a Term That Its Phlo Limit Cannot Parse Claim

```yaml
claim_id: CLAIM-DEPLOY-PARSE-ADMISSION-001
status: pending
scope: deploy-admission
artifacts:
  - casper/src/rust/engine/multi_parent_casper/block_admission.rs
refutation: not-reached
construction: pending
binding: unit-tests-and-regression-tests
soak: not-applicable
```

## Status

Pending maintainer acceptance. Unit tests and a protocol 7 regression test give binding-tier evidence. No TLA+ model or Rocq theorem covers this claim.

## Claim

Issue #1393: the node accepted a deploy whose term costs more phlo to parse than the deploy can pay. Parsing costs one phlo for each byte of the term (`parsing_cost` in `rholang/src/rust/interpreter/accounting/costs.rs`), so such a deploy always runs out of phlo during parsing, and its sender pays the full phlo limit for no result.

`admit_deploy` in `block_admission.rs` calls `parsing_cost_refusal` after the shard phlo cap check and before the parser runs:

- If `parsing_cost(term) > phlo_limit`, admission refuses the deploy with a `ParsingError` whose text starts with `phlo_limit_below_parsing_cost:`. The deploy does not enter the pool.
- If `parsing_cost(term) <= phlo_limit`, admission continues as before.
- The cost is the same function that the interpreter charges, so admission and execution cannot disagree about the cost.

The refusal is a necessary condition only. A deploy that passes it can still run out of phlo after parsing.

## Formal statement

```text
for each deploy d with phlo_limit(d) <= max_phlo_limit:
  len_bytes(term(d)) > phlo_limit(d)  =>  admit_deploy(d) = Left(ParsingError("phlo_limit_below_parsing_cost: ..."))
  len_bytes(term(d)) <= phlo_limit(d) =>  admit_deploy(d) does not refuse d for its parsing cost
```

## Evidence

- `casper/src/rust/engine/multi_parent_casper/block_admission.rs` (unit tests):
  - `admission_refuses_a_term_that_its_phlo_limit_cannot_parse`: a 1000-byte term passes with phlo limits 1000 and 1,000,000 and is refused with 999. The text names the cost, the limit, and the advice.
  - `parsing_cost_refusal_counts_bytes_not_characters`: a term of 10 three-byte characters costs 30, not 10.
- `casper/tests/multi_node/v6_order_then_execute.rs`:
  - `a_deploy_that_cannot_pay_for_parsing_its_term_is_refused_at_admission`: on a protocol 7 node, a 2000-byte term with phlo limit 1999 is refused, a term one byte longer than the block demand cap is refused with the advice to split it, and a 2000-byte term with phlo limit 100,000 is accepted.

The work log [task-1393-parsing-cost-admission-2026-12-18.md](../work-logs/task-1393-parsing-cost-admission-2026-12-18.md) records the commands, the results, and the mutation checks.

## Gate rule

An admitted deploy whose term costs more to parse than its phlo limit, or a refused deploy whose term costs no more than its phlo limit, refutes this claim and blocks completion.
