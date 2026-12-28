# T-3d decisions (f1r3node-rust): the theory check, first cut

Branch `f1r3lang-ca/T-3d` from `f1r3lang-ca/integration` at `f39f7901`.
Everything here is compiled only with the `f1r3lang-ddl` feature. With the
feature off, or on with no theories given to the runtime, the two "not yet
checked" refusals stand exactly as before.

## Rulings applied

- **Charge (Meredith, 2026-12-15).** `parsing_cost` on each term body's
  bytes, charged before the body is looked up or parsed. The conversion
  allowance is a termination bound, not a charge.

## What was built

1. **Where.** `compiler/theory_check.rs`. The interpreter enters it at its
   compile step (`interpreter.rs`, "build-normalized-term") through a scoped
   thread-local, the same mechanism the cost-accounting elaboration uses.
   `RhoRuntimeImpl` is one struct for play and replay and both reach that
   step through `evaluate`, so the path is the same (read, not separately
   tested under replay).
2. **Lookup.** `trait TheoryLookup { fn theory(&self, name) ->
   Option<Arc<InstalledTheory>> }`. The runtime holds an optional one,
   set by `RhoRuntimeImpl::set_theory_lookup`. Until Session B's install
   lands this is the only way a theory reaches the check. The name looked
   up is the term's selector, or the first segment of a channel's path.
3. **A term** is charged, its theory looked up, its type looked up as a
   category of the theory, its body split into text and holes and parsed by
   `parse_term_template` (exactly one parse or an error), converted under
   the allowance, and reflected: `reflect_stored_value` where it is used,
   `reflect_receive_pattern` where it is a pattern. The normalizer's
   foreign-term arm puts the result where the term stood.
4. **Pattern or value.** A term is a pattern when the normalizer is inside
   a pattern (its bound-map chain is one level down), a value otherwise.
5. **A typed channel** whose theory exists, and whose type exists if one is
   written, is accepted and is an ordinary unforgeable name from then on.
   Nothing about the theory is kept at run time: the sort check has already
   held every use of the channel to its theory.
6. **Errors.** One new error, `TheoryError { theory, ty, problem,
   source_span }`: unknown theory, unknown type, a body that does not parse,
   a term with no stored form (including an exhausted allowance), and the
   three things the first cut does not do (below). HTTP: 400
   `rholang_bad_term`.
7. **Billing on failure.** A compile error used to be billed the source's
   parsing cost only. A `TheoryError` is billed what has been charged so
   far: the source's parsing cost plus every body charged before the error.
   A deploy that cannot pay for a body gets `OutOfPhlogistonsError` and is
   billed as any other out-of-phlo deploy. To do this the interpreter passes
   those two errors through as they are instead of wrapping them in
   `ParserError`. **This is a charging detail the ruling did not spell out;
   it needs confirming.**
8. **Conversion allowance.** 2^20 work units and 2^24 bytes per term, fixed.
   By Session B's measurement (32 work and about 162 bytes per constructor
   on Monoid) that is about 32,000 constructors. Not measured on other
   grammars.
9. **Hole categories.** Holes are handed to the parser with no category:
   T-3a deferred a hole's type within its theory, and this keeps it
   deferred. The parser accepts a hole wherever some category fits.

## What the first cut refuses, each by name with its span

10. **A term in use with holes** (`s!(T:X`f ${h}`)`): its stored form
    depends on run-time values, including the ground marker on every
    enclosing node, and no T-3d-0 function builds it.
11. **A hole repeated in one pattern** (`${f} ${f}`): T-3d-0 returns an
    equality guard to add to the receive's condition, which is the guard
    pricing W-2 changed. Left for a ruling.
12. **A term pattern with holes after another pattern that binds variables,
    in one receive** (`for(@T:X`${a}`, @T:Y`${b}` <- s)`): the stored
    pattern numbers its variables from zero and would need renumbering.

## Found, not decided here

13. **Variables have no stored form.** At mettail-rust `529a472d` a term
    containing a bound or a free variable fails conversion with "native
    variable has no portable identity projection". So a theory with binders
    (`Lam . ^x.body:[Term -> Term]`) cannot store `lam x. x`, and Meredith's
    example cannot run against a real System F yet. The test theory is
    first-order: `x` and `y` are constants and `lam v. b` is a two-argument
    constructor.
14. **An unknown word parses as a variable.** In a first-order theory `z`
    (not a constant) parses, as a variable, and then fails as in 13. So a
    misspelt constant is reported as "no stored form", not "does not parse".
