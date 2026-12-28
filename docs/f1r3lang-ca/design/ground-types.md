# Ground types in a theory's term

Session D, 21 December 2026. A design note; nothing here is built by
Session D. Part 3 is `collections-in-terms.md` beside this file. Written
from mettail-rust at `caba9e1`, the node at integration `1bd3114c9`,
rholang-rs at `360a286` (the revision the node pins), Session R's
`f1r3lang-ca/G-1-ground-leaves` (its objections at `161a731e7`) and
Session S's `f1r3lang-ca/G-2-rule-4` at `1bfbfc99e`. Section 12 says what was run.

## Open for Meredith

1. In part 3: **a collection is ground by its sort, and an element that
   is a theory term must itself be ground or the deploy fails.** The note
   is written to it; it is not ruled.

## Accepted technical debt, marked for review

- **TD-41, the sign rule** (section 10): the sign stays in a numeric
  token as rholang writes it, and the driver offers a signed literal only
  where the table takes one.
- **TD-42, the marked variable for an element taken out** (part 3,
  section 3).
- **TD-43, the charge for the element check** (part 3, section 7).
- **TD-44, both run-time checks are reducer primitives** (section 8 for
  the scalar type test; part 3, section 7 for the element check). Each
  is charged as a call, 10 phlo, plus the ruled amount for the check.
- **TD-46, the element check is wired as a guard that cannot fail
  today** (part 3, section 7).
- **TD-45, what an element may not be, and the separator at the end**
  (part 3, section 4): an element has no grouping of its own, so a
  parenthesised element, a block and the unit value are refused; a
  collection may end with its separator, as rholang's may.

- **TD-47, a comparison has one kind on both sides.** No casting in this
  phase. A FixedPoint's scale is part of its kind. A compile refusal on
  the expression-guard route (Session S). Stands under the 16:42 ruling.
- **TD-48, rewritten at 16:42.** A ScalarFormula is the existing rholang
  expression guard; mixing it with a term test stays refused. The
  no-arithmetic rule is withdrawn.
- **TD-49, ordering.** An ordering comparator on a kind rholang does not
  order is refused by name, at compile, on the expression-guard route
  (Session S). Stands.
- **TD-51, a comparison that errors at run time.** The guard does not
  hold. This is what the expression guard already does. Stands.
- **CA-32, the guard's evaluator.** A guard is evaluated by
  `rho-pure-eval`, which orders only Int, Bool and String. Ruled by the
  manager: the guard's evaluator uses the reducer's comparison through its
  meter trait (Session Q builds it).

- **CA-33, the refund of a system process's answer depends on which
  side arrives second, in the test harness.** (Session Q's corrected
  record, `CA-33-refund-race.md` on `f1r3lang-ca/F-ca-33-refund-race` at
  `8e580257`, read by me, and at `a1bb877a`, as relayed; run by Q. It
  replaces Q's first version, which this note followed for a few hours.)
  - **The mechanism.** A system process sends its answer with no seal.
    Its storage is charged to the seal that is current, and the stored
    datum does not record that seal. At the COMM that removes the
    answer, the payer of the refund is the current seal when the answer
    arrives second, and the stored datum's record, which is none, when
    the receive arrives second.
  - **In the `rholang` harness the effect is real and deterministic.**
    With the order forced, the refund of the answer's storage (38 for
    `rho:io:stdoutAck`) goes to no seal and lowers the deploy counter
    when the receive arrives second, and goes to the current seal when
    the answer arrives second. Q pins this in
    `rholang/tests/ca_33_refund_account_spec.rs`.
  - **What I saw is the same effect with the order left to a race.**
    `f1r3lang_where_e2e` and `expression_guard_fixed_point_spec` fail now
    and then on "phlo in all on replay, deploy 1" by 88, the storage of
    the install process's answer: play and replay took different orders
    inside the install deploy. It is not tests disturbing each other, as
    I first guessed.
  - **On the v6 executor there is no order-dependence, and the reason
    is found** (Q's record at `8e580257`). The v6 executor sets the
    storage rule "left in space" on play and on replay
    (`cost.charge_storage_left_in_space()`, `executor.rs` lines 267 and
    340, as given to me). With it the
    space remembers, for each datum, the seal that was current when it
    was sent, and refunds a removed datum to that seal; it does not read
    the datum's stored seal. So the installer's work, settlement debit
    and wallet, the firing deploy's recorded cost and the work of no
    seal are the same in both orders. The harness and the classic path
    do not set the rule. With the rule set in the harness, both orders
    agree. So CA-33 is a property of a run that does not set the rule:
    the `rholang` harness, and the classic path, where no seal is gated
    and both accounts are the deploy counter.
  - **Final form, from Q's record at `a1bb877a`** (as given to me by the
    manager; I have not read that version):
    - Under the left-in-space rule each seal's net work is the same in
      either order.
    - A committed two-payer test on the v6 executor shows play and
      replay agreeing on the work of each seal, the settlement, the root
      and the recorded cost.
    - In the harness with the rule on, replay took a different arrival
      order than play in 3 of 60 rounds, with identical work for each
      seal.
    - The rule's table lasting one run is deliberate and is pinned by
      `storage_left_in_space_spec`.
    - The residue with the rule off is resolved (Q's record at
      `e19f61dd`, as relayed): the six odd rounds of 48 were the same
      race on a second pair in Q's own test. Four asserting tests now
      hold play and replay to each combination of orders. With the rule
      off they differ by the 38-phlo refund; with it on all four agree.
  - The 53 phlo of Q's first version came from comparing two programs of
    different shape (42 of substitution and 11 of one variable
    evaluation), not from the order.
  - Nothing is fixed. A failure by exactly 88 at that assertion in the
    harness is noted and not chased.
