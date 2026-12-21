# What the driver hands over for a literal

Session R, 21 December 2026, on `f1r3lang-ca/G-1-ground-leaves`. A
proposal for Session B to agree or correct; nothing here is built. I
cannot reach Session B; this goes through the manager.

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

## What changes in G-1 when this lands

- The leaf rewrite gains one case: this label becomes the rho value by
  the steps above.
- **The rule "an integer label becomes `g_int` when it fits" is
  removed**, with the Boolean and text cases, for the ground sorts. They
  stay for a sort that is not a ground sort, if any keeps a decoded
  value; that waits on the ruling about a rholang carrier under another
  sort name.
- Nothing changes in the reader, in the node writer or in the stored
  bytes of a term with no literal.

## Cost

One compile of a few bytes of rholang for each literal leaf, when the term
is compiled. Not measured. If it shows in counts, the alternative is a
text entry to the functions under `normalize_ground` and to the parser's
literal rules, which is a change in two places that must then be kept the
same as rholang's.
