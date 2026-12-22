# What the driver hands over for a literal

Session R, 21 December 2026, on `f1r3lang-ca/G-1-ground-leaves`.

**Agreed on 21 December: Session B's slot form** (mettail-rust
`f1r3lang-ca/L-driver` at `2ed08210`, `decisions/L-driver.md`, "What the
driver hands over for a written ground scalar"). The kind and the text
are as below. How they travel is not the label this note first proposed:
the literal stands in the term as a hole with a slot number no declared
hole has, and the driver gives a table of `{slot, sort, kind, written}`
beside the term. **The node's fill of a slot is built**; see "The fill"
at the end. The section "How it travels to the node" is kept as the
proposal that was not taken.

This file cites no Glossary anchors. The STE Check and the reference
checker were not run.

## The ruling it serves

The kind of a ground value in a term comes from the literal, not from the
position: `42` is `Int`, `42i32` is `Int32`, `42n` is `BigInt`. The
position only checks. One function decides the stored bytes for all 15
kinds, and it is rholang's.

## The interface

For each literal leaf of a parsed term the driver hands over two things:

1. **the kind**: one of the 15 ground sorts, which is the token class the
   lexer matched;
2. **the text**: the token exactly as matched, with its sign, its suffix,
   its quotes or its backquotes. No decoding, no trimming.

The node does the rest:

1. It compiles the text with rholang's own compiler, the path every rho
   literal takes: the rholang parser, then `normalize_ground`.
2. The result must be one ground expression and nothing else. That is the
   stored leaf.
3. Its kind must be the kind the driver gave. If not, the term is refused
   by name. This cannot happen if the token classes are rholang's; it is
   the check that they are.
4. An error from rholang's compiler is the term's error, with rholang's
   text.

**Not the other shape.** The driver could hand over a rholang node. Then
mettail would depend on the rholang parser's types, and the split of a
token into value and suffix would be done twice.

**Why the whole text and not parts.** Rholang's rules are in two places.
The parser splits the suffix, reads a plain integer and strips a string's
quotes; `normalize_ground` does the range checks, the widths, the
fixed-point cut and the big-integer bytes. `normalize_ground` takes a
parsed node, not text (`ground_normalize_matcher.rs`, line 11). Only the
whole token through the whole path uses both.

## What rholang makes of each text: run

An uncommitted probe: `Compiler::source_to_adt` on the text alone, node at
`1bd3114c`, rholang-rs at `360a286`.

| text | result |
|---|---|
| `7`, `007` | `g_int` 7 |
| `-7` | `g_int` -7 |
| `- 7` | a negation of 7, not a literal |
| `7i64` | `g_int` 7 |
| `7i32`, `-7i32` | `g_int32` |
| `255u8` | `g_uint8` 255 |
| `256u8` | refused: "Integer literal 256u8 is invalid or out of range for u8" |
| `7i16` | refused: "Integer width i16 is not supported by this interpreter: ..." |
| `9223372036854775808` | refused by the parser: `NumberOutOfRange` |
| `-9223372036854775808` | `g_int`, the least value |
| `-5n` | `g_big_int` `[251]` |
| `3r`, `-3r` | `g_big_rat`, the integer over 1 |
| `1.5p1`, `-1.5p1` | `g_fixed_point` 15 and -15 at scale 1 |
| `1.239p2` | `g_fixed_point` 123 at scale 2 |
| `-0.0f64` | `g_double`, negative zero |
| `1e999f64` | `g_double`, infinity |
| `1.5f32` | `g_float32` |
| `true` | `g_bool` |
| `` `rho:id:ab` `` | `g_uri`, the text between the backquotes |
| `"a\nb\"c"` | `g_string` of 8 characters: the backslashes are kept |

Three things for Session B and Session D in this table:

- **A sign with a space after it is not a literal.** The token must carry
  the sign, as `ground-types.md` section 10 has it.
- **Rholang strips a string's quotes and does not read its escapes.** The
  stored text of `"a\nb"` has a backslash and an `n`. `ground-types.md`
  section 3 asks for an unquoting decoder; if "what rholang stores" is the
  rule, there is none to write. Whether rholang should read escapes is not
  this note's question.
- **`7i64` is an `Int`.** A token class for `Int` that takes only `-?\d+`
  would refuse a text rholang accepts.