15. **Parentheses.** With a rule `"(" t ")"` the example's term has two
    parses; with none, `(lam x. x) y` has no parse. The test theory writes
    the abstraction with its parentheses in the rule,
    `"(" "lam" v "." body ")"`.
16. **`==` on terms** compares stored forms, so it is syntactic equality of
    parsed terms (layout does not matter, equations of the theory are not
    applied). Still open, as the manager noted.

## The depth bound, revisited

17. The sort check stops at 16 x the nesting limit with the normalizer's
    nesting error. `sort_check_spec`
    `the_depth_bound_refuses_only_what_the_normalizer_refuses` builds, for
    15 ways a program can nest, an untyped program nested exactly that deep
    and shows the normalizer alone refuses each for nesting. So for those
    shapes the bound refuses nothing the normalizer would accept. It is
    evidence by shape, not a proof over all programs. The bound stands.

18. Meredith's ruling of 2026-12-12 applies: agents commit under her
    identity with the `[agent]` prefix on `f1r3lang-ca/*` branches.

## Second round (manager's message of 2026-12-15, 14:25)

19. **Rebased** onto integration `d93c11b4`, which has Session B's install
    (T-3c).
20. **Lookup over the install.** `InstalledTheories(HotStoreCells)`
    implements `TheoryLookup` with `ParserImageCache::image_by_name`, which
    calls `lookup_theory(store, name)`. The interpreter builds it at the
    compile step from the reducer's own space, so a deploy sees the theories
    installed in its space as it stands before the deploy runs: a theory
    installed by an earlier deploy is visible, one installed by the same
    deploy is not. The trait's result is now
    `Result<Option<Arc<InstalledTheory>>, String>`: a stored theory that
    cannot be read is a deploy error, not "unknown".
21. **The test-only lookup is out of the production path.** The runtime's
    settable lookup (`set_theory_lookup`), its field, and the interpreter's
    `with_theories` are removed; `rho_runtime.rs` is as on integration. With
    the feature on the check is always active in the interpreter, so with no
    theory installed a program with terms gets "no theory named T is
    installed" where it used to get "not yet checked". The compiler called
    on its own (no interpreter) still gives the two refusals. The tests
    install SystemF by a deploy to `rho:f1r3lang:theory:install`. One test
    of the allowance calls the compiler directly with a lookup of its own,
    defined in the test file.
22. **One image cache per process**, keyed by the stored value's hash (it is
    Session B's `ParserImageCache`, held in a `OnceLock`). Nothing owned one
    in the runtime. Because the key is the content hash, play and replay,
    and every runtime in the process, get the same parser for the same
    value. It is never emptied; a node that sees many theories keeps every
    parser. To be bounded later if that matters.
23. **Conversion allowance, as ruled and one byte more.** Ruled: 34 work
    and 162 bytes for each byte of the body. Built: the same multipliers on
    the body's bytes **plus one**. Measured on the test theory: `x` (one
    byte, one constructor) uses 39 work and 138 bytes, over the 34 a single
    byte allows, so the ruled formula refuses the smallest term; `x y`
    (three bytes, three constructors) uses 100 work and 458 bytes, inside
    102 and 486. There is a fixed part of about 8 work for each term that a
    purely proportional bound does not cover. **Needs confirming.** A
    theory in which a constructor can take no bytes at all (a rule with no
    literal, such as `Up . a:Atom |- a : Term`) can put more than one
    constructor in a byte and may be refused by any per-byte bound; not
    measured.
24. **Play against replay, by test.**
    `deploys_with_terms_play_and_replay_to_the_same_cost_and_state_root`:
    eight deploys (the install, three programs with terms, plain Rholang, a
    theory error after a charge, a sort error, out of phlo on a body) are
    each played and then replayed the way casper replays (the deploy's own
    log, `replay_charged`). Cost and errors are equal deploy by deploy,
    every recorded event is consumed, and the state roots are equal at the
    end. A first version of the test replayed the whole block's log in one
    rig; under that rig cost differs between play and replay for plain
    Rholang as well (612 against 602), which is how that rig behaves and
    not something the theory check does, so the test uses the per-deploy
    rig the existing cost tests use.

## Rulings of 2026-12-16

25. **The conversion allowance stands** as built: 34 work and 162 bytes on
    the body's bytes plus one.
