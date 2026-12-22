# OPT-T item 6: builtin-types acceptance

The requirement: a f1r3lang theory on the CA line must be able to use the
rholang builtin ground types — written inline in a term as rholang writes them
(A), supplied through a hole from a rho value where there is no literal (B),
carried on a channel typed for the theory (C), and testable by a where-condition
(D). This file is the acceptance target: every ground type, the four routes, the
**expected** value, and **today's** result.

Expected values follow Session D's design notes at `6eda60175` on
`f1r3lang-ca/N-1-collections-note`: `docs/f1r3lang-ca/design/ground-types.md`
and `collections-in-terms.md`. The model there (the rulings of 21 Dec 2026):
**22 ground types**, available to every theory without declaration; a ground
value is stored in a term as the rho value itself; everything rholang can write
is written inline as rholang writes it; a hole is needed only for a process, a
term of another theory, a ByteArray or a Zipper. Sort names are rholang's own
simple-type names (`Int`, `UInt8`, `Float64`, `FixedPoint`, …), so the sort a
theory writes and the type pattern the run-time test is charged as are the same
word.

**Today's baseline (candidate `f1r3lang-ca/integration` `2c7679ef`; corroborated
by R at `1bd3114c9`): no ground type is usable on any route.** Each value row is
FAIL today. My probes (`rholang/tests/opt_t_p1_builtin_literal_spec.rs`)
exercised the user-constructor / carrier-alias path (`noadmit N = <carrier>`,
`lit(n)`), and found: literals do not lex into a term (`Int`/`String`/`Bytes`),
`Bool` lexes but drops to a `^dynamic-unit` placeholder (347-byte term, reader
returns None, guard never fires), and a `${…}` hole admits only a theory-sorted
identifier (rules 4/7). The inline predeclared-ground path D's notes describe is
the intended form and is not usable on the candidate per the baseline.

## Step 1 — the original five scalars

Written forms and stored exprs are D's ground-types.md §3.

| # | sort | A: written inline | C: stored / round-trips | B (hole) | D (where) | today |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | Bool | `true` / `false` | `g_bool` | `${x}` bound to a bool | fires iff the value matches | FAIL (Bool drops to `^dynamic-unit`) |
| 2 | Int | `-?\d+` (also `7i64`), signed 64-bit | `g_int` | `${x}` bound to an int | `where {% y == 42 %}` fires | FAIL (no literal lexes; G-hole) |
| 3 | String | `"…"` | `g_string` | `${x}` bound to a string | compares equal | FAIL (no literal lexes; term parser has no unquoting decoder) |
| 4 | Uri | `` `…` `` (term must use a fence/brace opener — a backquote-opened term ends at the next backquote) | `g_uri` | `${x}` bound to a uri | compares equal | FAIL (per baseline) |
| 5 | ByteArray | **none — a hole only** (`"…".hexToBytes()` is a method call, not a literal; accepted technical debt) | `g_byte_array` | `${x}` bound to bytes — the only route in | — | FAIL (per baseline) |

## Step 2 — the ten extended numerics

Written forms, range checks and stored exprs are D's ground-types.md §4. Today
every one fails: no numeric literal lexes into a term, and the hole admits no rho
literal.

| # | sort | A: written inline | stored | note | today |
| --- | --- | --- | --- | --- | --- |
| 6 | Int32 | `-?\d+i32` | `g_int32` | signed 32-bit | FAIL |
| 7 | UInt8 | `\d+u8` | `g_uint8` | 0–255 | FAIL |
| 8 | UInt16 | `\d+u16` | `g_uint16` | 0–65 535 | FAIL |
| 9 | UInt32 | `\d+u32` | `g_uint32` | unsigned 32-bit | FAIL |
| 10 | UInt64 | `\d+u64` | `g_uint64` | unsigned 64-bit | FAIL |
| 11 | BigInt | `-?\d+n` | `g_big_int` | arbitrary precision | FAIL |
| 12 | BigRat | `-?\d+r` (`3r` = 3/1; other rationals via a hole) | `g_big_rat` | | FAIL |
| 13 | FixedPoint | `-?(?:\d+\.\d*|\.\d+|\d+)p\d+` (scale is part of the value) | `g_fixed_point` | drops digits past the scale, no error | FAIL |
| 14 | Float64 | `…f64` | `g_double` (raw bits) | no range check in the node today | FAIL |
| 15 | Float32 | `…f32` | `g_float32` (raw bits) | refuses non-finite | FAIL |