- **TD-52, what a guard evaluates** (ruled by Meredith, 22 December,
  06:51; it replaces TD-52 as it stood). In this tranche the guard gets
  the reducer's binary operators, arithmetic on every numeric kind and
  `++` on lists and strings, through the evaluator's meter at the
  reducer's charge (Session Q, `f1r3lang-ca/G-6-guard-operators`). A
  guard holding an operation the evaluator still cannot perform, a
  method call, is refused at compile by name (Session S). Method calls
  in a guard remain as debt. The acceptance test is Meredith's example:

      for (@((a, b), coll) <- chan where (a ++ b ++ coll) == targetColl) { P }

  What it replaces, for the record: before this, arithmetic in a guard
  was Int only, `++` never held and no method call evaluated, each at
  charge 0 with no error; inherited, the same on integration at
  `1bd3114c9`.
- **TD-53, the zipper.** The checker does not read a zipper. It has no
  sort and no constructor among the predeclared ones and no term in the
  stored form; it reaches a term only through a hole at the element
  sort.

- **TD-37, tests on a sort that holds a collection** (Meredith, 21
  December). Behavioral tests on a sort that holds a collection are
  refused by name in this tranche; structural tests are allowed. The
  generated logic has no collection forms, as it has none for binders.
  The node enforces it in `lower_where`; mettail's checker is left as it
  is. Retired by collection forms in the checker's Term.
- **TD-54, a where-condition whose template has a collection in it is
  refused** (ruled by Meredith, 22 December, 06:17; accepted as debt for
  this tranche; corrected by the manager at 06:50). The refusal text is
  `where-condition: the template is not a first-order term`. It covers
  any template with a collection in it, closed or not. Two forms are
  accepted: the same shape in the receive pattern, and a condition that
  names the term holding the collection with a wildcard,
  `c matches (wrap(${_}))`. A condition naming the collection by one
  variable, `c matches (box(XS))`, cannot be written: a list position is
  spelled with its separator. Session S pins the refusal and the
  accepted forms; Session R's reader stays as built. Retired, with
  TD-37, when the node passes each position's sort to the reader.

## 1. The rulings this note is written to

All of 21 December 2026.

- There are 22 ground types: 15 scalars, 6 collections and the process.
- The process sort's reserved name is `F1r3langProc`.
- **Name collisions.** A theory that declares a sort with a ground type's
  name and the same meaning is accepted and refers to the ground sort.
  With a different meaning, its own constructors or another carrier, it
  is refused at install by name. There is no shadowing.
- A term of any theory, the enclosing one included, is a collection
  element only through a hole.
- Behavioral tests on a sort that holds a collection are refused by name
  in this tranche; structural tests are allowed.
- A bare ground value as the whole term on a typed channel is refused by
  name. The top of a term on a typed channel is a constructor of the
  theory.
- **The kind of a scalar comes from the literal as rholang reads it; the
  position only checks it.** A bare `7` at an `Int32` position is a type
  error; one writes `7i32`.
- **A sort with a rholang carrier is the ground sort under another name**
  (an alias). Constructors on it are refused.
