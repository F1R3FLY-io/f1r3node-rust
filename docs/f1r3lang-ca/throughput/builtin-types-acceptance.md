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

### Expected-value rulings (authoritative; not my own derivation)

These set what the expected columns mean. Two of them are expected *refusals /
errors* — the right behaviour, recorded as such, not as a gate failure:

- **The process is a ground type.** `F1r3langProc` is a 22nd ground type:
  opaque, and it enters a term only **through a hole** (row 22).
- **Collection elements enter through a hole.** A term of any theory is a
  collection element only through a hole — never written as a literal inside
  the collection. So the collection carriers (Step 3) carry theory-term
  elements via holes.
- **A bare ground value as the whole term is an expected refusal.** On a typed
  channel, a term that is a bare ground value (the exported sort being the
  ground carrier itself, no constructor) is **refused by name**. That refusal
  is the intended behaviour — recorded as PASS (expected refusal), not FAIL.
- **A wrong-typed value in a ground-sorted hole is an expected deploy error.**
  Supplying a value of the wrong type to a ground-sorted hole **fails the
  deploy with an error** — intended; recorded per scalar below as an expected
  error.

## Step 1 — the original scalars

`Int` is the same ground type as `g_big_int` (#10), so it is shown here as an
alias and not counted again.

| # | type | carrier | A expected | B expected | C expected | D expected | today |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | Bool | `bool` | `lit(true)` stores `GBool(true)` | `lit(${b})` stores the bound bool | received == sent `GBool(true)` | `where {% y %}` fires iff true | FAIL — G-literal (dropped to `^dynamic-unit`; 347-byte term, reader returns None, guard never fires) |
| — | Int → alias of `g_big_int` (#10) | `BigInt` | `lit(42)` stores `GInt(42)` | `lit(${n})` stores the bound int | received == sent `GInt(42)` | `where {% y == 42 %}` fires | FAIL — G-literal (lexer), G-hole |
| 2 | String | `String`/`str` | `lit("hi")` stores `GString("hi")` | `lit(${s})` stores the bound string | received == sent `GString("hi")` | `where {% y == "hi" %}` fires | FAIL — G-literal (lexer), G-hole |
| 3 | Uri | (none) | `lit(\`rho:x\`)` stores `GUri` | `lit(${u})` stores the bound uri | received == sent `GUri` | `where {% y == \`rho:x\` %}` fires | FAIL — **G-carrier** (no Uri carrier; sort will not install) |
| 4 | ByteArray | `Bytes` | stores `GByteArray` | `lit(${b})` stores the bound bytes | received == sent `GByteArray` | `where {% y == …hexToBytes() %}` fires | FAIL — G-literal (no bytes literal lexes), G-hole (sort installs via `Bytes`) |

## Step 2 — the extended numerics

Expected across routes is uniform: the literal/bound numeric stores as its
rholang ground expr, round-trips equal on a typed channel, and a where-condition
comparing it fires. Today every one fails at G-literal (no numeric literal lexes
into a term) and G-hole (rule 7); the carrier installs. `g_big_int` (#10) is the
canonical `Int`.

| # | type | carrier | expected ground expr | today |
| --- | --- | --- | --- | --- |
| 5 | g_int32 | `i32` | `GInt32(42)` | FAIL — G-literal, G-hole |
| 6 | g_uint8 | `u8` | `GUInt8(7)` | FAIL — G-literal, G-hole |
| 7 | g_uint16 | `u16` | `GUInt16(7)` | FAIL — G-literal, G-hole |
| 8 | g_uint32 | `u32` | `GUInt32(7)` | FAIL — G-literal, G-hole |
| 9 | g_uint64 | `u64` | `GUInt64(7)` | FAIL — G-literal, G-hole |
| 10 | g_big_int (= `Int`) | `BigInt` | `GBigInt(42)` | FAIL — G-literal, G-hole |
| 11 | g_big_rat | `BigRat` | `GBigRat(1/2)` | FAIL — G-literal, G-hole |
| 12 | g_fixed_point | `Fixed` | `GFixedPoint(…)` | FAIL — G-literal, G-hole |
| 13 | g_double | `f64` | `GDouble(3.5)` | FAIL — G-literal, G-hole |
| 14 | g_float32 | `f32` | `GFloat32(3.5)` | FAIL — G-literal, G-hole |

## Step 3 — the collections

Expected: a term of the collection sort carries a rholang collection
(`EList`/`ETuple`/`ESet`/`EMap`/…) and round-trips equal on a typed channel; a
where-condition can test membership/shape. **A theory term is a collection
element only through a hole** (ruling) — elements are never written as literals
inside the collection. Carrier tags that exist (`decode_carrier`): `vec`, `bag`,
`set`, `map`, `pathmap`, `extern`. There is no `tuple` or `zipper` carrier tag,
so those two fail at G-carrier before any value question.

| # | type | carrier | expected ground expr | today |
| --- | --- | --- | --- | --- |
| 15 | List | `vec[Elem]` | `EList[…]` | FAIL — G-hole (elements enter through a hole; carrier installs) |
| 16 | Tuple | (none; no `tuple` tag) | `ETuple[…]` | FAIL — **G-carrier** |
| 17 | Set | `set[Elem]` | `ESet{…}` | FAIL — G-hole (carrier installs) |
| 18 | Map | `map[Key,Val]` | `EMap{…}` | FAIL — G-hole (carrier installs) |
| 19 | PathMap | `pathmap[Key,Val]` | path-map value | FAIL — G-hole (carrier installs) |
| 20 | Zipper | (none; no `zipper` tag) | zipper value | FAIL — **G-carrier** |
| 21 | CT[f1r3lang-term] | `extern[urn]` | the typed container | FAIL — G-hole (carrier installs) |

## Step 4 — the process

| # | type | carrier | expected | today |
| --- | --- | --- | --- | --- |
| 22 | F1r3langProc | opaque (the process) | enters a term **only through a hole**; carried opaque, round-trips equal on a typed channel | FAIL — G-hole (the `${…}` hole admits no process value) |

## Expected refusals and errors (rulings, not gate failures)

These behaviours are the **intended** ones; where the candidate already produces
them they are PASS, not FAIL.

- **Bare ground value as the whole term, on a typed channel → refused by name.**
  A theory whose exported sort is the ground carrier itself (no constructor
  wrapping), sent on a channel typed for it, is refused by name. Expected:
  refusal. Today: **PASS (expected refusal)** — per ruling.
- **Wrong-typed value in a ground-sorted hole → deploy error, per scalar.**
  Supplying a value of the wrong type to a ground-sorted hole fails the deploy
  with an error. Expected: a deploy error. Today: **PASS (expected error)** —
  per ruling, for each carrier-bearing scalar:

  | hole sort | wrong value | expected |
  | --- | --- | --- |
  | `bool` | `42` | deploy error |
  | `BigInt` | `true` | deploy error |
  | `String` | `42` | deploy error |
  | `Bytes` | `42` | deploy error |
  | `i32` / `u8` / `u16` / `u32` / `u64` | `true` | deploy error |
  | `BigRat` / `Fixed` / `f32` / `f64` | `true` | deploy error |

## Count

The canonical set is **22** ground types (rows 1-22): 4 original scalars (`Int`
folded into `g_big_int`), 10 extended numerics, 7 collections, and
`F1r3langProc` as the 22nd. The two expected-refusal/error rulings above are
behaviours, not additional ground types.
