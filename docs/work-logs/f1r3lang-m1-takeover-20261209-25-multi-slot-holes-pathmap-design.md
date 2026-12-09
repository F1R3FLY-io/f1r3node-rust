> **Record of the F1R3Lang M1 takeover of 2026-12-09** (pgmcp epic 5996, milestone 7397).
> A read-only design agent of the takeover session wrote this report (owner rulings Q3-REVISIT and Q4-REVISIT).
> `[WORKSPACE_ROOT]` is the directory that holds the campaign checkouts.
> **Status:** Design input. The owner answered section 10 on 2026-12-09: OQ1 (b), OQ2 (a), OQ3 (a), OQ4 (a), OQ5 (a), OQ6 (a) and OQ8 (a). For OQ7 the owner chose (b): latent FLT activation is in M1, and a separate design pass covers it.

# M1 design pass: PathMap traversal, multi-slot lookahead, endpoint-typed holes and running fills

The report uses these short names:
- R = [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust
- N = [WORKSPACE_ROOT]/f1r3node-rust-f1r3lang
- OC = R/rholang-runtime/src/speculation/occurrences.rs
- SV = .../speculation/server.rs
- IP = .../speculation/installed_provider.rs
- LI = R/rholang-runtime/src/language_install.rs
- PJ = R/rholang-runtime/src/semantic_service/projection.rs

Marks: V means I read it at the cited line. I means inferred. Designs 23 and 24 are cited, not restated. I changed no files and wrote nothing to the tracker.

## 0. Summary

1. There is one evaluator and one kernel. Every conversion calls `run_projection` (PJ:521-678), which calls `execute_rule_projection_accounted` (PJ:560) (V).
2. The PathMap visitor stays in R. It extends the v2 child numbering of OC and uses the public codec API of N `models`. The N `models` crate does not change (I).
3. Multi-slot reuses the explorer. The Rocq configuration is already a list of slots (InstalledLookaheadEveryTrace.v:54-56) (V). The new work is in the provider, the envelopes and the lowering.
4. A new v4 envelope carries language-handle grants. Grants authorize FLTs in data positions and FLTs in a re-sent state. A fingerprint only selects a grant.
5. Endpoint holes use a versioned record in rholang-runtime. grammar-core does not change. Only the optional surface syntax needs the heavy `languages` rebuild.
6. A running fill is a peek port or a foreign child slot. The guest reads it at its first rule step. Guest terms stay free of unforgeable names.
7. The estimate is 53-75 engineer-days. Without running fills it is 42-59. Section 10 has eight owner questions.

## 1. Verified baseline

| Fact | Evidence |
|---|---|
| A nonempty PathMap or any zipper stops the scan with OpaquePathMap, also in host-only subjects | OC:530-531 (V) |
| An occurrence borrows its term | OC:67-71 (V) |
| A nested composite Par that holds a reflected expr is refused | OC:376-384 (V) |
| The scan child order is different from the N table | OC:1-9, N/models/src/rust/rholang/par_children.rs:300-305 (V) |
| The N visitor decodes keys but has no paths, and it does not decode zipper cursors | par_children.rs:242-246, :680-864 (V) |
| The codec API is public | canonical_path.rs:1595, :1819; pathmap_integration.rs:97-104, :263; rhoapi_ext.rs:521, :531, :2499; par_children.rs:84-103 (V) |
| rholang-runtime already uses typed-arena | R/rholang-runtime/Cargo.toml:449 (V) |
| The provider accepts exactly one binding | IP:99-100 (V) |
| One top-level guest with a host part already works through v3 | IP:315-341, :348-382 (V) |
| The v3 parser accepts one claim only | SV:1646-1648 (V) |
| The lowering refuses a second direct FLT | rholang_ast.rs:3622-3625 (V) |
| Guest edges keep the host state and get an empty sleep set | search.rs:1399-1415 (V) |
| A guest provider forces EveryTrace | search.rs:936-946 (V) |
| A reduction that raises an error becomes a failure leaf | search.rs:83, :1391-1393 (V) |
| The N reducer keeps only EVar and EMethod expressions in process position. It drops every other expression, a reflected FLT root included, and gives no error. The `Undefined term` arm at reduce.rs:2370 never receives such an expression. Report 27 section 1 has the evidence. | N/rholang/src/rust/interpreter/util/mod.rs:145-154, reduce.rs:2333-2373 (V) |
| The parser hole record holds only an id and a category | R/grammar-core/src/runtime.rs:78-82 (V) |
| Host input today is Boolean or String | PJ:86-89, :305-370 (V) |
| UniqueValue returns Ambiguous when outputs differ | PJ:644-658 (V) |
| TheoryMorphismV1 has no runtime consumer | R/grammar-core/src/language_core.rs:748-756 (V), design 06 (V) |
| A cross-language fill needs a morphism, or a projection to a constructor of the target | FLT FIPS 509, 664-665, 801-805, 816-822 (V) |
| A composite reduces by per-child dispatch with one cross-language fuel budget | FLT FIPS 826-838, 860-863 (V) |

## 2. Semantics and the Rocq plan (model before code)

**D9 boundary.** Rocq models positions, paths, rosters, steps, fills and publication. The codec, the kernel, the RSpace COMM and reification stay explicit section hypotheses. Metering is not modeled (D11/D12).

### 2.1 New file: LookaheadOccurrencePaths.v

**Context:**
- Types and functions: `Bytes`, `Node`, `decode : Bytes -> option Node` and `encode`.
- Hypotheses: `decode_encode`, `encode_decode` (canonical form) and a size bound for decoded keys.

**Model:**
- A node has plain children, map entries (key bytes and an optional value), cursors (kind and segments) and reflected exprs.
- A path is a `list nat`. An entry expands where it occurs: first the key, then the value. A zipper gives its entries, then its cursor elements.

**Theorems:**
- `child_path_functional` and `child_path_injective`: one path names one position, and two positions have two different paths.
- `scan_sound` and `scan_complete`: the scan reports exactly the maximal reflected roots. This includes roots inside keys, values and cursor elements.
- `scan_strictly_sorted` and `scan_prefix_free`: these match the Rust assertion in OC:221-260 (V).
- `malformed_refuses_whole_scan`: one bad key, cursor kind or segment gives an error and no roster.
- `encoded_subject_scan_total`: if `encode` produced every reachable key, no codec error can occur.
- `scan_fuel_sufficient`: fuel that is at least the input measure is enough. Exhaustion is a refusal.

### 2.2 New file LookaheadMultiSlot.v, and edits to InstalledLookaheadEveryTrace.v

This file imports design 23's LookaheadBoundedTraces.v (`Edge`, `grow` and `continuation_law`).

**Theorems:**
- `guest_step_frame`: a step of slot i changes only slot i. It extends `guest_fire_preserves_owner_sort_and_host` (:590) (V).
- `host_step_preserves_slots`.
- `roster_is_union`: the edges are the host edges plus, for each slot, each proof once.
- `slot_dispatch_under_own_handle`: each guest edge of slot i carries the handle of slot i.
- `every_trace_multi`: EveryTrace exploration equals `grow` over the union relation.
- `multi_split_rejoin`: this generalizes `exact_split_rejoin` (:1485) (V) to a strictly sorted set of indexes.
- `reroot_roundtrip`: `readmit (view c) = Some c`. This discharges the design 23 hypothesis `saturate (view f) = inl f` for lists of slots.
- `continuation_law_multi`: `[n]` followed by `[k]` equals `[n+k]` up to a renaming of sandbox names.
- `grant_selects_unique_handle` and `data_occurrence_never_fires`.

**Edits to InstalledLookaheadEveryTrace.v:**
- Update the header at :10-19, which says one root or one expr (V).
- Add `LiveChild (index hole)` to `CompositeLocator` (:1429-1500).

### 2.3 New file: EndpointHoles.v

The model has `Endpoint := Own | Host e | Foreign l c` and `Conversion := Identity | Project p | Chain p1 h p2`.

**Theorems:**
- `chain_well_formed_iff_shared_endpoint`: the output endpoint of p1 equals the input endpoint of p2 under one committed host signature.
- `fill_admitted_iff_unique_complete`: only one uniform, complete result admits a fill.
- `chain_retains_both_receipts` and `chain_one_budget`.
- `fill_never_parses`: the path that admits a fill has no parse step.
- `pattern_conversion_non_firing`: a failed capture conversion binds nothing.
- `out_of_domain_fill_refused`: the carrier domain of design 24 is a hypothesis.

### 2.4 New file: RunningFills.v

The model has `LiveSlot := template * list (hole * source)` and `Source := Port name | Child slot`.

**Theorems:**
- `resolution_reads_current`: a fused step uses the converted current values of its sources.
- `resolution_is_peek`: a guest edge keeps the host state.
- `no_value_no_edge`: when no datum is present, or the result is unmapped, there is no edge.
- `resolution_failure_aborts`: a refusal, an ambiguous result or an unforgeable name gives one aborted edge (OQ3).
- `resolved_slot_is_closed`: the successor has no live holes, and its children are dropped.
- `every_resolution_point_enumerated`: for each interleaving of source steps, some trace resolves at that point.
- `marker_holds_resolution_receipts`.

### 2.5 Wiring and gates

- Add each file to R/formal/rocq/runtime_grammar/_CoqProject and to `RUNTIME_GRAMMAR_SECURITY_MODULES` (runtime_grammar/Makefile:11-97) (V), as design 23 does.
- Add focused targets after R/formal/Makefile:115-116, in the same style (V):
  - `rocq-runtime-lookahead-occurrence-paths`
  - `rocq-runtime-lookahead-multi-slot`
  - `rocq-runtime-endpoint-holes`
  - `rocq-runtime-running-fills`
- Gate each batch with two commands. They must show no Axiom, Parameter, Admitted or admit.
  - `make -C formal check-capped FORMAL_CAPPED_TARGET=rocq-runtime-grammar` (:107-108) (V)
  - `make -C formal check-capped FORMAL_CAPPED_TARGET=rocq-critical-zero-admission` (:214-216) (V)
- Record receipts in `evidence/<date>-<theory>-r1/` and `property-maps/<Theory>.json`. Use the keys of InstalledSharedRoute.json (V).

## 3. Design

### 3.1 PathMap and zipper traversal (12033, 12034, 12035)

**Visitor (OC):**
- Keep the v2 numbering. An EPathMap expands at the position of its expr.
- Each entry gives its decoded key, then its value in map mode, in canonical trie order.
- An EZipper gives its PathMap entries, then one child for each cursor element.
- Keep decoded nodes in a `typed_arena::Arena<Par>`.
- A child is `Subject(&'a Par)` or `Arena(&'s Par)`. An occurrence holds a `Cow<'a, Par>`.
- Read the entries in one of two ways. Choose after a check of the clone cost (I).
  - `EPathMap::into_owned_parts` on a clone
  - the `EntryTrie::set_trie` and `map_trie` read zippers
- Charge each key length to the existing `ReflectedCodecBudget` before decoding. This is the existing accounting seam (D11/D12).
- To decode a cursor:
  1. Get the kind from `CursorKind::from_wire`, or refuse.
  2. Refuse a Bare cursor unless it has exactly one segment.
  3. Require `segment_extent(seg) == Some(seg.len())` for each segment.
  4. Decode the elements with `decode_trie_path(concat ++ [0x00])`.
- A nested composite Par gives one synthesized child for each reflected EList expr. This replaces the refusal at OC:376-384 below the root.
- The root keeps `skip_reflected_exprs` and the `["expr", i]` locator.
- `term_at_path` (OC:265-282) follows the same numbering and returns a `Cow`.
- Existing valid paths do not move, because all three new shapes are refused today (I, from OC:376-384 and :530-531).

**Classes (12034).** The field that holds an occurrence sets its class:

| Class | Fields |
|---|---|
| TopLevel | the root, or a top-level expr |
| Latent | receive body, `new` body, match case body, `if` branch |
| Pattern | receive pattern, match pattern, connective |
| Data | all other fields, including keys, values and cursor elements |

**Admission:**
- v1 refuses any occurrence. This does not change (SV:470-475).
- v2 still needs a claim on every occurrence path (SV:480-497).
  - A claim on a Data occurrence becomes an `AdmittedDataOccurrence`.
  - A claim on a Latent occurrence is refused (OQ7).
  - A claim on a Pattern occurrence is refused until a sandbox test shows that installed patterns match (risk 3).
- P2 separates the one active binding from the Data bindings before the check at IP:99-100.
- A host-only subject that holds PathMaps now passes with an empty roster.

**A returned state that holds PathMaps:**
- A leaf state is `reify(host).append(slots)` (IP:248-311) (V). PathMaps in pending sends stay EPathMap values (I).
- The runtime encoder wrote every key. `encoded_subject_scan_total` and a proptest show that a new scan has no codec error.
- A stored reply keeps its traces as set keys (delivery.rs:2007-2008) (V).
- The composite states in those traces become synthesized children. Their FLTs are Data under a grant.

### 3.2 Multi-slot lookahead (8999, the dispatch side of 12025, new records)

**Parts of M2 record 9710 that M1 needs now:**

| 9710 clause | Needed in M1 |
|---|---|
| every structural location, including PathMap keys | yes, section 3.1 |
| exact handle, owner, category, context and provenance | yes, for slots and Data |
| refuse malformed, ambiguous, overlapping or unowned shapes before the sandbox | yes |
| transported, multiple-owner and typed-hole cases | yes |
| nested FLTs (Latent activation) | no, stays M2 |
| charge invariants | no, metering follows ca-canary |
| Rocq model, proptests, deep and malformed tests, refusal matrix | yes, for the M1 positions |

**Authorization:**
- v2 keeps per-path claims. The shape does not change.
- v3 accepts many claims with strictly increasing expr indexes. Two rules go:
  - the one-claim rule at SV:1646-1648
  - the one-occurrence rule in `admit_top_level_subject` (SV:524-568) (V)
- v4 is new: `[4, subject, grants, claims]`.
  - A grant is a language handle.
  - A claim is `[["expr", i], grant, category, 0]` and is optional.
  - An unclaimed top-level FLT becomes a slot under the one grant with its language fingerprint. Its category comes from its root constructor (I, OQ1).
  - A Data FLT needs exactly one matching grant.
  - Equal handles count as one grant.
  - Two different handles for one fingerprint need explicit claims, and a Data FLT with that fingerprint is refused.
- Rights:
  - A slot needs Reduce, as in IP:156-174 (V).
  - Data needs a live grant. Data never fires and never matches, so it uses no other right.
  - Each conversion leg needs Match and Bridge, as `prepare_projection` does (PJ:176-288) (V).
- A nonzero context is still refused (SV near :579) (V).
- `InstalledLookaheadPublication` checks every slot handle and every grant handle again at the produce commit (SV:1101-1113) (V).

**Explorer:**
- `Node` keeps its shape. The `guest` field holds k slots in locator order.
- `complete_roster` runs `execute_step_roster_accounted` for each slot under its own handle and sort. A successor replaces one slot only.
- Host COMMs come from E(S), as today. `after_host_comm` only recomputes the public configuration.
- At each node, the siblings are all host COMMs and all guest edges. BFS expands every sibling.
- There are no sleep sets. Each interleaving is a separate trace.
- The public configuration is `reify(host).append(slot exprs)`.
- The locator of slot i is `["expr", h + i]`, where h is the number of host exprs (I: h is 0).
- `[0]` returns `[P, S]`. S is the composite after host saturation and slot admission (design 23).
- The FIPS reply does not change (design 23 `fips_success`).
- The continuation law holds by `reroot_roundtrip`, because the provider keeps no hidden state between steps.
- `staged_guest` (IP:107) lives only between `prepare_host_program` and `initial` (V).
- Each operation gets one budget from the limits of the slot language, as `metered` does (IP:115-154) (V).

**Lowering:**
- Collect every direct FLT and every staged construction in the payload.
- Emit v4: the distinct selectors become grants, and the top-level placeholders become claims.
- Keep the v2 Root form for a subject that is one root.

### 3.3 Endpoint-typed holes (12025, 12026)

The record lives in rholang-runtime. A hole id is its key:

```rust
pub struct HoleSpecV2 { pub id: u32, pub own: Option<CategoryId>, pub endpoint: HoleEndpointV2, pub conversion: HoleConversionV2, pub reading: HoleReading }
pub enum HoleEndpointV2 { Own, Host(HostEndpoint), Foreign { grant: u32, category: String } }
pub enum HoleConversionV2 { Identity, Project { name: Option<String> }, Chain { first: Option<String>, shared: HostEndpoint, second: Option<String> } }
pub enum HoleReading { Snapshot, PeekPort, Child }
```

`HostEndpoint` is `ScalarCodec` (PJ:86-89) today. It becomes `HostEndpointV3` after design 24.

- The parser still sees only the own category (runtime.rs:78-82). grammar-core does not change.
- Construction (LI:2063-2282):
  1. Do the existing fill-set check.
  2. Convert each fill whose endpoint is not Own.
  3. The existing admission at LI:2265-2279 then checks the owner and the category.
- A Host fill uses one HostToGuest projection under the construction handle, with policy UniqueValue.
- A Foreign fill uses two legs with one budget, and keeps both receipts:
  1. GuestToHost under the foreign grant
  2. HostToGuest under the construction handle
- Both images must have equal `host_signature_fingerprint` and `host_codec_profile_fingerprint` (PJ:461-462) (V).
- When no projection is named, the selector uses the unique applicable relation from the endpoint to the own category (FLT FIPS 779) (V).
- Without new syntax, the kind of the fill gives the endpoint: GString, GBool or a reflected tag.
- Receive patterns (LI:2287-2510): the capture plan converts the captured subterm before it binds it. A failure is a non-firing (FLT FIPS 752-754) (V).
- Lookahead subjects: snapshot holes convert at construction, so the slot is an ordinary term. Section 3.4 covers live holes.
- Wire: construct ABI 2 adds hole specs and a grant list to `[abi, handle, pieces, holes, root-category, fills, reply]` (LI:3205-3273) (V). The reply adds the receipts.
- host::Proc and structural endpoints wait for design 24 B3a.

### 3.4 Fills that keep running

**Recommended semantics (OQ2):**
- A construction with a live hole returns `[^live-slot-v1, fingerprint, template wire, sources]`.
  - A source is `["port", name]` or `["child", term, category]`.
  - The envelope holds no handle.
- Only a top-level slot can admit an envelope. Each child becomes a nested slot under its own grant (FLT FIPS 826-838) (V).
- The guest reads its fills at its first rule step. At that step the provider does three things:
  1. It resolves every live hole.
  2. It rebuilds the term with the existing construction graft. It caches the parsed template by its bytes (I).
  3. It asks the kernel for the roster.
- A port gives one choice for each datum, read by peek. When no datum is present, there is no edge.
- A child gives its current term through the chain. Children step until the parent resolves. After that, the provider drops them.
- The Rholang fill is the process that writes the port. That process keeps running in the host part.
- Step relation:
  - A child edge changes one child.
  - A fused edge selects one resolution and one rule proof.
  - Both kinds of edge keep the host state.
- EveryTrace puts the resolution at every reachable configuration.
- Trace nodes show the envelope until resolution and a reflected term after it.
- The proof marker (speculation.rs:964-990) (V) adds `[hole, source, datum digest or child key, receipts]` under a new domain tag. Old markers do not change.
- Resolution for each separate rule needs an opaque kernel leaf in grammar-core. That stays M2.

### 3.5 Continuation of returned states (risk 4 of design 23)

| Option | Syntax | Verdict |
|---|---|---|
| `x!(state)[k] using (h1, h2)` | new syntax, heavy rebuild | recommended (X1) |
| raw `@"^spec-all-v4"!([4, state, [*h]], *x)` | none | available after S1 |
| ``x!(regex:Computation`${state:Computation}`)[k]`` | none | single root only (runtime.rs:62-64) (V) |
| implicit lexical grants | none | reject: the lowering cannot know which names hold handles (I) |
| sealed token, or lookup of a handle by fingerprint | none | reject: it leaks or forges authority |

The handle is always a request input. The reply holds only traces.

### 3.6 Unforgeable names (ruling 9290)

- Guest terms and conversion outputs hold no unforgeable names. The reserved FLT tags are the only GPrivate values.
- A fill that holds GPrivate, GDeployId, GDeployerId or GSysAuthToken is refused at construction.
- Ports and their writers create names only in the host part. The names come from the per-deploy split randomness (I).
- A port name is stored in the envelope, never in a guest term.
- A datum that holds a name aborts the branch at resolution (OQ3).
- Host parts can hold names. The design 23 law holds up to a renaming of sandbox names.
- A re-sent state keeps its old names as constants. Admission checks again that the slots hold no names.

## 4. Rust edits

**Heavy rebuild.** No core batch edits grammar-core, ast, prattail, runtime or macros. Only X1 edits `languages`, and maybe the runtime FltNode (I).

All core edits are in the rholang-runtime crate:

| File | Lines | Change |
|---|---|---|
| OC | 25-38 | Add `MalformedPathMapKey(CodecError)` and `MalformedZipper`. Remove `OpaquePathMap`. |
| OC | 67-71 | Change the term to `Cow<'a, Par>`. Add `class`. |
| OC | 221-260, 265-282, 294-337, 366-576 | Arena visitor, entries, cursors, composite children, `^live-slot-v1` head |
| SV | 464-692 | Classes, Data occurrences, many v3 claims |
| SV | 1566-1670 | Many v3 claims. New `parse_envelope_v4_with_charge`. |
| IP | 99-113, 315-630 | Slot plan, k slots, live slots, children |
| speculation.rs | 612-664, 964-990, 1021-1036 | `LiveChild` locator, version 2 marker, `GuestSlotState.live` |
| service.rs | 402-461 | Provider built with slots, Data and the live plan |
| lookahead.rs | 213-317 | `LookaheadGrant`, `spec_*_request_v4` |
| rholang_ast.rs | 3590-3641, 4299-4361 | Many bindings, v4 emission |
| LI | 2063-2282, 2287-2510, 2575-2579, 3205-3353 | `HoleSpecV2`, conversions, ABI 2 |
| PJ | new code near 176-288 | `convert_fill` and `convert_chain`, built on 133-164, 305-428 and 521-678 |
| search.rs | 1399-1415 | No change. Add a debug assertion that guest edges keep the host state. |

Key before and after code:

```rust
// OC:530-531 before
Some(EPathmapBody(pathmap)) if pathmap.is_empty() => {},
Some(EPathmapBody(_) | EZipperBody(_)) => return Err(ScanError::OpaquePathMap),
// after
Some(EPathmapBody(pathmap)) => push_entries(&mut children, pathmap, arena, budget)?,
Some(EZipperBody(zipper)) => {
    if let Some(pathmap) = zipper.pathmap.as_ref() { push_entries(&mut children, pathmap, arena, budget)?; }
    push_cursor(&mut children, zipper, arena, budget)?;
},

// IP:99-100 before
if bindings.len() != 1 || !bindings[0].path.is_empty() || bindings[0].context != 0 {
    return Err(refuse("installed lookahead currently requires one closed root binding"));
}
// after: sorted locators, context 0, acyclic children
let plan = SlotPlan::admit(slots, data, live)?;

// rholang_ast.rs:3622-3625 before
if chosen.is_some() { return Err(RholangAstLowerError::LookaheadCompositeBinding(
    "multiple directly staged FLTs require distinct owner bindings")); }
// after
chosen.push(DirectLookaheadBinding::TopLevel { owner, placeholder });

// LI:2103-2106 after: the parser record does not change
runtime_holes.push(RuntimeTemplateHole { id: hole.id, category: resolve_category(core, hole.category.as_deref())? });
hole_specs.push(HoleSpecV2::admit(core, hole, &grants)?);
```

N changes only in tests.

## 5. Tests

**R unit tests and proptests.** Use `cargo test -p rholang-runtime --lib speculation::` and `semantic_service::` (I: the feature flags are not checked).

- P1:
  - `set_and_map_key_flts_are_found`
  - `map_values_follow_trie_order`
  - `deep_keys_scan_on_a_small_stack`
  - `malformed_key_refuses_whole_scan`, with input through legacy field 8
  - `unknown_cursor_kind_refuses`
  - `bare_cursor_needs_one_segment`
  - proptests `paths_injective_and_strictly_increasing`, `term_at_path_agrees_with_scan` and `reified_state_rescans`
  - These tests replace `nonempty_pathmap_refuses_instead_of_hiding_an_occurrence`.
- P2: `v1_refuses_hidden_key_flt`, `v2_key_claim_is_inert_data`, `latent_claim_refuses`.
- S1:
  - `slot_step_changes_one_slot`
  - `roster_has_every_slot_proof`
  - `publication_rechecks_every_handle`
  - `v4_two_handles_one_fingerprint_refuse_data`
  - proptest `multi_split_rejoin_roundtrip`
- H1, H2 and H3:
  - `host_string_fill_projects`
  - `ambiguous_fill_refuses`
  - `pattern_capture_projects`
  - `fill_text_is_never_parsed`
  - `name_in_fill_refuses`
  - `chain_needs_shared_endpoint`
  - `chain_keeps_both_receipts`
  - `chain_wrong_direction_refuses`
- F1:
  - `live_hole_waits_without_datum`
  - `each_datum_is_one_edge`
  - `resolution_keeps_host`
  - `resolved_slot_has_no_live_holes`
  - `marker_has_resolution_receipts`
- C1: `continuation_law_multi_slot`, `live_envelope_readmits`.

**N public tests.** They go in N/node/src/rust/api/repl_grpc_service.rs, mod prepared_route_tests (:197) (V). They have no comments. They use the helpers that design 23 lifts.

- P2:
  - `public_lookahead_accepts_host_only_pathmap`
  - `public_lookahead_refuses_unclaimed_key_flt_without_reply`, modeled on :552 (V). It uses the raw v1 channel, so S1 cannot change its result.
- S1:
  - `public_lookahead_two_regex_slots_every_interleaving`
  - `public_lookahead_grants_flt_in_pathmap_key`
  - `public_lookahead_two_languages_one_subject`
- H1 and H2:
  - `public_construction_projects_host_string`
  - `public_pattern_projects_capture`
  - `public_construction_chains_two_languages`
  - `public_construction_refuses_name_fill`
- F1: `public_live_fill_resolves_port_datum`, `public_live_fill_waits_for_datum`.
- C1: `public_lookahead_continues_multi_slot_state`.

Run them with this command (N/docs/node/f1r3lang-evaluation.md:238-243) (V):

`cargo +nightly-2026-09-03 test --locked -p node --no-default-features --features mettail-frontend --lib rust::api::repl_grpc_service::prepared_route_tests -- --nocapture --test-threads=1`

Source text cannot produce a malformed key. Those cases stay as R tests (I).

## 6. Documentation

- R/docs/design/plans/installed-gslt-lookahead-integration.md: add the classes, multi-slot, v4 and the refusal matrix. Lines 41-55 are the current model.
- R/docs/design/plans/gslt-projection-rules.md: add `HoleSpecV2`, how a chain runs, and live holes, after lines 541-559.
- R/docs/design/exploring/lookahead-traces-as-a-pathmap.md, §5 and §7: add the new scan of stored replies and grants for re-sent states.
- Update the header of InstalledLookaheadEveryTrace.v at :10-19.
- N/docs/node/f1r3lang-evaluation.md: add the new public tests and surface forms.
- N/docs/work-logs: add one work log for each batch.
- FLT FIPS (under review): give the owner proposed text for hole annotations, peek holes and `using`. Do not change the approved lookahead FIPS.

## 7. Tracker map

| Batch | Closes | Changes | New records (reason) |
|---|---|---|---|
| M0a | none | Amend the acceptance of 12033-12035 to cite the theorems. | none |
| P1 | 12033, 12035 | Change the 12033 component to OC with the public `models` API. Reason: the path domain, and D11/D12. | none |
| P2 | 12034, then 9364 | Add the refusal matrix to 9364. | none |
| M0b, S1 | none | Children of 8999. The 12029 lowering (design 23). | A: multi-slot under per-slot handles. No leaf covers k slots. B: v4 grants. v2 and v3 cannot give authority for Data or for re-sent states. |
| M0c, H1 | 12025 | none | none |
| H2 | 12026 (see OQ6) | none | none |
| H3 | none | Design 24 records | none |
| M0d, F1 | none | 8999 | C: running fills. This is new semantics. |
| X1 | none | The design 24 B2 window | D: hole syntax and `using` syntax. Heavy rebuild, OQ4 and OQ5. |
| C1 | none | The design 23 continuation records | It is part of B. |
| D1 | 8999, after 12025, 12026, A, B and C close | Split 9710. | E (M2): resolution for each rule, with opaque kernel leaves. |

Record 9710 keeps three items: Latent activation, charge invariants, and full proof of scanner termination. Its other clauses move to 12033-12035, A and B.

## 8. Batches

| # | Batch | After | Days | Heavy rebuild |
|---|---|---|---|---|
| 1 | M0a paths model | none | 3-4 | no |
| 2 | P1 visitor | M0a | 5-7 | no |
| 3 | P2 roster and N tests | P1 | 2-3 | no |
| 4 | M0b multi-slot model | design 23 Rocq | 3-4 | no |
| 5 | S1 multi-slot, v3, v4, lowering | M0b, P2, design 23 Rust | 7-10 | no |
| 6 | M0c holes model | none | 2-3 | no |
| 7 | H1 hole record, ABI 2, host scalars | M0c, preferably design 24 B3a | 5-7 | no |
| 8 | H2 foreign chain | H1 | 4-5 | no |
| 9 | H3 host::Proc and structural endpoints | H1, design 24 B3a and B4a | 2-3 | no |
| 10 | M0d running-fill model | M0b, M0c | 3-4 | no |
| 11 | F1 running fills | S1, H2, M0d | 8-12 | no |
| 12 | X1 surface syntax | OQ4, OQ5, the design 24 B2 window | 4-6 | yes |
| 13 | C1 continuation | S1, F1, design 23 tests | 2-3 | no |
| 14 | D1 docs and receipts | all | 3-4 | no |

**Total:** 53-75 engineer-days.

**Order against designs 23 and 24:**
- The paths track (batches 1-3) and the holes track (batches 6-9) can run in parallel.
- Batches 1-3 can start now, beside design 23.
- Batches 4-5 come after design 23.
- Batch 7 comes after design 24 B3a. If it starts before B3a, it costs 1-2 days of rebase (I).
- Batch 12 uses the same heavy-rebuild window as design 24 B2.
- Batches 11 and 13 come last.

## 9. Risks and unverified points

1. The clone cost and the order of owned PathMap entries are not checked (I).
2. Category inference from a root constructor is not checked (I).
3. The sandbox may not support installed receive patterns or construction calls inside a subject (I).
4. A divergent guest under `[*]` spends no phlogiston, because DR-131 meters only COMMs (I). k slots make this worse. FLT FIPS 860-863 asks for one cross-language fuel budget. The explorer limits must give that bound in M1.
5. EveryTrace output grows as a multinomial of the k slots and the host steps. The byte limits of the reply apply (I).
6. When a program runs a returned composite state as a process, ordinary evaluation drops its slot expressions and gives no signal (util/mod.rs:145-154 (V)). The guest part of the state is lost. Report 27 owner question OQ9 covers this gap.
7. If a COMM moves a Data FLT into process position, ordinary evaluation and the current sandbox drop the FLT and give no signal (util/mod.rs:145-154 (V)). Report 27 activates the FLT under its grant, or aborts the branch.
8. The scan does not visit `cost_signed_terms` or `cost_stacks` (OC:366-576) (V). D11/D12 forbids work there. Confirm that reification refuses them (I).
9. The ca-canary base must keep the public `models` API that section 3.1 uses (I).
10. Only the regex fixtures and rewrite_graph_slice.rho exist (V). Tests with two languages need a new small fixture with a host::Bool projection. Design 23 notes a 4096-byte source limit.
11. Two languages can chain only if their host profiles agree (PJ:461-462) (V).
12. The new marker domain and the design 23 publish change both move the Publisher randomness indexes (SV:1460-1514) (V).
13. The node frontend admission contract may need to register the new v4 channels (I).

## 10. Owner questions

**OQ1. How do FLTs in data positions and in re-sent states get authority?**
- Options:
  - (a) v2 per-path claims only.
  - (b) v4 grants. The fingerprint selects one grant, and the root constructor gives the category.
  - (c) Inert data needs no authority.
- Recommendation: (b), and keep (a).

**OQ2. What is a running fill?**
- Options:
  - (a) A peek port or a foreign child, read at the first rule step.
  - (b) A Rholang region whose current state is read as host::Proc code.
  - (c) A snapshot only.
  - (d) Resolution for each rule, which needs a grammar-core leaf.
- Recommendation: (a) in M1, and (d) in M2.

**OQ3. What does a resolution failure do?**
- Options:
  - (a) A refusal, an ambiguous result or an unforgeable name aborts the branch. An unmapped result gives no edge.
  - (b) Every failure gives no edge.
- Recommendation: (a), because it never hides an error.

**OQ4. Is there new hole syntax?**
- Options:
  - (a) Yes: `${x : host::Str via P}`, `${x : sel:Cat}` and the peek form `${<<- ch : host::Str}`.
  - (b) No syntax in M1. Host endpoints come from the fill kind, and foreign selectors come only from the lexical scope.
- Recommendation: (a) in X1, with (b) until X1 lands.

**OQ5. What is the continuation surface?**
- Options:
  - (a) `using`.
  - (b) raw v4.
  - (c) re-wrap of a single root.
- Recommendation: (a), with (b) and (c) available before it lands.

**OQ6. Do the chain receipts count as the checked evidence for 12026?**
- Options:
  - (a) Yes, for value conversion. The result is a constructor written in the target language (FLT FIPS 801-805).
  - (b) No. M1 needs a consumer of TheoryMorphismV1.
- Recommendation: (a). Interpolation without conversion still needs a morphism (FLT FIPS 816-822). That stays M2.

**OQ7. Is Latent activation in M1?**
- Options:
  - (a) No. Refuse at admission and abort at run time. Users move `new` outside the send.
  - (b) Yes, build it now.
- Recommendation: (a). The item stays in 9710.

**OQ8. What is the M1 scope?**
- Options:
  - (a) All of section 8, at 53-75 days.
  - (b) Ship without running fills first, at 42-59 days.
- Recommendation: (a), if the wording of the ruling stays as it is. (b) gives a usable release about 11-16 days sooner.

### Critical Files for Implementation
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/rholang-runtime/src/speculation/occurrences.rs
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/rholang-runtime/src/speculation/installed_provider.rs
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/rholang-runtime/src/speculation/server.rs
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/rholang-runtime/src/language_install.rs
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/rholang-runtime/src/semantic_service/projection.rs