- **A string is stored unescaped**, and a literal is made from its text
  by rholang's compiler.

Accepted by the manager from earlier drafts of this note: rholang's type
names as sort names; a ground sort enters a theory's core only when the
theory mentions it; no widening; floats compared by stored bits; Session
R's wrapper for a process; `Carrier::Extern` with one fixed name for
`Uri`, which R accepts.
- Ground types are available to every theory without declaration.
- A ground value is stored in a term as the rho value itself.
- A value of the wrong type in a ground-sorted hole fails the deploy
  there with an error.
- The run-time type test is charged as matching a value against a simple
  type pattern, and is paid by whoever builds the term.
- Everything rholang can write is written inline in a term as rholang
  writes it.
- The 23 December deadline is released; the new parser comes forward into
  this tranche.

## 2. Sort names

The sort of each scalar is named as rholang names its simple type
(`simple_type` and `fixed_point_pattern` in `grammar.js`), so that the
sort a theory writes and the type pattern the run-time test is charged as
are the same word. Rholang also accepts `Int64` as a type name; it means
`Int`, and this note uses `Int`.

## 3. Step 1: the original five scalars

Written forms are `grammar.js` lines 722 to 731, token for token. Stored
values are `Expr` in `RhoTypes.proto`.

| sort | written form | range check | stored |
| --- | --- | --- | --- |
| `Bool` | `true` or `false` | none | `g_bool` |
| `Int` | `-?\d+` | fits a signed 64-bit integer | `g_int` |
| `String` | `"([^"\\]|(\\[0nrt\\"])|(\\[0-9]+))*"` | none | `g_string` |
| `Uri` | `` `[^`]+` `` | none | `g_uri`, the text between the backquotes |
| `ByteArray` | none; a hole only | none | `g_byte_array` |

- **`Int` and a suffix.** `7i64` is also an `Int`: the node's normalizer
  gives `g_int` for both (`ground_normalize_matcher.rs`).
- **A `String` is stored unescaped** (ruled). The stored text is the text
  between the quotes exactly as written; an escape is not interpreted, so
  `"a\n"` is stored as the three characters `a`, `\` and `n`. That is
  what rholang's compiler does: its parser trims the two quotes and the
  normalizer stores the rest. No decoder in mettail has to unquote.
- **`Uri` and the backquote opener.** A term opened with a backquote ends
  at the next backquote, so a Uri cannot be written inside it. Such a
  term must use the fence or brace opener, or the refusal must name the
  cause.
- **`ByteArray`** has no literal in rholang (`"deadbeef".hexToBytes()` is
  a method call), so it has none in a term. Accepted technical debt.

## 4. Step 2: the ten extended numerics

`grammar.js` lines 723 to 728; `RhoTypes.proto` fields 34 to 43.

| sort | written form | range check | stored |
| --- | --- | --- | --- |
| `Int32` | `-?\d+i32` | fits a signed 32-bit integer | `g_int32` |
| `UInt8` | `\d+u8` | 0 to 255 | `g_uint8` |
| `UInt16` | `\d+u16` | 0 to 65,535 | `g_uint16` |
| `UInt32` | `\d+u32` | fits an unsigned 32-bit integer | `g_uint32` |
| `UInt64` | `\d+u64` | fits an unsigned 64-bit integer | `g_uint64` |
| `BigInt` | `-?\d+n` | none | `g_big_int`, big-endian two's complement |
| `BigRat` | `-?\d+r` | none | `g_big_rat`, the integer over 1 |
| `FixedPoint` | `-?(?:\d+\.\d*|\.\d+|\d+)p\d+` | none | `g_fixed_point`, unscaled and scale |
| `Float64` | `-?(?:\d+\.\d*|\.\d+|\d+)(?:[eE][+-]?\d+)?f64` | see below | `g_double`, the raw bits |
| `Float32` | the same with `f32` | not infinite | `g_float32`, the raw bits |

- **The grammar's tokens are wider than what the node accepts.** The
  token for a sized integer is `-?\d+i[1-9]\d*` or `\d+u[1-9]\d*`, and
  for a float `f(?:32|64|128|256)`. The normalizer refuses every width
  but `i32`, `i64`, `u8`, `u16`, `u32`, `u64`, `f32` and `f64`, by name.
  A term refuses the same widths with the same text.
- **A rational that is not an integer has no literal.** `3r` is 3 over 1.
  Any other rational is made by arithmetic and enters by a hole.
- **`FixedPoint` drops digits past the scale without an error.** The
  normalizer cuts the fraction at the scale: `1.239p2` is stored as 123
  at scale 2. A term does the same, so that the stored bytes agree.
- **`Float64` has no range check in the node today**, and `Float32` has:
  `1e999f64` is stored as infinity, `1e99f32` is refused. A term follows
  the node. The asymmetry is reported here and is not this note's to fix.
- **The scale is part of a `FixedPoint` value.** `1.50p2` and `1.5p1` are
  different stored values.

## 5. How the 15 are predeclared

**What "without declaration" means in the elaborator.** A theory that
writes `n:Int` in a production, without declaring `Int`, gets the ground
sort. The elaborator adds the sort to the theory's grammar core with its
carrier, its literal token and its decoder.

**Recommendation: add a ground sort to a theory's core only when the
theory mentions it.** A theory that mentions none is unchanged, byte for
byte and count for count. Section 9 gives the counts both ways.

**Nothing is written into the stored theory.** The ground sorts are added
at lowering, after the theory's canonical value is read. So a stored
theory's bytes and hash do not change. (By reading; the node stores the
canonical value and its hash, and builds the core from it.)

**A term whose whole body is a ground value is refused** (ruled). So no
ground sort needs a start state in the table, and a theory's table grows
only by the ground sorts its productions use.

- **Where.** In the theory check (`theory_check.rs`), where a term's
  selector `Theory:Sort` is resolved against the installed theory. That
  is the first place that knows the sort is a ground sort; the sort check
  runs before any theory is loaded and cannot know. It is a compile-time
  refusal, before the term's body is parsed, so it costs no parse.
- **What is refused.** A term whose selector names any of the 22 ground
  sorts or the reserved element sort: a scalar, a collection sort,
  `F1r3langProc`, `F1r3langTerm`. It does not matter what the body is; a
  body that is one hole is refused the same.
- **What is not.** A term of one of the theory's own sorts whose body is
  one hole, `T:E`${x}``: its variable is bound to a term of `T`, whose
  top is a constructor.
- **Text**, in the fixed form of the other refusals, T the theory and S
  the sort: "T:S names the ground sort S; the top of a term on a typed
  channel must be a constructor of T". It is compared on replay like the
  other compile-time refusals. Under which sort-rule number it is
  reported is Session S's to say.
- This settles G-1's open point 1 (a scalar that is the whole value).

## 6. The map from ground sorts to mettail's carriers

mettail's carrier names are those of `decode_carrier` in
`mettail-elab/src/schema.rs`. Its `Carrier` keeps only the kind
(`Integer` for every width); the width is kept beside it as a
`NativeType`.

| ground sort | mettail carrier | native type |
| --- | --- | --- |
| `Bool` | `bool` | `Bool` |
| `Int` | `i64` | `Int64` |
| `String` | `String` | `Str` |
| `Uri` | `Carrier::Extern`, one fixed name | |
| `ByteArray` | `Bytes` | |
| `Int32` | `i32` | `Int32` |
| `UInt8` | `u8` | `UInt8` |
| `UInt16` | `u16` | `UInt16` |
| `UInt32` | `u32` | `UInt32` |
| `UInt64` | `u64` | `UInt64` |
| `BigInt` | `BigInt` | `CanonicalBigInt` |
| `BigRat` | `BigRat` | `CanonicalBigRat` |
| `FixedPoint` | `Fixed` | `CanonicalFixedPoint` |
| `Float64` | `f64` | `Float64` |
| `Float32` | `f32` | `Float32` |

**One mechanism for the value** (ruled; Session R's objection 6.2).

1. The parse delivers the literal's text. Every scalar token is decoded
   as text; mettail's integer and Boolean decoders are not used for a
   ground sort, and no float value is needed in mettail.
2. The node makes the rho value from that text with rholang's own rules:
   the range checks, the refused widths, the fixed-point cut and the
   float rule of sections 3 and 4 are rholang's code and are not written
   a second time.
3. The node refuses by name when the value's kind is not the position's
   sort, by the table of section 8. `7` at an `Int32` position is that
   refusal, when the term is compiled.

So a written value and a value through a hole are the same bytes by
construction: one function makes both.

- **How the text becomes the value** (ruled). The literal's text goes
  through rholang's compiler whole, parser and normalizer, as Session R
  proposes; that is built first. `normalize_ground` takes a parsed node
  and not text (`ground_normalize_matcher.rs`, line 11), so giving the
  functions under it an entry that takes text would save the parse. That
  is a later saving and changes no stored byte.
- **The writer becomes directed by the theory.** G-1's writer works from
  a leaf's label alone and makes any integer that fits a `g_int`
  (objection 6.1). With the rule above the leaf already is the rho value
  when the writer sees it, so the writer no longer chooses a kind. The
  checker's own writer (`reflect_term`, Session S) has to write the same
  form.
- **The ground test goes by the sort's name** (objection 6.4). G-1 knows
  a hole is ground when its sort's carrier is a builtin one. `Uri` and
  `F1r3langProc` are under `Carrier::Extern`, so the test becomes "the
  sort is a ground sort".
- **Carriers that are not rholang's** (`i8`, `i16`, `i128`, `isize`,
  `u128`, `usize`) stay available only by explicit declaration
  (`noadmit Small = i8;`). They are not ground sorts, have no rho value
  to be stored as, and keep today's labelled leaf.
- **A rholang carrier under another name is an alias** (ruled). A sort
  declared with one of rholang's carriers, such as RegexNullable's
  `noadmit Scalar = String;`, is the ground sort under another name: it
  is stored as the rho value, `"ab"` at a `Scalar` position and at a
  `String` position are the same bytes, and it may have no constructor
  of its own.
- **`noadmit Small = i8;` is not an alias.** `i8` is not a rholang type,
  so `Small` is a sort of the theory with that carrier, as today. It may
  have constructors. It has no rho value to be stored as and keeps the
  labelled leaf; a rho value in a hole at a `Small` position is refused
  under rule 4 as at any sort that is not ground. The same for `i16`,
  `i128`, `isize`, `u128` and `usize`.

**The grammar core must carry the scalar kind** (with Session B). Today
a `Category` in the core has a `Carrier` that keeps only the family:
`Builtin(Integer)` for `i8`, `i32`, `i64` and `u64` alike. Three readers
need the exact kind of a sort and cannot get it from the core:

1. the driver, to know which literal token a position takes;
2. the node, to check a value's kind against the position and to know a
   hole is ground by its sort's name;
3. the install refusal of section 7, which today reads the carrier's
   spelling from the theory's stored value because the core does not
   have it.

**Built**, to Session B's shape, on mettail's
`f1r3lang-ca/G-5-scalar-kind`: one field on the category,
`Category::scalar: Option<ScalarKind>`, imported as
`mettail_grammar_core::ScalarKind`. It is none for a theory's own sort
and otherwise one of the 15 kinds. A sort of another name with a rholang
carrier (`Scalar = String`) has the kind of its carrier. `Small = i8`
has none. The table has a literal rule for every sort whose kind has a
written form, and for no other; `Uri` is in the enumeration and will get
its rule when the ground sorts are predeclared, since no carrier spelling
sets it today. The field is in the core only, which is built at install
and not stored.

## 7. Names a theory declares

**Ruled** (section 1). "The same meaning" is: the declared carrier is the
ground sort's carrier in the table of section 6, and the theory gives the
sort no constructor of its own.

**Where the refusal is made.** At install, in the elaborator's lowering,
with the other refusals by name. Proposed text, S the sort: "sort S has
the name of a ground type and another meaning (CAUSE); a theory may not
redeclare a ground type", CAUSE being "carrier C" or "constructor P".
Like the admission refusals, the text is compared on replay.

| theory | declares | a ground name | under the ruling |
| --- | --- | --- | --- |
| Monoid | `Elem` | no | installs, unchanged |
| Lambda | `Term` | no | installs, unchanged |
| System F | `Term`, `Type` | no; `Type` is a rholang type word and not a ground sort | installs, unchanged |
| Overloaded | `Box`, `Left`, `Right` | no | installs, unchanged |
| Withheld | `Proc` | no; the reserved name is `F1r3langProc` | installs, unchanged |
| RegexNullable | `Pattern`, `Computation`, `NFrames`, `Scalar = String`, `Bool = bool` | `Bool` | **refused** |

This is by reading the six theory texts. Nothing is built, so no install
was run under the ruling.

**Done for RegexNullable** on `f1r3lang-ca/G-3-regex-sort`: the sort is
renamed `Flag`, with `yes` and `no` as its constructors and no carrier
(`noadmit Flag;`), since with the carrier it would be an alias of `Bool`.
The same in the `Frames` theory of `f1r3lang_ddl_stored_value`. Its
counts are re-recorded: 72 states, 100 kernel items, 4,673 set unions
and a table of 5,222 bytes, against 73, 101, 4,688 and 5,338 before; the
tokens `true` and `false` are gone from it.

**The refusal is built** on `f1r3lang-ca/G-4-ground-refusal`, in the
node's install path before the grammar's admission
(`ground_sorts_respected`). Its three texts, after
`ground-sort-redeclared: `: "sort S is reserved for a ground type";
"sort S has the name of a ground type and another carrier"; "sort S is
the ground type G; production P constructs it". They are compared on
replay. The decision log is `decisions/G-4-ground-refusal.md` on that
branch.

## 8. The rho value that matches each ground sort

For Session S (G-2-rule-4, question 4). No widening.

| ground sort | the rho value that matches | nothing else, in particular not |
| --- | --- | --- |
| `Bool` | `g_bool` | |
| `Int` | `g_int` | `g_int32`, any unsigned, `g_big_int` |
| `String` | `g_string` | `g_uri` |
| `Uri` | `g_uri` | `g_string` |
| `ByteArray` | `g_byte_array` | `g_string` |
| `Int32` | `g_int32` | `g_int` |
| `UInt8` | `g_uint8` | any other integer |
| `UInt16` | `g_uint16` | any other integer |
| `UInt32` | `g_uint32` | any other integer |
| `UInt64` | `g_uint64` | any other integer |
| `BigInt` | `g_big_int` | `g_int` |
| `BigRat` | `g_big_rat` | `g_big_int`, `g_int` |
| `FixedPoint` | `g_fixed_point`, any scale | `g_big_rat`, a float |
| `Float64` | `g_double` | `g_float32` |
| `Float32` | `g_float32` | `g_double` |

This is the match rholang's own simple type pattern makes, which is what
the test is charged as.

**The test is a reducer primitive** (ruled; accepted as technical debt
TD-44, marked for review). It is charged as a call, 10 phlo, plus the
ruled amount for matching a value against a simple type pattern, and is
paid by whoever builds the term.

**Why no widening.** A rho 7 accepted at an `Int32` position would have
to be stored either as `g_int`, and then it is not the bytes of the
written `7i32`, or as `g_int32`, and then the node has converted a value,
which Session S's question 1 rejects as inventing conversions. Rholang
does not widen between these either.

**A value through a hole and the same value written give identical
stored bytes.** For a hole it is the bare rho value, unchanged. For a
written literal it is what rholang's rules make of the same text
(section 6). That leaves one condition: a value made at run time must
have the encoding the normalizer gives the same number.

**That condition was run, twice.**

- **Session R** (objection 8.1; an uncommitted probe on a runtime): 39
  pairs, each side sent on a channel and the stored bytes compared.
  `BigInt` under `+ - * / %` and negation, 14 pairs; `BigRat` under
  `+ - * /`, 11; `FixedPoint` under `+ - *` and negation, 7; `Int`,
  `Int32` and `UInt8`, 3; `Float64`, 4. All the same bytes, except that
  `-0.0f64` and `0.0f64` differ, written or made, as section 11 intends.
- **Session D** (`rholang/tests/numeric_one_encoding.rs` on this branch):
  for 24 numbers across byte boundaries and both signs, to 2^128, the
  normalizer's bytes for the big-integer literal and for the rational
  literal equal the bytes of the function with which the reducer writes
  every big integer (`bigint_to_bytes`). 48 comparisons, all equal. That
  the reducer's arithmetic goes through that function is by reading.

**Not run by either:** `FixedPoint` division and operands of two scales;
the conversion methods; a value from a system process. Nothing checks
that a `g_big_int` is in its shortest form when two are matched; the
matcher compares bytes. So the claim rests on every producer being
canonical, and the two runs cover literals and the arithmetic operators.

**Tests this needs**, one for each of the 15: the stored bytes of a term
with the literal written equal those of the same term with a hole bound
to the value; and for `BigInt`, `BigRat` and `FixedPoint`, the same with
the value made by arithmetic. They cannot be written until a parser
delivers a literal and rule 4 admits a rho value in a hole (objection
8.4); G-1's golden bytes are the hole side of each.

## 9. The three caps

`MAX_STATES` 4,096, `MAX_KERNEL_ITEMS` 32,768, `MAX_SET_UNIONS`
1,048,576. Run on 21 December with the first construction: each of the
six theories as it is, and with 15 scalar sorts declared and unused
(RegexNullable with 14, having `Bool`).

| theory | states | kernel items | set unions | with all 15: states | kernel items | set unions |
| --- | --- | --- | --- | --- | --- | --- |
| Monoid | 9 | 9 | 34 | 69 | 69 | 184 |
| Lambda | 13 | 14 | 58 | 73 | 74 | 208 |
| RegexNullable, as it was | 73 | 101 | 4,688 | 129 | 157 | 4,870 |
| RegexNullable, `Flag` without a carrier | 72 | 100 | 4,673 | not run | | |
| System F | 17 | 20 | 238 | 77 | 80 | 388 |
| Overloaded | 17 | 19 | 54 | 77 | 79 | 204 |
| Withheld | 9 | 9 | 32 | 69 | 69 | 182 |

- An unused ground sort costs 4 states, 4 kernel items and 10 set
  unions. All 15 cost 60, 60 and 150. Every theory stays far inside the
  three caps either way.
- With the recommendation of section 5 a theory that mentions no ground
  sort keeps the left-hand counts.
- With a bare ground value refused as a whole term (section 5), a ground
  sort needs no start state, so the cost of one that is used will be
  below the 4, 4 and 10 measured here, which include a start state.
- **A ground sort that a production uses**, run on Monoid with the sorts
  declared: one production `"l(" n ")"` with one argument of the sort
  adds 3 states, 3 kernel items and 16 set unions to the 4, 4 and 10 of
  the sort itself; a second argument of the same sort in that production
  adds 2, 2 and 8 more. With all 15 sorts each used by one such
  production, Monoid has 114 states, 114 kernel items and 424 set
  unions; with each used twice in its production, 144, 144 and 544.
- Not measured: the element sort
  and the collections of part 3, which add productions; `Uri`, for which
  a string carrier stood in.

## 10. Signed integers

Rholang's tokens carry the sign: `-?\d+` and the like. Tree-sitter offers
a token only where the parser can take it, so `x - 1` and `x -1` are both
a subtraction in rholang.

**Ruled, and accepted as technical debt TD-41, marked for review.** The
sign stays in the token, the written form stays rholang's, and no
production is added. The driver offers a signed literal only in a state
whose table row takes a literal. **A theory's own minus wins over a
signed literal, whether the theory's minus is infix or prefix.**

What that gives, from Session B's test at mettail `L-driver` `a9f0e5b3`
(run by B, not by Session D):

- **With a prefix minus of the theory's own**, `-7` and `(-7)` are both
  the operator applied to 7. A negative literal is written only where the
  table takes the ground sort and no operator, as in `int(-7)`, or it
  comes through a hole.
- **With an infix minus**, `7 (-1)` gives the literal -1, and `7 - 1` and
  `7 -1` are the subtraction.

The alternative that was not taken, a separate sign in the grammar, adds
a production to every numeric ground sort and a conflict to every theory
with a minus over that sort.

## 11. Floats under a where-condition

- **A float leaf is compared by its stored bits.** `g_double` and
  `g_float32` are stored as raw bits so that negative zero and the
  payload of a NaN are kept. Two leaves are the same when the bits are.
  So `0.0f64` and `-0.0f64` differ, and a NaN equals itself when the
  payload is the same. That is not IEEE comparison; it is deterministic,
  and replay depends on it.
- **The checker does not look inside.** In G-1 a float reads as a form
  the checker carries whole (`Term::Other`, kind `double` or `float32`).
  No rule computes with it and no condition orders it.
- **A structural test may compare two float leaves for identity**, by the
  bits. Session R did not run a where-condition over such a term (G-1,
  open point 5); it has to be run before this is relied on.
- **No float is written as NaN or infinity** except through `Float64`'s
  missing range check (section 4).

## 11a. A scalar comparison in a where-condition

Ruled by Meredith on 21 December, 16:42, as relayed by the manager. It
replaces what this section said earlier the same day (rulings of 14:39 and
14:48).

- **A ScalarFormula is the existing rholang expression guard.** It is not
  a new kind of condition. Rholang's evaluator gives it its meaning and
  its charge.
- **It is not mixed with a term test.** A where-condition that has both
  stays refused (TD-48, rewritten).
- **The no-arithmetic rule is withdrawn.** What the expression may hold is
  what rholang's expression guard may hold.

- **Kinds** (TD-47). Both sides have one kind; nothing is cast. A
  FixedPoint's scale is part of its kind: two literals of different
  scales are refused at compile by name, as mixed kinds are. Session S
  owns the refusals and their texts.
- **Ordering** (TD-49). `<`, `<=`, `>`, `>=` on a kind rholang does not
  order are refused at compile by name. Equality is `==` and not-equal is
  `!=`.
- **An error at run time** (TD-51). The guard does not hold: the COMM does
  not fire, the datum stays, the deploy does not fail, and play and replay
  agree. A bound FixedPoint of another scale arriving is the case.
- **The evaluator** (CA-32). A guard is evaluated by `rho-pure-eval`,
  which today orders only Int, Bool and String. The guard's evaluator is
  to use the reducer's comparison through its meter trait, so every kind
  the reducer orders is ordered in a guard, at the reducer's charge.
  Session Q builds it.

**What it leaves over in mettail.** The checker has a comparison of its
own (`Condition::Compare`, Session B's L-5, on trunk). Under this ruling
the node does not need it for a ScalarFormula. It stays on trunk. The
node gives its price (`NodeSchedule::comparison`, Session S) and an arm
for it that is not reached; mettail gives the trait method no default
body.

This does not change section 11: a structural test still compares two
float leaves by their stored bits.

## 11b. What changes when terms are read by the table

Session S switches the reading of a theory's terms from the old parser to
the driver over the LALR(1) table (`f1r3lang-ca/S-1-parser-switch`). The
table reads what the theory's productions say and nothing else. Nine
differences in the language follow.

Ruled on 20 December (as given to me by the manager on 21 December; I
have not run any of the four):

1. **A keyword cannot be a binder name.**
2. **Keywords need a separator** from what follows them.
3. **Stacked postfix operators follow yacc**: `.*?` and `.**` parse.
4. **The conversion on the Term path is cheaper**, and there is no
   matching charge. The conversion allowance constants are unchanged:
   they bound work, and conversion under the driver is about a third of
   the work and a fifth of the bytes it was. (The manager's figures; not
   measured by me.)

Additional, from the rulings of 21 December and from S's log:

5. **The sign** (TD-41, section 10). A signed literal is read only where
   the table takes the ground sort and no operator of the theory; a
   theory's own minus, prefix or infix, wins.
6. **An element has no grouping of its own** (TD-45, part 3, section 4).
   A parenthesised element, a block and the unit value are refused; a
   collection may end with its separator.
7. **ByteArray is a sort the driver reads.** The old parser did not.
   (S's log, `S-1-parser-switch.md`; read, not run by me.)
8. **A grammar that is not LALR(1) is refused at install with the
   admission text**, where the old parser took it and stopped at a parse
   limit on a term.
9. **Grouping parentheses** (ruled by Meredith, 21 December, 16:06). A
   theory declares its own grouping parentheses; the table builder adds
   none. The old parser read `( t )` as `t` in any theory. A theory whose
   terms were written with such parentheses now needs a production for
   them, for example `Group . t:Term |- "(" t ")" : Term;`.

   **Ruled at 16:42:** the production is marked as grouping and leaves
   no node, so `(t)` stores as `t`, as the old parser had it. The mark is
   the word `grouping` after the result sort (proposed form):
   `Group . t:Term |- "(" t ")" : Term grouping;`. The stored theory holds
   `"grouping": true` on that production. Built on mettail
   `f1r3lang-ca/G-8-grouping`; the driver's dropping of the node is
   Session B's.

## 12. What was run and what was read

- **Run by Session D, 21 December**: the counts of section 9 and the
  counts for `Flag` without a carrier in section 7 (scratch tests in
  `mettail-lalr`, not kept); `numeric_one_encoding`, 2 tests, kept on
  this branch; earlier the same day, that `true`
  and `false` parse to one unit leaf and that integer and string literals
  are refused at the lexer.
- **Read**: `grammar.js`, `RhoTypes.proto`, `ground_normalize_matcher.rs`,
  mettail's `schema.rs`, `core.rs` and `native_type.rs`, G-1-ground-leaves
  and G-2-rule-4. Nothing of G-1 was run by Session D.
- **Run by Session R, not by Session D**: the 39 pairs of section 8.
- **Not checked**: any float under a where-condition; the producers
  listed as not run in section 8.

## 13. Part 3

Collections and the process: `collections-in-terms.md`.
