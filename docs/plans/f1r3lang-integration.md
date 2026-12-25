# F1R3Lang integration qualification

This plan proposes checks for [EPIC-036](../ToDos.md#epic-036-language-integration-qualification).
It adds no release gate or protocol rule. The [accounting plan](cost-accounting-direction.md) tracks authority and pending decisions.

## Build record

Record one result for each applicable build, protocol and feature set. Start with the proposed integration build.
Compare it with the current development line, maintained release lines and upstream defaults.
Use the lockfile to identify the parser and any optional MeTTaIL dependency.
Use an explicit reason when a build lacks the capability under review.

| Evidence | Required detail for the comparison |
| --- | --- |
| Source | Full node commit, lockfile identity, upstream revisions, Rust version and feature flags |
| Execution | Protocol, backend, test command, input class, expected result, observed result and log location |
| Decision | Owner, unresolved question, restriction, review link and applicable builds |
| Candidate | Workflow run and attempt, image digest and test shard genesis |
| After publication | First release containing the consumer change and separate evidence of deployment |

### Reference build for the dependency review

The integration snapshot below gives a comparison point for [issue 1461](https://github.com/F1R3FLY-io/f1r3node-rust/issues/1461).
The lockfile selects `rholang-rs` at `360a286142421d349504fdedce0f2d5d8e78391f` and MeTTaIL at `caba9e155e9ea703408625b5da811db310ed8768`.
Record whether the build enabled `f1r3lang-ddl`. A lockfile entry alone cannot establish runtime use.
Keep the earlier issue baseline for comparison. Recheck both pins on the actual candidate.

```yaml cross-reference
reference:
  purpose: evidence
  repository: https://github.com/F1R3FLY-io/f1r3node-rust
  revision: 1bd3114c9b099fd92d57e01d0f8097a016084b8e
  path: Cargo.lock
  url: https://github.com/F1R3FLY-io/f1r3node-rust/blob/1bd3114c9b099fd92d57e01d0f8097a016084b8e/Cargo.lock
```

## Checks and ownership

| Task | Check | Decision or evidence |
| --- | --- | --- |
| 036-1 | [Guard semantics](../rholang/13-cost-model.md#guard-qualification) | Resolve stack positions, the estimate and match syntax in [#1449](https://github.com/F1R3FLY-io/f1r3node-rust/issues/1449), [#1450](https://github.com/F1R3FLY-io/f1r3node-rust/issues/1450) and [#1451](https://github.com/F1R3FLY-io/f1r3node-rust/issues/1451). Compare both protocol paths under [#1452](https://github.com/F1R3FLY-io/f1r3node-rust/issues/1452). |
| 036-2 | [Payer and settlement evidence](../casper/execution-and-resource-authorization.md#language-integration-evidence) | Keep system operations in [#1453](https://github.com/F1R3FLY-io/f1r3node-rust/issues/1453). Use [#1459](https://github.com/F1R3FLY-io/f1r3node-rust/issues/1459) to decide which charge components must agree. |
| 036-3 | [Deploy admission](../Glossary.md#deploy-admission), compilation and [block validation](../casper/GLOSSARY.md#block-validation) | Record each consumer result separately. Compare [numeric rules](../rholang/15-numeric-types.md#literal-conformance) for direct and supported theory values. |
| 036-4 | Dependency adoption | Preserve the original eleven items in [#1461](https://github.com/F1R3FLY-io/f1r3node-rust/issues/1461). Record a result for each supported backend at the selected node pin. |
| 036-5 | Build and performance | Separate lint, fixture, timing, codegen and allocation evidence in issues #1454 through #1458 and #1460. |
| 036-6 | Deployment compatibility | Use the [release process](../release-process.md) and record the tested image for every validator. |

## Consumer acceptance

1. Compare both communication arrival orders for successful and failed execution. Check the event contract, cost and root separately.
2. Check [compiler recovery](#compiler-recovery) at each applicable entry point. Compare diagnostics with the upstream parser contract.
3. Compare installation, reload and replay for each supported theory. Document each unsupported form and its diagnostic.
4. Verify one winning claim for concurrent same-name installations. Verify both installations for different names.
5. Compare value readback, matching and guard decisions for supported carriers. Record compatibility with existing stored values before changing representation.
6. Check [typed channels](#typed-channels) independently of carrier readback.
7. Preserve test stack sizes and input depths. Compare isolated and concurrent timings on equivalent hosts.

### Compiler recovery

For TASK-036-3, cover compilation, deploy admission, block validation, execution and replay wherever they invoke the compiler.
Include the executor and funded admission checks where applicable. Record missing coverage separately.
Run each check with the relevant feature enabled and disabled where supported.
Record the initial [cost accounting](../Glossary.md#cost-accounting) context and theory context on the worker.
Verify that both contexts match their initial values after normal return, refusal and unwinding.
After each case, verify that the same worker handles a valid request successfully.

### Typed channels

For TASK-036-4, apply the same typed-channel rule to equivalent direct, match-bound and let-bound values.
Require the same sort decision for all three forms. Check both allowed and refused cases against the expected decision.
Record the tested node revision and the applicable rule. Keep restricted fixtures and results in the [private review](../../SECURITY.md).

## Promotion and publication

Evaluate each [deployment train](../Glossary.md#deployment-train) against its own candidate evidence.
For a Protocol 7 test shard that takes the block field change in [PR #1376](https://github.com/F1R3FLY-io/f1r3node-rust/pull/1376), verify a fresh, distinct genesis.
Record peer agreement on the expected block fields. Keep a Protocol 1 control.
A successful test does not authorize production activation.

Before promotion, record the disposition of each applicable check and any approved restriction.
After publication, verify the released revision and dependency pins. Record deployment separately.
Follow the [security reporting procedure](../../SECURITY.md) for sensitive findings.