## How it travels to the node

The node receives a term from mettail as a ground term, a tree of labels.
A literal leaf is a label with no children; today it is
`^dynamic-boolean:..`, `^dynamic-integer:..` or `^dynamic-text:..`, and
for `true` and `false` a unit.

Proposed: one label for every literal of a ground sort, carrying the kind
and the text, for example `^dynamic-literal:<kind>:<hex of the text>`. The
node decodes it itself. mettail needs no decoder of values, no widths and
no range checks for the 15 kinds.

This is the part Session B and Session D must fix: the label's exact
form, and that the driver's value for a ground-sort token is this and not
a decoded integer or a unit.

## The fill (built)

`f1r3lang_ground.rs`:

- `written_value(kind, written)`: the text through rholang's float
  preprocessing, rholang's parser and `normalize_ground`. It must be one
  process, that process a ground literal, and its kind the driver's. Any
  other outcome is a refusal that names the text and the kind.
- `fill_written(label, reflected, written)`: in a reflected term each
  slot's variable is replaced by its value; the other holes are numbered
  again from zero; and each node that has no hole left is rebuilt as a
  stored node with its marker. A term whose only holes were slots comes
  out as the stored value, the same bytes as the node writer gives for
  the same term with the values as children.
- `reflect_receive_pattern_with(theory, term, holes, written)` in
  `f1r3lang_ddl.rs` is the entry. `reflect_receive_pattern` is the same
  with no slots, and is what the node calls today.

It does not call the compiler, because a compile inside a compile would
pick up the thread's elaboration and seal the literal.

**A text that makes rholang's parser or normalizer panic is a refusal.**
`written_value` catches the panic and refuses with the text and the
kind: "`1p65536` is not a FixedPoint: rholang's compiler stopped on it".
Tested, and that the next value on the thread is read as before.

**When it is wired** (rulings of 2026-12-21): the term comes from
`dynamic_syntax_to_ground_term_with_slots` (mettail `L-driver` at
`8bfcfeb6`), which takes the slot set and so admits a scalar written
under a binder; and the five label rules that remain in the leaf rewrite
are removed in the same commit, not before.

**Not wired.** The node links mettail at `caba9e1`, whose parser has no
slots. The fill is reached only by tests until the pin moves to the
driver: then the theory check passes the driver's table to the entry.

**Under a binder.** B's conversion refuses a hole under a binder, so a
scalar written under a binder is refused there until the conversion
knows a slot from a hole. The fill has no such limit.

## What changes in G-1 when this lands

- **Done: the rule "an integer label becomes `g_int` when it fits" is
  removed.** An integer label carries no width and keeps its labelled
  form.
- The Boolean, text, big-integer, big-rational and fixed-point labels are
  still rewritten to rho values. With slots no parse delivers them for a
  ground sort; whether they go too is for the manager.
- Nothing changes in the reader, in the node writer or in the stored
  bytes of a term with no literal.

## Cost

One compile of a few bytes of rholang for each literal leaf, when the term
is compiled. Not measured. If it shows in counts, the alternative is a
text entry to the functions under `normalize_ground` and to the parser's
literal rules, which is a change in two places that must then be kept the
same as rholang's.

## A literal that makes the compile panic: run

On the sheet as CA-28. Pinned in `rholang/tests/fixed_point_scale_spec.rs`:
the panic at 65,536 and at four thousand million as `should_panic`, the
stored bytes at three small scales, and the largest scale that compiles
as an ignored test that prints its time. Rholang's normalizer pads a fixed-point
fraction to the scale with a format width
(`ground_normalize_matcher.rs`, line 202). `Compiler::source_to_adt` on
the text alone, stable Rust 1.97.0, this two-core workspace:

| text | compile | stored bytes |
|---|---|---|
| `1p100` | 3 ms | 51 |
| `1p1000` | 5 ms | 429 |
| `1p10000` | 104 ms | 4,166 |
| `1p30000` | 970 ms | 12,472 |
| `1p60000` | 4,148 ms | 24,932 |
| `1p65535` | 4,565 ms | 27,230 |
| `1p65536` | **panic**: "Formatting argument out of range" | |
| `1p100000`, `1p4000000000` | the same panic | |

