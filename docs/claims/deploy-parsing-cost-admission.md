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

`admit_deploy` in `block_admission.rs` calls `parsing_cost_refusal` after the shard phlo cap check, the duplicate checks, and the eviction check. The call is before the pool capacity check, the parser, and the pool write. A deploy that the node already knows keeps its `DuplicateDeploy` or `Evicted` answer. For each other deploy:

- If `parsing_cost(term) > phlo_limit`, admission refuses the deploy with a `ParsingError` whose text starts with `phlo_limit_below_parsing_cost:`. The deploy does not enter the pool.
- If `parsing_cost(term) <= phlo_limit`, admission continues as before.
- The cost is the same function that the interpreter charges, so admission and execution cannot disagree about the cost.

The refusal is a necessary condition only. A deploy that passes it can still run out of phlo after parsing.

## Formal statement

```text
known(d) = d is in a canonical block, locally evicted, in the pool, or in the rejected-deploy buffer

for each deploy d with phlo_limit(d) <= max_phlo_limit and known(d):
  admit_deploy(d) = Left(DuplicateDeploy) or Left(Evicted)
for each deploy d with phlo_limit(d) <= max_phlo_limit and not known(d):
  len_bytes(term(d)) > phlo_limit(d)  =>  admit_deploy(d) = Left(ParsingError("phlo_limit_below_parsing_cost: ..."))
  len_bytes(term(d)) <= phlo_limit(d) =>  admit_deploy(d) does not refuse d for its parsing cost
```

## Evidence

- `casper/src/rust/engine/multi_parent_casper/block_admission.rs` (unit tests):
  - `admission_refuses_a_term_that_its_phlo_limit_cannot_parse`: a 1000-byte term passes with phlo limits 1000 and 1,000,000 and is refused with 999. The text names the cost, the limit, and the advice.
  - `a_parsing_cost_equal_to_the_cap_gets_advice_that_the_cap_allows`: a 1000-byte term on a shard with the maximum phlo limit 1000 passes with phlo limit 1000. With 999, the text says that the maximum covers parsing and leaves no phlo for execution.
  - `parsing_cost_refusal_counts_bytes_not_characters`: a term of 10 three-byte characters costs 30, not 10.
- `casper/tests/multi_node/v6_order_then_execute.rs`:
  - `a_deploy_that_cannot_pay_for_parsing_its_term_is_refused_at_admission`: on a protocol 7 node, a 2000-byte term with phlo limit 1999 is refused, a term one byte longer than the block demand cap is refused with the advice to split it, a term as long as the cap is refused one phlo below the cap and accepted at the cap, and a 2000-byte term with phlo limit 100,000 is accepted.
  - `a_known_deploy_that_cannot_pay_for_parsing_keeps_its_duplicate_and_eviction_answers`: a deploy that was in the pool before the check gets `DuplicateDeploy`, and `Evicted` after an operator removes it.

The work log [task-1393-parsing-cost-admission-2026-12-18.md](../work-logs/task-1393-parsing-cost-admission-2026-12-18.md) records the commands, the results, and the mutation checks.

## Gate rule

Each of these results refutes this claim and blocks completion:

- Admission accepts a deploy whose term costs more to parse than its phlo limit.
- Admission refuses a deploy for its parsing cost, and the term costs no more than the phlo limit.
- Admission answers a deploy that the node already knows with a parsing-cost refusal.

A refusal for another reason, such as a duplicate, an eviction, a full pool, or a syntax error, does not refute this claim.
