# OPT-T item 6: can theories use the rholang builtin types?

Measure only — nothing here fixes anything. These findings come from two
measure-only probes (`probe_builtin_types_across_routes` and
`probe_typed_channels_bcd`) that lived in
`rholang/tests/opt_t_p1_builtin_literal_spec.rs`, run `--ignored --nocapture`
on the candidate `f1r3lang-ca/integration` `2c7679ef`. The probes only
printed — they pinned nothing the acceptance suite
(`rholang/tests/f1r3lang_ground_acceptance.rs`) does not — so they have been
removed; the same picture was re-confirmed on `f1r3lang-ca/second-drop`
`73f4d7e35`. Each builtin type is a theory `Ty<T> { Types { Val; noadmit N = <carrier>; }
Exports { Val; } Terms { Lit . n:N |- "lit" "(" n ")" : Val; } }`, exercised
across the four routes. Routes B/C/D use a **typed** channel
(`new s : Ty<T> in { s!(Ty<T>:Val`…`) | for (@Ty<T>:Val`lit(${y})` <- s) { … } }`),
which is how a theory term must travel.

**Baseline: no builtin type is usable on any route on the candidate.** (Route B
and the Bool case are corroborated by R at integration `1bd3114c9`: a hole
filled with a rho builtin is refused under sort rule 4; `flag(true)` and
`flag(false)` store the same 347 bytes and a receive on one consumes the other;
the reader returns `None` for the Boolean leaf; a where guard never fires.)

| Type | carrier | installs? | A — literal in term text | B — rho value through a hole `lit(${n})` | C — typed channel, sent & received | D — where-condition on the builtin |
| --- | --- | --- | --- | --- | --- | --- |
| Bool | `bool` | yes | compiles, but the literal is **dropped** — stored as a `^dynamic-unit` placeholder, no `GBool` | refused — the `${…}` hole takes a theory-sorted identifier (`${x}`/`${x:Sort}`), not a rho value (rule 4) | **compiles; COMM fires; received == sent** — the (already value-dropped) term transports intact | unreachable — the guarded term still won't carry a builtin (same gate as B) |
| Int | `BigInt` | yes | **refused at the lexer** — `Parse(Lex)` at the first digit | refused — a rho literal in the hole is not a single identifier (rule 7) | **refused** — the `lit(42)` term does not parse (lexer), so nothing is sent | unreachable |
| String | `String` | yes | **refused at the lexer** — `Parse(Lex)` at the opening `"` | refused — rule 7 | **refused** — `lit("hi")` does not parse (lexer) | unreachable |
| Uri | (none) | **no** | theory does not install — `unknown carrier \`Uri\``; there is no Uri carrier | n/a (no theory) | n/a | n/a |
| ByteArray | `Bytes` | yes | **refused at the lexer** — no bytes literal lexes into a term | refused — rule 7 | refused — term does not parse | unreachable |

"received == sent" is meaningful only on route C. It holds for `Bool` (a text
term transports and the COMM fires) — but the boolean *value* was already
dropped at construction (gate 2), so what round-trips is a valueless term. For
`Int`/`String` the term never constructs, so there is nothing to send.

## The two gates

1. **Carrier recognition.** The recognized scalar carriers (schema.rs
   `decode_carrier`) are `i8..i128`, `u8..u128`, `isize`, `usize`, `BigInt`,
   `BigRat`, `Fixed`, `f32`, `f64`, `Bytes`, `bool`, `str`/`String`; the
   collection carrier tags are `vec`, `bag`, `set`, `map`, `pathmap`, `extern`.
   Of the five original scalars, only **Uri** has no carrier (it does not
   install). **ByteArray installs via carrier `Bytes`** — an earlier draft here
   reported ByteArray as uninstallable, which was a spelling error on my part
   (`ByteArray` is not a carrier name); that is corrected.

2. **Getting a builtin value into a term.** For the three that install, no
   builtin value reaches a stored term by any construction tried:
   - as term text (`lit(42)`): `Int` and `String` are rejected at the lexer; a
     `Bool` literal lexes but its value drops to a `^dynamic-unit` placeholder
     (pinned by `a_boolean_literal_of_a_builtin_sort_is_dropped`);
   - through a `${…}` hole: the hole only accepts a theory-sorted identifier
     `${x}` / `${x:Sort}` (rule 7 rejects a rho literal, rule 4 rejects a plain
     rho-bound variable), and the only theory term of the carrier sort `N` would
     itself be a builtin literal — which returns to the first case.

   So the builtin cannot be placed inside a theory term. (If there is an
   intended construction that binds a rho builtin to the carrier sort `N`, i did
   not find it — worth a pointer.)

Transport itself is not a gate: a constructed term travels fine on a **typed**
channel and the COMM fires (route C, `Bool`). An earlier draft of this note
reported a third gate — "a theory term is sent on an untyped channel" — as a
finding; that is **withdrawn**. The sort check refusing a theory term on an
untyped channel is the sort discipline working as ruled; theory terms are meant
to travel on channels typed for their theory, and they do.

## Bearing on OPT-T

The matrix's theory payloads (P2 Monoid, P3, P4 RegexNullable, P5 binders) are
built from user constructors, not builtin-carrier literals, so they are
unaffected by these two gates. The earlier remark here about a channel-transport
gate blocking payloads between deploys is **withdrawn** along with gate 3:
transport on a typed channel works.
