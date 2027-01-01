# Reducer term collection

## Claim

In the [regression cases](../cbc-evidence/reducer-term-collection.md),
the [reducer](../../rholang/src/rust/interpreter/reduce.rs) keeps the
same dispatch sequence as the previous collector. It retains the kind,
payload and index of each active term. It omits inactive expressions from
the count. An empty result needs no output buffer. A count of 32,768
returns the existing error before dispatch.

## Order and scope

The input is one owned `Par`. The output is a sequence of
[`GeneratedMessage` values](../../rholang/src/rust/interpreter/util/mod.rs).
The order is sends, receives, new bindings, matches, conditionals, bundles
and active expressions. Only `EVarBody` and `EMethodBody` are active.
A missing expression body contributes no term.

The collector filters the expression vector in place. `Vec::retain`
preserves the relative order of the retained values. Each `extend` moves
one category in its original order. The sum of the seven lengths after
filtering gives the capacity of the output vector. The caller still uses
the actual output length to select the dispatch path.

Both [block proposal](../Glossary.md#block-proposal) and
[block validation](../Glossary.md#block-validation) use the reducer.
The index selects the random stream for each parallel term. The split
uses a byte for up to 256 terms and a short for 257 through 32,767 terms.
The singleton path uses the original random stream. The caller still
controls yielding, charging, task creation and error collection.

## Evidence limits

This [claim](../Glossary.md#claim) covers the stated Rust fixtures and
the finite comparison in the verification report. The tests exercise
the collector and the rejection path. They do not execute 32,767 tasks.
The comparison assumes that allocation succeeds. The report makes no
claim about all possible schedules, whole-block latency or throughput.
The [replay liveness claim](replay-liveness-bound.md) covers separate
properties of recursive scheduling.
