# T-3a decisions (f1r3node-rust): the sort check

Branch `f1r3lang-ca/T-3a` from `f1r3lang-ca/integration` at `8d4252d6`
(parser pin `f1752beb`, before W-1's pin move; to be rebased when it moves).

The rule (Meredith): every channel is typed. `new s : T` carries terms of
theory `T` only; `new c`, and every other channel, carries rho terms only.

## Where it sits

1. The check is `compiler/sort_check.rs`, a pass over the parsed program. It
   is called from `Compiler::source_to_adt_with_normalizer_env`, after
   parsing and before elaboration and normalization, so it runs ahead of
   both "not yet checked" refusals. It loads no theory and parses no term
   text.
2. One error, `InterpreterError::SortError { rule, channel, theory, problem,
   source_span }`. `rule` is 1 to 5. `channel` is `(none)` where no channel
   is involved (a term standing alone). HTTP: 400 `rholang_bad_term`, with
   the two refusals.
3. The walk over a process's parts is one exhaustive `match` on `Proc`, so a
   new kind of process added to the parser fails to compile here until the
   pass is told how to walk it.

## The readings ruled by the manager, as built

| # | Ruling | Built as |
|---|---|---|
| 1 | The selector must equal the channel's theory name | Exact string equality, case included |
| 2 | A hole variable has its term's theory and an unknown type; it satisfies `s : T` and `s : T.X` | `Sort::Term { theory, ty: None }`. **Deferred: its type within the theory, to the tranche that parses term text** |
| 3 | Every collection and quote; a process in a payload mentions no typed channel, term or theory-typed variable | Lists, tuples, sets, maps (keys and values), path maps, `*@{...}`. Inside a payload the whole walk is strict (see 9 below) |
| 4 | Only term patterns on a typed channel | A bare variable, a wildcard, `@x`, `@_`, a remainder and any non-term pattern are rule 3 |
| 5 | Every receive form; each bind of a join by its own channel | Linear, repeated, peek and signed binds, joins, sequential receipts, `select` branches, `x <- c!?(...)`, `contract` |
| 6 | A term may be a send argument on a typed channel, an operand of `==`/`!=` against a term or variable of the same theory, the target of a `match` with term patterns, the right-hand side of a `let` | As ruled; rejected anywhere else under rule 4 (rule 1 inside an untyped payload) |
| 7 | A rho variable in a hole of a term in process position is rejected | Rule 4. In a pattern the hole binds afresh |
| 8 | `*s` in a payload, `s` where a name is expected, `=s`, `=*s`, `@{*s}` in patterns | Rule 5 |
| 9 | Free and undeclared channels are untyped | Also `@"c"`, `new c(uri)`, and names bound by a receive |
| 10 | First violation in source order | The walk is in source order: a send's channel, then its arguments; a receive's binds, guard, then body |
| 11 | Inner declaration wins | Every binder hides: `new`, receive patterns, holes, `let`, `match` cases |

## Decisions of mine (reversible), where the rule or the rulings did not reach

4. **Channel path.** `new s : A.B.C` is theory `A` restricted to type `B.C`
   (split at the first dot). A term `A:B.C` matches; `A:B` does not.
5. **`let`.** The grammar accepts Meredith's example as written
   (`let t = SystemF:Term`...` in { ... }`), so no other spelling was needed.
   A let-bound variable is the term itself, so it keeps the term's type as
   well as its theory: `let t = T:Term`x`` is refused on `u : T.Type` (rule
   2). `let u = t` with `t` theory-typed makes `u` theory-typed. Sequential
   `let a = ...; b = ...` lets the second right-hand side see `a`;
   concurrent `&` does not. `let @T:X`${h}` = t` (a term pattern on the
   left) is accepted and binds `h`.
6. **`==` and `!=`.** Only the theories are compared. `T:X`a` == T:Y`b``
   passes. What `==` means on terms is open (the manager's next piece).
7. **`match` on a term.** Every case must be a term pattern of the target's
   theory; a bare variable or `_` case is rule 3, by analogy with ruling 4.
   A term pattern in a `match` on a rho term is rule 3.
8. **A term pattern at depth** in a rho pattern (`for(@[1, T:X`${a}`] <- c)`)
   is rule 3, by analogy with rule 1's "any depth".
9. **Inside an untyped payload** the walk stays strict all the way down,
   including the bodies of receives and contracts that are themselves inside
   the payload: a term is rule 1, a typed channel used or declared is rule 5.
   A theory-typed variable there is **rule 4**, not 1 or 5: the ruling said
   "rule 5 or rule 1 as fits", and neither names a variable, while rule 4
   does and is what `out!(f)` must report.
10. **Typed channel uses.** A typed channel may be the channel of a send
    (`!`, `!!`, `!?`), the source of a receive, and the name of a contract.
    Any other appearance is rule 5: `*s`, a seal `[s]`, `bundle{*s}`, a hole
    `${s}`, a `let` right-hand side.
11. **Holes of a term in use.** Each hole must name a variable bound to a
    term of the same theory. Unbound, rho-bound, or of another theory: rule
    4. The hole text is trimmed and looked up as written; nothing checks
    that it is an identifier.
12. **Rule numbers at the edges.** On a typed channel: a rho *variable*
    argument is rule 4 (the converse), any other non-term argument,
    including `*x`, is rule 2; a variable bound to a term of another theory
    is rule 2.
13. **`new s : T(uri)`** is treated as a typed channel like any other.
14. **A receive with a remainder** on a typed channel (`for(@T:X`a` ...r <- s)`)
    is rule 3.
15. **Binders inside patterns.** A rho pattern that itself contains a binding
    construct (`for`, `new`, `match`, `let`, `contract` inside a pattern) is
    walked without scoping: every variable in it counts as bound by the
    pattern. That can hide an outer typed channel of the same name in the
    continuation. Not seen in any program in the repository.
16. **The T-2c refusal test** (second round, on the manager's instruction).
    `normalize.rs` `a_foreign_term_is_refused_naming_its_selector_and_type`
    used to send terms on untyped channels, which the sort check now rejects
    first. The test-only entry point that skipped the check is removed. The
    test is rewritten around well-sorted programs that reach the
    normalizer's refusal through `Compiler::source_to_adt`: a term as the
    right-hand side of a `let`, in a `where` clause, as the target and the
    pattern of a `match`, as an operand of `==` and `!=`, with the backtick,
    fence and brace openers. Two of its old positions cannot be reached by a
    well-sorted program: a term as a send argument or in a receive pattern
    needs a typed channel, and such a program is refused at the declaration
    (`TypedChannelNotYetChecked`) before the normalizer meets the term.
17. **Elaboration.** The check reads the program as written, before the
    cost-accounting elaboration pass, and does not look at what that pass
    generates.
18. **Size.** The first full-suite run aborted two existing targets
    (`nesting_limit_spec`, `compile_time_spec`) with a stack overflow: the
    check recursed over programs the normalizer is built to survive. Fixed
    in the check, with no existing test touched:
    - a program that declares no typed channel and contains no term is
      accepted after one flat scan (a loop, no recursion) and is not walked.
      The check therefore cannot change the verdict on, or the stack used
      by, any program that does not use the new syntax;
    - a parallel composition of any width is taken apart in a loop;
    - the walk counts its depth, runs on a stack that grows
      (`stacker`, as the reducer does), and past `16 * MAX_NESTING_DEPTH`
      levels returns the normalizer's `NestingLimitExceeded`. Only programs
      that use the new syntax can reach this, and today all of those are
      refused anyway. **To be looked at again before the "not yet checked"
      refusals are lifted**: the bound should then be shown to refuse only
      what the normalizer refuses.
19. Meredith's ruling of 2026-12-12 applies: on `f1r3lang-ca/*` branches
    agents commit under her identity with the `[agent]` prefix.

## Program shapes the rule and the rulings do not decide

Each is built one way (above or below) and should be ruled.

- a. `match t { T:X`...` => P  _ => Q }`: a default case on a term. Refused
  now (decision 7), which leaves no way to write a fall-through.
- b. `c!(t == u)`: sending the boolean of a term comparison on an untyped
  channel. Refused now (the payload mentions terms).
- c. `T:X`a` == T:Y`b``: same theory, different types. Accepted now.
- d. Type agreement between a `match` target and its patterns
  (`match T:X`a` { T:Y`${h}` => ... }`). Accepted now.
- e. A term passed to a rho contract or method (`f!(t)` with `f` untyped,
  `x.m(t)`): refused, so a term can only travel on a typed channel.
- f. A typed channel cannot be passed anywhere (rule 5), so no contract can
  be handed one. Is there to be a typed way to send a typed channel?
- g. `for(<- s)` with no pattern on a typed channel: accepted (nothing to
  judge).
- h. `new s : T(uri)`: a typed channel bound to a system URI.
- i. A hole whose text is not a single identifier (`${ f x }`).
- j. Lambdas, applications and `foreach` over terms: refused (rho positions).
- k. A typed channel inside `bundle`, or used as a seal: refused under rule 5.

## Second round (manager's rulings of 2026-12-15)

- Shapes a to g, j and k stand as built, as do decisions 5, 7 and 9.
- **Shape h, ruled: refused.** `new s : T(uri)` is a sort error, numbered 6.
  The T-1 test in `p_new_normalizer.rs` listed
  `new out : SystemF(uri) in { Nil }` among programs refused as
  `TypedChannelNotYetChecked`; that one case now asserts the new refusal,
  still naming channel `out` and theory `SystemF`. Decision 13 is withdrawn.
- **Shape i, ruled: a hole is a single identifier.** Anything else in
  `${...}` is a sort error, numbered 7, in a pattern and in a term in use.
  "Identifier" is the parser's `var`: a letter followed by letters, digits,
  `_` or `'`, or an underscore followed by at least one of those. Spaces
  around the identifier are allowed (`${ f }`), which the ruling does not
  mention. A lone `_` is refused: there is no wildcard hole.
- **`select`.** The parser at `37edb066` does not build `select`: it stops
  with `unimplemented!` ("Select is not implemented in this version of
  Rholang", `rholang-parser/src/parser/parsing.rs:1544`), so no source text
  reaches the check's `Select` arm and the compiler panics on such a program
  before the check is called. That is as it was before this tranche. The
  select tests therefore build the `select` node by hand from parsed
  receives and call the check on it (unit tests in `sort_check.rs`).
- The depth bound (decision 18) stands and is to be revisited in T-3d before
  the refusals are lifted.

## Rule 8 (Meredith's ruling of 2026-12-19)

Rule 8 is a rule of the language, not only of the gate.

- A term, a typed channel or a theory-typed variable is refused anywhere
  inside a seal: the `[..]` after a signed term, a bind or a guard, and each
  layer of a stack.
- Anything of a theory is refused inside a process sealed by a hash,
  `{% P %}[# { Q }]`, alone or in a compound seal.

The reason: no seal may depend on a term, so the gate can read the wallets a
deploy names without reading state. A hash seal names its wallet by the whole
of the process it seals, so the process is held to the same rule as the seal.

As built (G-1): the rule reads the seal by name against the scope outside
it. A seal that binds again, for itself, a name that is typed outside is
refused with the rest. The error is `SortError` with `rule: 8`, the theory
named, and the span of the offending term, declaration or identifier. The
earlier rules keep their numbers where they already applied: a typed channel
as the seal's own name is rule 5, a theory-typed variable there is rule 4.
The argument that the rule suffices is in `G-1.md`.
