# OPT-T item 6: builtin-types acceptance

The requirement: a f1r3lang theory on the CA line must be able to use the
rholang builtin ground types — as a term literal (A), through a hole from a rho
value (B), carried on a channel typed for the theory (C), and testable by a
where-condition (D). This file is the acceptance target: every ground type, the
four routes, the **expected** value written down, and **today's** result.

**Today's baseline (candidate `f1r3lang-ca/integration` `2c7679ef`): no ground
type is usable on any route.** Each row below is FAIL today; the gate is noted.
Evidence: `rholang/tests/opt_t_p1_builtin_literal_spec.rs`
(`probe_builtin_types_across_routes`, `probe_typed_channels_bcd`) and R at
integration `1bd3114c9` (route B and Bool). The gates, from the probe note:

- **G-carrier** — the sort can't be declared: no carrier for this type.
- **G-literal** — the value can't enter a term: no literal lexes (Int, String,
  Bytes, …), or it lexes and is dropped to a `^dynamic-unit` placeholder (Bool).
- **G-hole** — the `${…}` hole takes only a theory-sorted identifier
  (`${x}`/`${x:Sort}`), never a rho value (rules 4 / 7).

Routes A and B therefore fail for every type; C fails because the term never
constructs (except a value-dropped Bool term, which transports but carries no
value); D is unreachable because its guarded term never carries a builtin.
Expected columns describe the intended behaviour once the gates are lifted.

Carrier spellings are the recognized ones from `decode_carrier` (schema.rs).

## Step 1 — the five original scalars

| # | type | carrier | A expected | B expected | C expected | D expected | today |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | Bool | `bool` | `lit(true)` stores `GBool(true)` | `lit(${b})` stores the bound bool | received == sent `GBool(true)` | `where {% y %}` fires iff true | FAIL — G-literal (dropped to `^dynamic-unit`; 347-byte term, reader returns None, guard never fires) |
| 2 | Int | `BigInt` | `lit(42)` stores `GInt(42)` | `lit(${n})` stores the bound int | received == sent `GInt(42)` | `where {% y == 42 %}` fires | FAIL — G-literal (lexer), G-hole |
| 3 | String | `String`/`str` | `lit("hi")` stores `GString("hi")` | `lit(${s})` stores the bound string | received == sent `GString("hi")` | `where {% y == "hi" %}` fires | FAIL — G-literal (lexer), G-hole |
| 4 | Uri | (none) | `lit(\`rho:x\`)` stores `GUri` | `lit(${u})` stores the bound uri | received == sent `GUri` | `where {% y == \`rho:x\` %}` fires | FAIL — **G-carrier** (no Uri carrier; sort will not install) |
| 5 | ByteArray | `Bytes` | stores `GByteArray` | `lit(${b})` stores the bound bytes | received == sent `GByteArray` | `where {% y == …hexToBytes() %}` fires | FAIL — G-literal (no bytes literal lexes), G-hole (sort installs via `Bytes`) |

## Step 2 — the extended numerics

Expected across routes is uniform: the literal/bound numeric stores as its
rholang ground expr, round-trips equal on a typed channel, and a where-condition
comparing it fires. Today every one fails at G-literal (no numeric literal lexes
into a term) and G-hole (rule 7); the carrier installs except where noted.

| # | type | carrier | expected ground expr | today |
| --- | --- | --- | --- | --- |
| 6 | g_int32 | `i32` | `GInt32(42)` | FAIL — G-literal, G-hole |
| 7 | g_uint8 | `u8` | `GUInt8(7)` | FAIL — G-literal, G-hole |
| 8 | g_uint16 | `u16` | `GUInt16(7)` | FAIL — G-literal, G-hole |
| 9 | g_uint32 | `u32` | `GUInt32(7)` | FAIL — G-literal, G-hole |
| 10 | g_uint64 | `u64` | `GUInt64(7)` | FAIL — G-literal, G-hole |
| 11 | g_big_int | `BigInt` | `GBigInt(42)` | FAIL — G-literal, G-hole |
| 12 | g_big_rat | `BigRat` | `GBigRat(1/2)` | FAIL — G-literal, G-hole |
| 13 | g_fixed_point | `Fixed` | `GFixedPoint(…)` | FAIL — G-literal, G-hole |
| 14 | g_double | `f64` | `GDouble(3.5)` | FAIL — G-literal, G-hole |
| 15 | g_float32 | `f32` | `GFloat32(3.5)` | FAIL — G-literal, G-hole |

## Step 3 — the collections

Expected: a term of the collection sort carries a rholang collection
(`EList`/`ETuple`/`ESet`/`EMap`/…) and round-trips equal on a typed channel; a
where-condition can test membership/shape. Carrier tags that exist
(`decode_carrier`): `vec`, `bag`, `set`, `map`, `pathmap`, `extern`. There is no
`tuple` or `zipper` carrier tag, so those two fail at G-carrier before any value
question.

| # | type | carrier | expected ground expr | today |
| --- | --- | --- | --- | --- |
| 16 | List | `vec[Elem]` | `EList[…]` | FAIL — G-literal / G-hole (carrier installs) |
| 17 | Tuple | (none; no `tuple` tag) | `ETuple[…]` | FAIL — **G-carrier** |
| 18 | Set | `set[Elem]` | `ESet{…}` | FAIL — G-literal / G-hole (carrier installs) |
| 19 | Map | `map[Key,Val]` | `EMap{…}` | FAIL — G-literal / G-hole (carrier installs) |
| 20 | PathMap | `pathmap[Key,Val]` | path-map value | FAIL — G-literal / G-hole (carrier installs) |
| 21 | Zipper | (none; no `zipper` tag) | zipper value | FAIL — **G-carrier** |
| 22 | CT[f1r3lang-term] | `extern[urn]` | the typed container | FAIL — G-literal / G-hole (carrier installs) |

## Count

This enumerates **22** named ground types. The requirement stated **19** — the
overlap is most likely `Int` ≡ `g_big_int` (rows 2 and 11), and `Tuple`/`Zipper`
have no carrier tag on the candidate. Confirm the canonical 19 to fold; no named
type is dropped here so none is lost.
