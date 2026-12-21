# OPT-T item 6: can theories use the rholang builtin types?

Measure only — nothing here fixes anything. Probe:
`rholang/tests/opt_t_p1_builtin_literal_spec.rs` (`probe_builtin_types_across_routes`,
run `--ignored --nocapture`), on the candidate `f1r3lang-ca/integration`
`2c7679ef`. Each builtin type is a theory `Ty<T> { Types { Val; noadmit N = <carrier>; }
Exports { Val; } Terms { Lit . n:N |- "lit" "(" n ")" : Val; } }`, exercised
across the four routes.

| Type | carrier | installs? | A — literal in term text | B — builtin through a hole `lit(${n})` | C — typed channel, sent & received | D — where-condition on the builtin |
| --- | --- | --- | --- | --- | --- | --- |
| Bool | `bool` | yes | compiles, but the literal is **dropped** — stored as a `^dynamic-unit` placeholder, no `GBool` in the Par | **refused** before the builtin matters — sort error: a `TyBool:Val` term is sent on an untyped channel | same sort error at the send; no COMM, no round-trip | same sort error |
| Int | `BigInt` | yes | **refused at the lexer** — `Parse(Lex)` at the first digit; the integer never becomes a term | refused — untyped-channel sort error | refused — untyped-channel sort error | refused |
| String | `String` | yes | **refused at the lexer** — `Parse(Lex)` at the opening `"` | refused — untyped-channel sort error | refused — untyped-channel sort error | refused |
| Uri | `Uri` | **no** | theory does not install — `unknown carrier \`Uri\`` | n/a (no theory) | n/a | n/a |
| ByteArray | `ByteArray` | **no** | theory does not install — `unknown carrier \`ByteArray\`` | n/a | n/a | n/a |

"received == sent" is only meaningful on route C, and C never reaches a COMM on
any type (the send is refused), so there is no round-trip to compare on the
candidate.

## The three gates, in order

The requirement fails at three independent points; a fix at one only uncovers
the next.

1. **Carrier recognition.** Only `bool`, `BigInt` and `String` are recognized
   MeTTaIL carriers. `Uri` and `ByteArray` are rejected at theory resolution
   (`unknown carrier`), so two of the five rholang builtins can't even be
   declared as a theory sort.

2. **Literal lexing / storage.** For the three that install, no builtin literal
   survives as term text: `Int` and `String` literals are rejected at the lexer
   before they become a term; a `Bool` literal lexes but its value is dropped to
   a `^dynamic-unit` placeholder (pinned by `a_boolean_literal_of_a_builtin_sort_is_dropped`).

3. **Theory term on a channel.** Every route that puts a theory term onto a rho
   channel — B's output channel, C's carrier channel, D's guarded channel — is
   refused by the sort check with "a `Ty…:Val` term is sent on the untyped
   channel", independent of the builtin. So a theory term cannot be sent or
   received on a channel on the candidate; the hole, channel and where-condition
   routes are blocked outright, upstream of the builtin question.

## Bearing on OPT-T

This is the finish-line item Meredith put ahead of throughput. The matrix's
theory payloads (P2 Monoid, P3, P4 RegexNullable, P5 binders) are built from
user constructors, not builtin-carrier literals, so they are unaffected by
gates 1-2; but gate 3 (a theory term on a channel) is the same refusal the
throughput workloads would hit if a payload term had to travel on a channel
between deploys. Worth confirming which payload shapes avoid gate 3 before the
matrix build.