`Int` (#2, `g_int`, 64-bit) and `BigInt` (#11, `g_big_int`, arbitrary precision)
are **separate** ground types with separate stored values; a value of one is
refused in a hole of the other — no widening (see refusals below).

### Named aliases over a builtin carrier

A theory's own sort declared over a rholang builtin carrier
(`noadmit N = BigInt`, `Scalar = String`) is a **named alias** of that ground
type — the same model under another name, not a different one. It is stored as
the rho value; a rho value of the underlying type fills its hole; a value taken
out is an ordinary rho value. So, for each scalar, the alias form gives the
**same stored bytes** as the ground sort, and a value at the alias position
matches the same value at the ground position — e.g. `"ab"` at a `Scalar`
(= `String`) position matches `"ab"` at a `String` position.

| alias declaration | ground sort | carrier |
| --- | --- | --- |
| `noadmit N = bool` | Bool | `bool` |
| `noadmit N = BigInt` | BigInt | `BigInt` |
| `Scalar = String` | String | `String`/`str` |
| `noadmit N = Bytes` | ByteArray | `Bytes` |
| `noadmit N = i32` / `u8` / `u16` / `u32` / `u64` | Int32 / UInt8 / UInt16 / UInt32 / UInt64 | the same |
| `noadmit N = BigRat` / `Fixed` / `f64` / `f32` | BigRat / FixedPoint / Float64 / Float32 | the same |

(`Int` has no distinct carrier spelling — its carrier is a 64-bit integer; the
alias `noadmit N = i64` names it. `Uri` has no carrier, so no alias form.)

**Flag — the alias expectation holds only for the constructor-free form.** An
alias stores the ground value only when the carrier sort is declared without
its own productions (the `noadmit` form above). A carrier sort that declares
its **own constructors** reuses a builtin carrier with a different meaning and
is **refused at install** (same ruling as a ground-name redeclaration). So
every alias row's "same stored bytes" expectation is conditional on the sort
having no constructors; with constructors the expected result flips to an
install refusal (test `a_carrier_sort_with_constructors_refused`).

## Step 3 — the six collections

A collection in a term is typed `CT[f1r3lang-term]`; the six constructors are
`List`, `Tuple`, `Set`, `Map`, `PathMap`, `Zipper` (collections-in-terms.md).
Element sorts are not checked (`List[Int]` cannot be written). The collection and
its ground-scalar or nested-collection elements are written **inline** as
rholang writes them; **only** a process, a term of any theory (the enclosing one
included), a ByteArray or a Zipper comes through a hole `${x}`.

| # | sort | A: written inline | elements | today |
| --- | --- | --- | --- | --- |
| 16 | List | `[a, b]` | inline scalars/collections; hole for theory-term/process/ByteArray/Zipper | FAIL (per baseline) |
| 17 | Tuple | `(a, b)`, `(a,)` for one | same | FAIL (per baseline) |
| 18 | Set | `Set(a, b)` | same | FAIL (per baseline) |
| 19 | Map | `{k: v}` | same, keys and values | FAIL (per baseline) |
| 20 | PathMap | `{| [a, b], [c] |}` | same | FAIL (per baseline) |
| 21 | Zipper | **none — a hole only** (opaque carrier, no production; accepted technical debt) | itself enters by a hole | FAIL (per baseline) |

`Bag` is **not** a ground type (Meredith, provisional — accepted technical debt);
it exists in the core's `CollectionKind` but is not one of the six. No row.

## Step 4 — the process

| # | sort | A | B/C/D | today |
| --- | --- | --- | --- | --- |
| 22 | F1r3langProc | **none — a hole only**; opaque | enters a term only through a hole `${x}` bound to a process; carried opaque, round-trips equal on a typed channel | FAIL (G-hole) |

(`F1r3langProc`, not `Proc`, because `Proc` collides with a process-calculus
theory's own sort — ground-types.md §Awaiting.)

## Expected refusals and errors (rulings, not gate failures)

Intended behaviours; where the candidate already produces them they are PASS.

- **Wrong-typed value in a ground-sorted hole → deploy error** (per scalar):
  a value of the wrong type supplied to a ground-sorted hole fails the deploy
  there with an error. Expected: a deploy error, e.g. `true` into an `Int` hole,
  `42` into a `Bool` hole, for each of the 15 scalar sorts.
- **Int vs BigInt — no widening**: a `g_int` value in a `BigInt` hole, or a
  `g_big_int` value in an `Int` hole, is refused (they are distinct sorts).
- **Bare ground value as the whole term, on a typed channel → refused by name**:
  a theory whose exported sort is a ground sort itself (no constructor wrapping),
  sent on a channel typed for it, is refused by name. Expected: refusal.
- **A theory that declares a ground type's name with its own constructors →
  refused at install** (ground-types.md §2/§3): a declaration that reuses a
  ground type's name with a *different* meaning (its own productions, as
  RegexNullable's `BTrue . |- "yes" : Bool`) is refused by name; a declaration
  with the *same* meaning refers to the ground sort and is accepted (no
  shadowing).
- **A literal's kind comes from the literal as rholang reads it**: a bare `7`
  at an `Int32` position is a type error — one writes `7i32`. The suffix, not
  the position, decides the kind.
- **A non-ground theory term in a collection → deploy error** (the element
  check refuses it) — but **not reachable** from source today; see the run-time
  checks note below for why.

## Rulings since d8a3b15e2 (executable in f1r3lang_ground_acceptance.rs)

**Install refusals** (D, G-4-ground-refusal `c2e21248`), each a fixed text after
`ground-sort-redeclared: `:
- a ground name redeclared with its own constructors — `sort Bool is the ground
  type Bool; production BFalse constructs it`;
- a carrier alias given a constructor — `sort Nat is the ground type BigInt;
  production Zero constructs it`;
- a ground name with another carrier — `sort Bool has the name of a ground type
  and another carrier`;
- a reserved name — `sort Int64 is reserved for a ground type` (`Int64` reads as
  `Int`). The tests assert the exact text, not `is_err()`.

**The sign rule** (TD-41, gate B). The token carries the sign: a signed literal
with a space after the sign is not a literal. In a ground `Int` position `-7` is
the literal `-7`. In a theory with its **own** minus: with an infix minus `7-1`,
`7 -1` and `7 - 1` all subtract while `7 (-1)` gives the literal; with a prefix
minus `-7` and `(-7)` are the operator applied to `7` while `int(-7)` gives the
literal. The own-operator cases are now **tested** against B's driver theories
(copied from mettail f1r3lang-ca/L-driver `a9f0e5b3`, `lalr_driver_ground`): the
infix `Lits` theory (`Sub`, `App`, `Paren`, `KInt`, `Num`) and a prefix-minus
theory (`Neg . x:E |- "-" x : E`). Asserted by the sign of the stored operand —
a subtract/operator keeps the operand positive (`7 - 1` → operands 7 and 1,
`-7` → `Neg(7)`), a literal carries the sign (`7 (-1)` → -1, `int(-7)` → -7).

**Collections as written** (TD-45, gate B): `[1,]` is read; `(1)`, `{1}` and `()`
as an element are refused; `[a ...rest]` is not read.

**Grouping parentheses are declared** (Meredith, 21 Dec 16:06; gate S). A theory
declares its own grouping: a parenthesised term in a theory that declares no
grouping production is refused by name (`grouping_must_be_declared`). S owns the
exact text (PENDING); the row pins only the shape — refused, and not for a lexer
(the `(` is not lexed on opt-T today) or elaboration reason. Every theory in the
suite that groups already declares a `Paren . x:E |- "(" x ")" : E` production
(`LITS`, `NEG`); none relied on implicit grouping, so no production was added.
A grouping production can be **marked**, and a marked one **leaves no node**
(Meredith, 21 Dec 16:42): in a theory with a marked grouping production, `(t)`
and `t` store the same bytes (`marked_grouping_leaves_no_node`, gate D, B, S).
D's mark form (21 Dec 17:15) is the `grouping` marker on the production —
`Group . t:Term |- "(" t ")" : Term grouping;` (the row uses it over sort `E`).
The row is red until the mark lands and B lexes the `(`; `LITS`/`NEG` keep an
ordinary `Paren` until then.

**An element taken out of a collection** (TD-42, gate S): bound at
`F1r3langTerm` it may fill a hole; sent on an untyped channel it is refused under
rule 5.

**A process mentioning a typed channel** (CA-29, gate S): bound by `match` or
`let` and sent on an untyped channel, refused under rule 5 (mirrors S's two
failing cases on F-typed-channel-leaves `c3276875`).

**A scalar under a binder** (gate B, R): a number inside a binder's body
(`lam x . 7` in a small lambda theory with an `Int` position) is accepted and
stores the same bytes as the value through a hole.

**Run-time checks** (TD-43/TD-44, now wired — TD-46; Q, G-4-element-check
`43dba20e`). There are two checks, by two methods: the **scalar kind** check
`^scalarOfKind` (scalar_kind.rs) at a ground-sorted hole, and the **collection
ground** walk `^elementGround` (element_ground.rs). Each costs a method dispatch
(`method_call_cost = Cost::create(10, "method call")`) plus one `match steps`
(1 phlo) per value visited below the top; the top value is not counted. The
cost-log operation labels are the generic `"method call"` and `"match steps"`
(the method NAME is in the program's `EMethod`, not the cost operation), so the
pins key the cost on those two labels and assert the method name separately — no
dependence on Q's modules, so they compile on opt-T and are red until B+D+Q
land:
- a ground scalar in a ground-sorted hole: the `^scalarOfKind` method +
  1 kind match = **11** phlo — `charge_scalar_hole_is_11`; the wrong-typed
  variant additionally names the expected and found kinds
  (`e_wrong_type_in_int_hole_names_kinds`);
- a flat list of 3 scalars `[1,2,3]`: **13** phlo (10 + 3 visits) —
  `charge_flat_list_of_three_is_13`;
- a list holding one nested list of 2 `[[1,2]]`: **13** phlo (10 + (nested list
  + its 2 scalars = 3) visits) — `charge_nested_list_is_13`.

**A non-ground theory term as a collection element → deploy error: NOT
REACHABLE today.** The element check refuses it (TD-44), but R showed no source
can produce a non-ground element on the candidate (a term under a binder is the
only non-ground term, and it cannot be placed in a collection). Recorded here,
not as a source-level test, for that reason; it is covered by Q's unit test on
`element_ground.rs` (`a_term_that_is_not_ground_is_refused_with_the_text`).

**ScalarFormula comparator guards** (TD-47..49; **route decided** 21 Dec 16:42).
A ScalarFormula **is the existing rholang expression guard**. Each row runs a
play+replay `GuardPair` (seals on, funded) and asserts the guard FIRES iff the
comparison holds — a COMM reaches the fired channel — with replay reproducing
play. The comparator is rholang's: `==` `!=` `<` `<=` `>` `>=`. **The not-equal
is `!=`, not `=\=`** (which is a parse error, `UnexpectedVar`). These rows
assert fire/does-not-fire, so they need no refusal text.

| kind | comparators tested | each: |
| --- | --- | --- |
| Bool, Int, String, Int32, UInt8, UInt16, UInt32, UInt64, Float64, Float32, BigInt, BigRat, FixedPoint (13, ordered by rholang) | `==` `!=` `<` `<=` `>` `>=` | fires when true, not when false |
| Uri, ByteArray (equality only) | `==` `!=` | fires when true, not when false |

- **Per-kind status on opt-T today** (the suite goes green row by row as parts
  land): **PASS** — Bool, Int, String (all six comparators), Uri (`==` / `!=`),
  and arithmetic in a guard (`guard_arithmetic_fires`, `x + 1 < 5`). **RED** —
  the extended numerics (Int32, UInt8/16/32/64, BigInt, BigRat, FixedPoint) and
  both floats (incl. the NaN rows), and ByteArray: their literals parse but they
  do not compare yet. **Why (CA-32):** the guard's expression evaluator orders
  only Int, Bool and String today. **Q** is extending it, so these rows are
  **gated on Q**, not S/R/B; the ByteArray `==`-through-`hexToBytes()` row is
  likewise under test by Q.
- **Arithmetic is allowed** (TD, 21 Dec 16:42): a ScalarFormula may contain
  arithmetic — `x + 1 < 5` fires when true. The earlier no-arithmetic refusal is
  dropped.
- **NaN** (Float64/Float32): a comparison with NaN on either side is false for
  every ordering comparator. Each NaN row carries a positive control
  (`lo < hi` fires) so it is not vacuously green while floats do not compare.
- **FixedPoint scale is part of the kind** (TD-47, gate S): two **literals** of
  different scales are refused at compile with S's text, in S's form with R's
  scale display (`fixedpoint_two_scale_literals_refused`): *"a comparison has the
  kind FixedPoint of scale 1 on one side and the kind FixedPoint of scale 2 on
  the other; both sides of a comparison are of the same kind"*. Red until S's
  branch lands.
- **Run-time compare error → does not hold** (TD-51): a guard whose comparison
  errors at run time does not hold — no COMM, the datum stays, the deploy does
  not fail, play and replay agree. Instance: a bound FixedPoint of **another
  scale** (`fixedpoint_other_scale_bound_variable_no_comm`); a variable's scale
  is not known at compile, so the reducer's compare errors and is mapped to
  does-not-hold. A same-scale **ordering** control keeps it non-vacuous.
- **Mixed kinds at run time** (kinds not known at compile) give rholang's answer
  — `==` false, `!=` true. Where the kinds ARE known at compile, the comparison
  is refused at compile with S's text (`mixed_kind_comparison_refused`, gate S):
  *"a comparison has the kind Int on one side and the kind Int32 on the other;
  both sides of a comparison are of the same kind"*.
- **Ordering comparator on a kind rholang does not order** (TD-49, gate S): `<=`
  on `Uri` is refused by name (`ordering_on_uri_refused`) with S's text: *"`<=`
  does not order values of the kind Uri; only == and != compare them"*.
- **Guard-comparison charges** (Q, `G-5-guard-comparison` 59317acd; gate Q). The
  phlo for `x <cmp> literal`, pinned per kind (`charge_<kind>`):
  - **ordering** (`<` `<=` `>` `>=`): **14** for every kind, except **String 16**;
  - **== / !=**: Int, Bool **23**; String **29**; Int32 and the unsigned widths
    **26**; BigInt **29**; BigRat **44**; FixedPoint **41 or 42**; Float64 **47**;
    Float32 **35**.
  Measured as the summed `GuardCharge.phlo` on the play log. Two charges are
  **operand-dependent**, so the rows use the operand that reproduces Q's figure:
  String grows with length (ordering `15 + (len-1)`, equality `26 + 3*(len-1)`),
  so Q's 16 / 29 are the **two-character** values; FixedPoint `==` is 41 at
  **scale 1** but 44 at scale ≥ 2 (like BigRat), so that row uses a scale-1
  literal. The other kinds are constant and match exactly.

**TD-54** (gate S) — collection patterns on a typed channel, over one theory
whose `Box` production holds a `List(F1r3langTerm)`. A where-condition whose
pattern looks **inside** the collection (`c matches (box([X, Y]))`) is refused at
compile (`td54_where_collection_pattern_refused`; S owns the text). The same
destructuring in the **receive pattern** (`box([${x}, ${y}])`) is accepted and
binds both (`td54_receive_pattern_holes_accepted`). A where-condition matching
the **whole** collection with one variable (`c matches (box(XS))`) is accepted
(`td54_where_whole_collection_accepted`). All three red until S's parser switch
lands (today `matches` is a parse error and the typed channel is "NotYetChecked").

**Held** (form still pending): **D's grouping-mark** landing and B's `(`-lexing
for `marked_grouping_leaves_no_node`. The three compile-refusal rows above
(mixed-kind, Uri ordering, FixedPoint two-scale) assert S's texts and go green
when S's branch merges.

B keeps the distinct error answer on the trait as its own cause (with the other
consensus texts), so a trace can tell does-not-hold-from-error apart from false.

## Count

**22** ground types (rows 1–22): 15 scalars (`Int` and `g_big_int`/`BigInt`
distinct), 6 collections (`List`, `Tuple`, `Set`, `Map`, `PathMap`, `Zipper`),
and `F1r3langProc`. `Bag` and a standalone `CT`/`f1r3lang-term` are not ground
types. The refusal/error rulings above are behaviours, not additional types, and
so are the ScalarFormula comparator guards. The executable suite in
`f1r3lang_ground_acceptance.rs` now holds **103** rows, **38** passing under
`--ignored`.