26. **Logged, no change: a rule with no literal.** A theory rule that
    consumes no bytes of its own (`Up . a:Atom |- a : Term`) adds a
    constructor without adding a byte, so a term of such a theory can hold
    more than one constructor per byte and be refused by the per-byte
    allowance though it is well formed. Not measured. **To re-measure on
    System F once binders are in**: a binder adds a leaf to the stored form
    (`[^dynamic-binder]`) for no extra byte of body.
27. **Logged, no change: the parser image cache is never emptied.** One per
    process, keyed by the stored value's hash. A node keeps the parser of
    every theory it has ever looked up, for the life of the process.

28. **Re-measured on System F with binders** (2026-12-16, after T-3f; the
    test theory now has `Lam . ^x.body:[Term -> Term]`). The allowance is
    34 work and 162 bytes on the body's bytes plus one.

    | Body | Bytes | Work used | Allowed | Bytes used | Allowed |
    |---|---|---|---|---|---|
    | `k` | 1 | 39 | 68 | 138 | 324 |
    | `k y` | 3 | 100 | 136 | 458 | 648 |
    | `(lam x.x)` | 9 | 134 | 340 | 561 | 1,620 |
    | `(lam x. x) y` | 12 | 195 | 442 | 881 | 2,106 |
    | `(lam x.(lam z.x))` | 17 | 211 | 612 | 935 | 2,916 |
    | `(lam a.(lam b.(lam c.(lam d.a))))` | 33 | 365 | 1,156 | 1,683 | 5,508 |
    | `(lam x. (lam z. (x z))) (lam w. w)` | 34 | 447 | 1,190 | 2,047 | 5,670 |

    A binder costs bytes of its own in this grammar (`(lam x.` and `)`),
    so the leaf it adds is well covered. The tightest term is still the
    juxtaposition of one-byte constants (`k y`: 100 of 136). A grammar whose
    binder took no bytes was not measured.