- **A scale of 65,536 or more panics the compile**, in rholang itself,
  with or without theories. The four-gigabyte string of Session B's
  objection 11 is not reached on this toolchain: the format width is
  refused first. It is one more input for the admission catch.
- **Below that the time grows as the square of the scale**: a 7-byte
  literal takes 4.6 seconds and stores 27 kilobytes. About 3,000
  allocations and 1.2 megabytes allocated at every scale; the peak above
  the start was the same 408 kilobytes.
- Not run: a long fraction with a large scale, which takes the other
  branch of that function.

## What the reader hands the checker for a ground value

Ruled on 2026-12-21. Session B agreed the spelling on the same day
(mettail `L-5-checker-collections` `215df16d`): the leaves are closed,
bind to a variable, and compare unequal when the kind or the string
differs. Built on `f1r3lang-ca/G-1-ground-leaves`; see
`G-1-ground-leaves.md`, "The reader and the checker's writer".

**Why.** The first G-1 reader gave the checker's own literal for `Bool`,
`Int` and `String`, and `Term::Other` for the rest. Session B ran the
checker: `Term::Other` makes every check undecided, so a `where` guard
over a term holding an `Int32` never fires.

**The three literals stay**: `Bool`, `Int`, `String`.

**Each of the other twelve kinds is an application of a reserved label
over one string literal.**

- The label is `^scalar/<Kind>`, with `<Kind>` one of the names in
  `SCALAR_SORTS`: `Uri`, `ByteArray`, `Int32`, `UInt8`, `UInt16`,
  `UInt32`, `UInt64`, `BigInt`, `BigRat`, `FixedPoint`, `Float64`,
  `Float32`.
- The argument is the lowercase hex of the value's encoded bytes as the
  store holds it in the child position: the encoding of the `Par` that is
  the one ground expression.
- No widening: `42` is the literal 42; `42i32` is `^scalar/Int32` over
  `2a03c0022a`. They differ by shape, by label and by bytes.

Computed on this branch:

| value | term |
|---|---|
| `42i32` | `^scalar/Int32("2a03c0022a")` |
| `42u8` | `^scalar/UInt8("2a03d8022a")` |
| `` `rho:id:ab` `` | `^scalar/Uri("2a0b220972686f3a69643a6162")` |
| the bytes `00ff` | `^scalar/ByteArray("2a05ca010200ff")` |
| `42n` | `^scalar/BigInt("2a049a02012a")` |
| `0.0f64` | `^scalar/Float64("2a0a91020000000000000000")` |
| `-0.0f64` | `^scalar/Float64("2a0a91020000000000000080")` |

**For Session B to confirm or change:**

1. The spelling `^scalar/<Kind>`, with a slash, as mettail's own reserved
   labels have (`^collection/1/..`). No version number in it.
2. The pattern side must give the same term. When a `where` condition
   spells `42i32`, the term the checker gets for it must be
   `^scalar/Int32("2a03c0022a")`. Only the node can make the hex, because
   only rholang's normalizer decides the bytes. So the node fills the
   slots of a condition's pattern as it fills a term's, and then reads the
   value back as above. mettail has nothing to compute.
3. The kind in the label is redundant with the bytes, which already hold
   the kind's field number. It is there so that the checker's sort of the
   leaf can be read from the label without decoding. If mettail sorts the
   leaf from the label, say which sort names it expects.

**The process leaf** (ruled, the same day): `^process` over one string
literal, the lowercase hex of the BLAKE3 hash of the stored process's
encoded bytes, the `Par` as the store holds it. The reader keeps a table
from hash to process for the length of one check, so that a term the
checker hands back can be written to the same bytes.

**What writes a checked term back today** (read, `f1r3lang_oslf.rs` at
`1e1c64bb`): three places, all inside one check, none of which stores or
sends what it writes.

- `match_` writes the subject to match it with the reducer's matcher, and
  reads the captured values back.
- `substitute` writes each bound value into an environment, substitutes
  into the template, and reads the result back.
- `NodeSchedule::substitution` writes the reduct only to take its encoded
  length as a charge.

So nothing a check writes outlives the check. The table is kept anyway,
as ruled. It matters for the third: without it the charge would count the
65 bytes of a hash where the store holds the process. These three call
sites are in Session S's half of the file; the table has to reach them.