29. **The exit test is on a real System F** (manager's item 1): the
    first-order stand-in is gone. `lam x. x` applied to `y`, the receive
    fires with `f` and `arg` bound, and `f` matches `(lam w. w)` as well as
    `(lam x. x)`. `y` is a constant of the test theory because a free
    variable is an error. No example puts a hole under a binder.

## The conversion allowance has a fixed base (manager's ruling of 2026-12-19)

The bound on converting one parsed term to its stored form is now
1,024 work and 4,096 bytes, plus 34 work and 162 bytes for each byte of the
body plus one (`CONVERSION_ALLOWANCE_BASE`, `CONVERSION_ALLOWANCE_PER_BYTE`).
It is still a bound that makes the conversion stop, not a charge. The
padding is gone from the where-condition tests.

### What the fixed part is, measured

The cost of converting the smallest term of a theory, with an ample
allowance (`the_fixed_part_of_a_conversion_grows_with_the_theorys_constructors`):

| theory | term rules | body | work | bytes |
|---|---|---|---|---|
| synthetic, 1 constant | 2 | `c0` | 28 | 118 |
| System F (test) | 5 | `k` | 39 | 138 |
| synthetic, 10 constants | 11 | `c0` | 64 | 181 |
| RegexNullable | 23 | `.` | 234 | 387 |
| synthetic, 100 constants | 101 | `c0` | 514 | 901 |
| synthetic, 400 constants | 401 | `c0` | 2,314 | 3,601 |
| synthetic, 10 constants, 100 more types | 11 | `c0` | 64 | 181 |
| synthetic, 10 constants, names 40 longer | 11 | `c0` | 504 | 621 |

The fixed part grows with the theory. It is linear in the number of term
rules, at 5 to 6 work and 8 bytes for each, and linear in the total length
of their labels, at about 1.1 work and 1 byte for each byte of a label. It
does not change with the number of types. RegexNullable's 234 is its 23
rules with labels of about 9 bytes. The part that grows with the term is as
before: `(c0,c0)` costs 63 work more than `c0` in each synthetic theory with
short labels.

So the base of 1,024 work covers theories of up to about 170 term rules with
short labels. In the synthetic theory of 400 constants the smallest term
needs 2,314 work and is refused again. A base that does not depend on the
theory will refuse the short terms of a large theory.

### Found while writing the bound's test

In the test System F, application is juxtaposition with no associativity.
A term of 31 juxtaposed constants, `k y y ... y`, did not finish compiling in
200 seconds, and one of 201 was killed for memory at about 8 GB. The charge
taken before the parse is the body's bytes: 61 and 401 phlo. Which step
grows was not isolated: the parse or the conversion of each parse. The test
uses a nested term, `(k (k ... y))`, which compiles at once.

## Holes are read with `read_template` (Meredith's ruling of 2026-12-19)

Branch `f1r3lang-ca/holes`, on `f1r3lang-ca/cap-base`. No code comments
(`AGENTS.md`); the explanation is here.

The ruling: a hole takes the most general sort its position allows; it is an
error when no single reading is most general; a written sort wins.

1. **The theory check calls `f1r3lang_holes::read_template`** (Session D)
   where it called `parse_term_template` and `template_ground_term`. It
   passes `hole_choice()`, the term's type as the root, and the conversion
   allowance. Every reading is converted under that allowance.
2. **A written sort.** A hole of a term or of a term pattern is `${x}` or
   `${x:Sort}`. The sort check's rule 7 accepts both and nothing else. The
   written sort becomes the hole's category. A sort the theory does not have
   is a deploy error naming the hole. A hole written at two sorts in one
   term is a deploy error.
3. **The sort order** comes from the lookup: `TheoryLookup::sort_order`.
   `InstalledTheories` reads the stored theory by name and keeps one
   `SortOrder` for each stored hash, for the life of the process.
4. **Errors.** `read_template` gives its error as text. Text that holds
   "limit exhausted" is reported as before, "the term has no stored form",
   with the allowance. Any other is "the term does not parse as a T:Sort",
   with `read_template`'s text, which names the hole and the sorts when no
   reading is most general. Both are `TheoryError` with the term's span.
5. **A hole that stands alone.** My own treatment (the hole takes the
   pattern's type) is removed. `read_template` gives the same reading: in
   RegexNullable `@R:Pattern`${c}`` reads `c` at `Pattern`, and the
   where-condition tests that bind their subject that way pass unchanged.
6. **The sort of every hole is recorded** for the receive's where-condition
   (`TermVariable.sort`), from the reading or from the written sort. So the
   subject of a where-condition, and a `${x}` value in a template, may be a
   hole inside a larger pattern. O-5-node decision 5 no longer applies; its
   error, "the sort of `x` is not known", stays for a hole the reading gives
   no sort.
7. **The skeleton** (G-1) reads a hole's name before the colon and looks no
   sort up.

Tested through the deploy entry point on RegexNullable and on Session D's
`overloaded.theory`: `nEval(${p},nNil)` fires with `p` at `Pattern`;
`nEval(${p:Scalar},nNil)` does not match a `Pattern`, and a where-condition
at sort `Pattern` on that `p` is refused with `Scalar` named;
`box(${x})` is a deploy error naming the hole `x` and both sorts, and
`box(${x:Right})` compiles.

Not tested: a receive that fires with a hole bound at `Scalar`, and one
that fires on `box(..)`. Neither theory text has a term that can be written
there: the regex excerpt has no token for a `Scalar`, and in the overloaded
theory `box(r)` reads `r` as a free variable.

## The conversion base is a function of the theory (branch `f1r3lang-ca/cap-formula`)

The fixed base of 1,024 work and 4,096 bytes refused the smallest term of a
theory of 400 rules. The base is now

    work  = 1,024 + 4 x rules + 2 x label bytes
    bytes = 4,096 + 10 x rules + 2 x label bytes

where `rules` is the number of productions of the installed grammar and
`label bytes` the total length of their labels
(`InstalledTheory::rule_table`, added to `f1r3lang_ddl.rs`;
`theory_check::conversion_base`). The per-byte part is unchanged. It is
still a bound that makes the conversion stop, not a charge.

The measured fixed part fits

    work  = 19 + 1.7 x rules + 1.1 x label bytes
    bytes = 103 + 4.7 x rules + 1.1 x label bytes

to within 2 percent on the eight theories measured (System F, RegexNullable
and six synthetic ones of 2 to 401 rules and labels of 6 to 4,294 bytes in
all). The coefficients built are about twice those, and the ruled base is
kept as the constant. The test asserts that the base is at least twice the
measured fixed part on each theory.

Decisions:

1. The ruled 1,024 and 4,096 stay as the constant term. The formula adds to
   them and never gives less.
2. Productions are counted as the installed grammar has them, which is what
   the conversion walks. In the theories measured that is the number of term
   rules written.
3. The table is read from the installed theory each time a term is parsed:
   one pass over the productions, uncharged, as the lookup is.
