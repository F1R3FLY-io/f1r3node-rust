> **Record of the F1R3Lang M1 takeover of 2026-12-09** (pgmcp epic 5996, milestone 7397).
> Author: a briefed read-only subagent of the takeover session. The text is the report of that subagent.
> `[WORKSPACE_ROOT]` is the directory that holds the campaign checkouts.
> **Status:** Design received on 2026-12-09 for owner ruling M1-FUNCTIONAL (projections carry any Rholang process). Not applied. Its estimate and tiers go to the owner.

# Design: complete Rholang host profile, inert withheld leaf, and projection of any Rholang process

This design is read-only. I did not build anything or run any tests.
- **V** means that I read the cited lines during this task or the earlier part of the same task.
- **I** means inferred.
- **(design)** marks a proposal.

## Path index

All citations below use these tags.

| Tag | Absolute path |
|---|---|
| [PL] | [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/docs/design/plans/rholang-host-profile-projection-plan.md |
| [GP] | [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/docs/design/plans/gslt-projection-rules.md |
| [SA] | [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/macros/src/gen/runtime/dovetail_report/semantic_adapter.rs |
| [WH] | [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/macros/src/gen/runtime/dovetail_report/withholding.rs |
| [TL] | [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/macros/src/gen/runtime/dovetail_report/typed_lowering.rs |
| [RC] | [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/macros/src/gen/runtime/dovetail_report/reconstruct.rs |
| [OE] | [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/macros/src/gen/runtime/dovetail_report/op_enum.rs |
| [MM] | [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/macros/src/gen/runtime/metadata.rs |
| [SH] | [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/macros/src/gen/term_ops/semantic_hash.rs |
| [ST] | [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/grammar-core/src/semantic_term.rs |
| [SM] | [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/grammar-core/src/semantic_machine.rs |
| [TR] | [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/grammar-core/src/theory_rule.rs |
| [TI] | [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/grammar-core/src/theory_image.rs |
| [PC] | [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/grammar-core/src/projection_core.rs |
| [IN] | [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/grammar-core/src/installed.rs |
| [IHP] | [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/grammar-core/src/installed/host_profile.rs |
| [SP] | [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/grammar-core/src/installed/scalar_projection.rs |
| [GB] | [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/prattail/src/grammar_core_bridge.rs |
| [K] | [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/dovetail-runtime/src/semantic_transition_kernel.rs |
| [RM] | [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/runtime/src/metadata.rs |
| [FN] | [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/runtime/src/flt_node.rs |
| [HP] | [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/rholang-runtime/src/host_profile.rs |
| [RA] | [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/rholang-runtime/src/rholang_ast.rs |
| [LI] | [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/rholang-runtime/src/language_install.rs |
| [PJ] | [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/rholang-runtime/src/semantic_service/projection.rs |
| [FP] | [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/rholang-runtime/src/semantic_service/funding_projection.rs |
| [IF] | [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/rholang-runtime/src/installed_flt.rs |
| [DA] | [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/rholang-codegen/src/dynamic_admission.rs |
| [ES] | [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/mettail-elab/src/schema.rs |
| [TC] | [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/mettail-elab/src/theory_compile.rs |
| [EP] | [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/mettail-elab/src/parse.rs |
| [RL] | [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/languages/src/rholang.rs |
| [AM] | [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/ast/src/language/model.rs |
| [HL] | [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/formal/rocq/runtime_grammar/theories/HostProfileLifecycle.v |
| [HF] | [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/formal/rocq/runtime_grammar/theories/HostCompoundFragment.v |
| [SPI] | [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/formal/rocq/runtime_grammar/theories/StructuralProjectionImage.v |
| [CP] | [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/formal/rocq/runtime_grammar/theories/CarrierProjection.v |
| [MK] | [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/formal/rocq/runtime_grammar/Makefile |
| [CW] | [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/dovetail/formal/rocq/theories/Lowering/CongruenceWithholding.v |
| [NT] | [WORKSPACE_ROOT]/f1r3node-rust-f1r3lang/node/src/rust/api/repl_grpc_service/prepared_route_tests/projection.rs |

## 1. Summary

This design makes the generated Rholang host profile complete and exact. With it, a DDL projection can carry any ground Rholang process that has no unforgeable names into an installed language and back. A projection can also match and build processes through the full Rholang constructor signature.

The design reuses existing machinery:
- the generated typed classification
- the shared typed assembly kernel
- the semantic transition kernel
- the public route `rho:mettail:flt:project`

It adds no parser, no evaluator and no automaton. It does not reparse `definition_source`.

Decisions:
1. **One concept: the inert edge.** It covers three cases:
   - declared withholding (`~/>`)
   - fields of closed data categories
   - every edge of a host term inside a projected image

   An inert edge is not an evaluation context. Its content travels by value. (design)
2. **Neutral schema at ABI 2.** An appended variant `SemanticFieldSchemaV1::Withheld { category, shape }` marks an inert field.
   - Term-image field values keep their V1 variants. The term-image ABI does not change.
   - The machine image projects the inert field as one leaf.
   - The leaf payload is the canonical bytes of the sub-image that the field references. (design)
3. **ABI gate.** A signature or machine image uses ABI 2 only when it contains a new variant. Each other language keeps byte-identical V1 artifacts. A golden test proves this. (design)
4. **Complete profile at ABI 3.** A new record maps every semantic operator of Rholang to a host constructor. It is a total map, not the filtered V2 fragment. It has no cost fields. (design)
5. **Two codecs for `host::Proc`.**
   - The inert carrier moves the canonical protobuf bytes of a ground Par. It needs no raise.
   - The structural codec uses a generated forward and inverse codec over the typed Rholang AST, plus a checked raise from Par to Proc. (design)
6. **Unforgeable names stay refused.** This follows the 9290 ruling "do not serialize generic GPrivate values ... no capability reconstruction". (V, ruling text in the task record)
7. **V1 stays the built-in binding until G4 (8714).** Before G4, an install-policy field selects V3 for tests. At G4:
   - the policy default switches to V3
   - the version is pinned
   - V2 and the funding routes are removed (design)

Estimate: about 35 to 50 engineer-days in eight batches. A rebuild of the heavy `languages` crate is necessary only in B2 and G4. (I)

## 2. Semantics and model

### 2.1 Inert edges

**Definition.** A signature has operators f : s1 × ... × sn → s. A position (f, i) is an inert edge when one of these conditions is true:
- **Declared withholding.** A rule `| S ~/> T |- (f ... S ...) ~> (f ... T ...)` declares withholding at i. The position comes from the left side of the declaring rule (V: [WH]:82-85).
- **Closed data.** The sort s_i is a closed data category, and s is not. Data categories have no SemanticTransit capability (V: [AM]:990-1045).
- **Host term.** The edge is part of a host term inside a projected image.

**Semantics.**
- The one-step relation of a language is the closure of its base rules under evaluation contexts.
- A context hole can occupy (f, i) only when (f, i) is not inert.
- Inert content is equal only when the canonical terms are syntactically equal.
- No rewrite occurs below an inert edge.

**Host terms.** The elaborator refuses a host RewriteGraph sort that has rewrites (V: [TC]:178-194). A host signature carries only sorts and constructors (V: [PC]:378-383). Thus every host edge is inert inside a projected image (I). Only projection relations connect guest terms and host terms.

**Rholang instances.**
- The MethodCall receiver is declared withheld (V: [RL]:3080-3087). The comment there gives the reason: "Method execution belongs to the reducer, including evaluation of the receiver and every ordered argument" (V).
- DdlModule carries `items:Vec(DdlModuleItem)`, which is a data sequence (V: [RL]:2773-2776).
- A data operator can contain a process, for example `DdlModuleProcItem . process:Proc` (V: [RL]:2771). That process is part of the inert content.

### 2.2 Machine realization

Theorem W1 states: "For an e-graph to withhold propagation at a position, that position must not hold a child e-class id" (V: [WH]:42-62, [CW]:57-66).

The neutral machine realizes an inert edge as one leaf. The payload is the canonical encoding of the referenced sub-image. The payload has three properties:
1. **Context-free.** It depends only on the subterm, not on the enclosing term.
2. **Injective.** The encoding is canonical.
3. **No child edge.** A merge of the class of the subterm cannot change the key of the parent.

The typed lane already carries declared withholding as `FieldWithheld<Cat>(Arc<Cat>)`.
- Its key is a framed semantic-key stream (V: [OE]:360-369, [TL]:244-268).
- `semantic_hash` collapses transparent casts and fold-alias sugar (V: [SH]:502-533). So the neutral key is finer than the typed key.
- Differential tests therefore check refinement, not equality. (I)

### 2.3 Complete profile

A complete host profile for a language L has three parts:
- a total, injective map from the semantic operators of L to host constructors
- a fixed function δ that derives the host domain of each constructor from its field schemas
- a codec pair (fwd, inv)

The codec pair obeys two laws:
- **Round trip:** inv(fwd(t)) = Some t for each well-sorted typed term t.
- **No false inverse:** inv(h) = Some t implies fwd(t) = h.

V2 selects routes with `filter` (V: [HF]:32-33). Its example admits a fragment that omits unrelated DDL routes (V: [HF]:103-112). V3 is a map, so an omitted route is a validation error. (design)

### 2.4 Runtime boundary

**Raise.**
- A runtime process is a normalized Par.
- Lowering from Proc to Par is many-to-one, because of sugar, de Bruijn indices and sorting. (V: earlier read of [RA]:1000-1037 and 1221)
- Raise is a partial section of lowering: raise(p) = Some q implies lower(q) = p.
- The implementation is a **checked raise**. It lowers its candidate and compares the result with p before it returns.
- Soundness therefore holds by construction. Completeness is a tested property. (design)

**Inert carrier.**
- The inert carrier is a partial injection ι from Par to bytes.
- Its domain is ground Par with no unforgeable names: GPrivate, GDeployId, GDeployerId and GSysAuthToken.
- ι⁻¹ decodes, encodes again and compares the bytes. It then checks the domain again. (design)

### 2.5 Rocq work (ruling D9)

**Rules for the proofs.**
- The Rocq work proves only F1R3Lang language semantics.
- It uses no Axiom, no Admitted and no admit.
- Premises about Rust checks stay explicit section hypotheses. (design)

**New file `HostProfileInertLeaf.v`**, in the directory of [HL].
- Add `RuntimeGrammar.HostProfileInertLeaf` to RUNTIME_GRAMMAR_SECURITY_MODULES (V: [MK]:11).
- Contents:
  1. Rose-tree terms over a signature with `arity`, `field_sort`, `withheld : op -> nat -> bool` and `inert_sort : sort -> bool`. The file needs a custom nested induction principle.
  2. A well-formedness rule `inert_positions_withheld`: under a non-inert operator, a field of inert sort is withheld.
  3. `step R`, with root steps and with context steps only at positions that are not withheld.
  4. Theorems:
     - `no_step_below_inert_edge`
     - `inert_payload_context_free`
     - `inert_payload_injective` (decode after encode gives Some)
     - `inert_key_ignores_union_find`
     - `complete_profile_is_total`
     - `complete_profile_injective`
     - `host_codec_round_trip`
     - `host_codec_no_false_inverse`
     - `v1_signature_bytes_preserved` (an encoder with an appended tag gives the V1 bytes for any signature without that tag)
     - `checked_section_is_section`
  5. Examples for the scoped checks of 8717:
     - a malformed payload
     - a wrong category
     - a sequence in a different order
     - a step below a withheld edge that the relation cannot derive

**New file `InertFieldProjection.v`**, beside [SPI].
- It adds `ProjectWithheld` to the arena-level field projection (V: [SPI]:70-94).
- It proves losslessness in the style of `field_projection_is_lossless` (V: [SPI]:867).
- It proves `withheld_projection_has_no_child_edge`.

**[HL] refinement.**
- Replace the flat `HostValue` record (V: [HL]:131-135) with the generic term of HostProfileInertLeaf.
- Restate the codec theorem (V: [HL]:238-251) as an instance of `host_codec_round_trip`, under the existing `codec_check_sound` premise.
- Keep the premises `generated_check_sound`, `authenticate_sound` and `codec_check_sound` (V: [HL]:16-37).
- Add a CompleteProfile section next to GeneratedFragment (V: [HL]:755-824).

**Reuse of W1.** [CW] belongs to the dovetail Rocq project. Import it through a `-Q` load path if the runtime_grammar build accepts one. Otherwise, restate the short lemma and cite the source theorem. (I)

**No rename is necessary.** [CP] already names its variable `admit_candidate` for the zero-admission scanner (V: [CP]:370-374).

## 3. Rust edits by crate

### 3.1 prattail

- **`lower_carrier` in [GB].** Classify `Vec<u8>` as `Builtin(Bytes)` before the collection-prefix loop.
  - Today `Vec<u8>` becomes `Collection(List, "u8")` (V: [GB]:357-395).
  - Rholang declares `![Vec<u8>] as Bytes` (V: [RL]:185).
  - It is the only declaration in `languages/src` (V, by rg). Test fixtures are unchecked (I).

### 3.2 grammar-core

**[ST]: neutral signature and term image.**
- Append `SemanticBuiltinAtomV1::Rational` and `SemanticBuiltinAtomV1::FixedPoint` (V: the enum is at [ST]:38-47).
  - Their canonical bytes equal the `TheoryLiteralV1` BigRat and FixedPoint forms.
  - Their checks reuse `is_canonical_big_rational` and `is_canonical_signed_big_endian` (V: [TR]:87-142).
- Append `SemanticFieldSchemaV1::Withheld { category: CategoryId, shape: SemanticWithheldShapeV2 }`, with `SemanticWithheldShapeV2 { Single, Optional, Sequence, OptionalSequence }`.
- Append `SemanticOperatorOriginV1::InertGrammarProduction(ProductionId)` for operators of closed data categories (V: the enum is at [ST]:28-32).
- Add `SEMANTIC_SIGNATURE_ABI_V2 = 2`.
  - Under ABI 1, `validate` refuses a new variant with `RequiresAbiV2`.
  - Under ABI 2, it refuses a signature without a new variant with `UnnecessaryAbiV2`.
  - Thus each signature has exactly one valid ABI value.
- New inert rules in `validate`:
  - all operators of one category agree on inertness
  - a non-inert operator reaches an inert category only through `Withheld`
  - each `Withheld` category exists
- Term verification for a `Withheld` schema:
  - It accepts the V1 field value that its shape names: Child, Optional, Sequence or OptionalSequence.
  - It refuses a different value with `WithheldShapeMismatch`.
  - It refuses a reference to a node of another category with `WithheldCategoryMismatch`.
  - The term-image ABI stays 1, so term bytes do not change.
- New `SemanticTermImageV1::subterm_canonical_bytes(root, memo, budget)`.
  - It collects the nodes that are reachable from `root` in the existing post-order.
  - It numbers them densely again and reuses the existing node encoder.
  - It is iterative, memoized per node and metered.
- canonical.rs needs no change if `canonicalize_field` dispatches on field values. If it dispatches on the schema, add `Withheld` arms that delegate to the Child, Optional and Sequence arms. (I)
- Note: the signature fingerprint is blake3 of the postcard encoding (V: [ST]:194-198). Postcard encodes an enum variant as its index. So appended variants keep the V1 bytes. (I, the B0 golden test confirms it)

**[SM]: machine image.**
- Add `SEMANTIC_MACHINE_IMAGE_ABI_V2 = 2`.
- Append `MachineFieldProjectionV1::Withheld { leaf: MachineOperatorTemplateV1, none: Option<MachineOperatorTemplateV1> }` (V: the enum is at [SM]:50-131). Use the next free codec tag (V: the tag decoder is at [SM]:1665-1680).
- `validate`:
  - A `Withheld` projection pairs only with a `Withheld` schema.
  - `none` is present exactly for optional shapes.
  - ABI 1 refuses the new tag.
- `project_field` emits one leaf. Its payload is:
  - a u32 count
  - one framed `subterm_canonical_bytes` per referenced root, in field order
- Charge these bytes to `max_projected_payload_bytes` (V: the limits are at [SM]:178-207).

**New `grammar-core/src/host_complete_profile.rs`: the V3 payload.**
- `PROJECTION_HOST_COMPLETE_PROFILE_ABI_V3 = 3`.
- Digest domains are `mettail-projection-host-complete-profile/3\0`, `.../signature/3\0` and `.../codec/3\0`. Framing is the V1 framing: blake3(domain ‖ u64 BE length ‖ bytes).
- `ProjectionHostCompleteProfilePayloadV3` has these fields:
  - `abi`, `language`, `version`
  - `grammar_fingerprint`, `parser_abi`
  - `semantic_signature_abi`, `semantic_signature_fingerprint`
  - `machine_abi`, `machine_fingerprint`
  - `categories`, `operators`, `auxiliaries`
  - `signature: ProjectionHostSignatureV1`
  - `codec: HostCompleteCodecIdentityV3`
- Supporting types:
  - `HostCategoryRouteV3 { category, name, role }`, where `role` is `Object`, `ClosedData` or `Literal { atom }`.
  - `HostOperatorRouteV3 { operator, category, constructor, stable_discriminant, origin, fields, theory_constructor }`.
  - `HostAuxiliarySortV3`, with the variants `Sequence`, `Option`, `OptionalSequence`, `Collection{kind,key,value}`, `Scope{domain,body,multiple}`, `Index`, `Token`, `FltTemplate` and `Inert{category}`.
  - `HostCompleteCodecIdentityV3 { provider_abi, provider_epoch, semantic_key_abi, inert_par_codec_abi, executable_commitment }`.
- `validate` performs these checks in order:
  1. Category order is dense and names are unique.
  2. Operator routes are in signature order.
  3. Each referenced category has a route.
  4. The theory signature equals a recomputed `derive_theory_signature_v3`.
  5. `validate_host_signature_roster` passes (V: [PC]:165-236).
  6. The canonical bytes round-trip.

**[IHP]: installation.**
- New `trait ProjectionHostCompleteCodecProviderV3`. It supplies:
  - the record bytes
  - the version
  - the grammar fingerprint
  - the semantic signature and the machine image
  - the codec identity
- New `install_complete_host_profile_v3(provider, rights, epoch)`. It requires all of these:
  - the rights are exactly Bridge and ReflectAst
  - the record bytes are canonical
  - each identity field equals the value from the provider
  - each operator schema is byte-equal to the provider signature
  - no live binding exists for the same language or host namespace (`Conflict`)
- It never accepts `install_static`. This is 12068.

**New `grammar-core/src/installed/complete_projection.rs`.**
- `CheckedHostProjectionV3::select` generalizes `CheckedScalarProjectionV1::select`. That function accepts only Bool and Str (V: [SP]:48-237).
- It returns:
  - `HostEndpointV3`, which is `Scalar{carrier}`, `Structural{sort}` or `Inert{category}`
  - the relation index
  - the image identity
  - the required rights
- It keeps the coordinate rule (guest sort count plus host index) and the rights rules. (V: earlier read of [SP])

**[IN]: route binding.**
- Add `bind_complete_host_routes_v3`, beside `bind_compound_host_routes_v2` (V: [IN]:2092-2093). It produces dense arrays from route index to theory sort and constructor IDs.
- Store the result in `InstalledProjectionBundle` as `host_routes: Option<Arc<InstalledHostRoutesV3>>` (V: the bundle is at [IN]:995-1003).

### 3.3 dovetail-runtime

- **`TheoryPositionalNativeEncoding::new` in [K].** Add arms for Literal FloatBits, Bytes and Unit. Today those forms return None (V: [K]:435-467).
- **`TheoryPositionalNativeView` in [K].** Add a `Collection` view.
  - Today the view has only Constructor and Literal (V: [K]:11850-11859).
  - Keep the rule that an e-class must have exactly one node (V: [K]:11898-11900).
- The matcher does not change.

### 3.4 macros

**[SA]: layout and classification.**
- `SemanticAdapterLayout::derive` (V: [SA]:535-668) adds a separate `data_categories` list.
  - Data operator discriminants are `0x8000_0000 + ordinal`.
  - Inert-data leaf templates are `0xC000_0000 + ordinal`.
- The typed lane does not change, for these reasons:
  - `categories()` still lists only transit categories (V: [SA]:548-549 and 670-672).
  - Sentinels still follow the transit operators (V: [SA]:566-574 and 655-665).
- One shared classifier produces both the schema and the machine projection for each field.
  - **Withheld arm** (V: [SA]:1843-1848): emit `Withheld{category, Single}` and a machine `Withheld` leaf that reuses the `FieldWithheld{Cat}` sentinel.
  - **Opaque arm** (V: [SA]:1849-1854):
    - A data-boundary field becomes `Withheld{dataCat, shape}` (V: `is_closed_data_category` is at [SA]:2104-2108).
    - A guest-body `Arc<FltNode>` field becomes `Bytes`, with the exact FLT template codec.
    - Every other opaque leaf keeps its refusal, so no false inverse can occur.
- **`literal_atom_schema`** (V: [SA]:1458-1506):
  - `CanonicalBigRat` and `BigRat` become Rational.
  - `CanonicalFixedPoint` and `Fixed` become FixedPoint.
  - `Vec<u8>` becomes Bytes.

**[SA]: derivations.**
- **`derive_semantic_artifacts`** (V: [SA]:780-950):
  - Append data operators with the origin `InertGrammarProduction`.
  - Select the ABI as section 3.2 describes. Today ABI 1 is fixed (V: [SA]:925 and 941).
  - The MissingProduction loop (V: [SA]:910-922) then covers data productions.
  - Add a diagnostic mode that collects every refusal, not only the first one.
- **New `derive_complete_host_profile_record_v3`.** The δ function is total:

  | Field schema | Host domain |
  |---|---|
  | `Child{c}`, `Withheld{c, Single}` | `c` |
  | `Optional`, `Withheld{c, Optional}` | `{L}::Option::{c}` |
  | `Sequence`, `Withheld{e, Sequence}` | `{L}::Sequence::{e}` (a List collection sort) |
  | `OptionalSequence` | `{L}::OptionalSequence::{e}` |
  | `Collection`, `PathMap` | the theory collection sort of that kind |
  | `Scope` | `{L}::Scope::{d}::{b}`, first-order, mirroring the typed lane |
  | `Variable` | `{L}::Index` |
  | `Atom` | the literal sort of that atom |
  | `TokenText` | `{L}::Token` |
  | `Bytes` | `{L}::Bytes` |
  | `Unit` | `{L}::Unit` |
  | FLT template | `{L}::FltTemplate` |

  - The record also gets `{L}::Inert::{C}` sorts, with a Bytes carrier, for each object category.
  - Names:
    - Categories keep their own names, so `Bool` and `Str` stay as in V1.
    - Constructors are named `{L}::{C}::{Label}`, as in V2 (V: [SA]:1333).
    - Sequences use V2 naming (V: [SA]:1366).
  - V2 drops atoms and tokens from the domain (V: [SA]:1315-1319). V3 keeps them.

**[MM]: metadata.**
- Add `generate_complete_host_profile_methods` beside the V1 and V2 generators (V: [MM]:337-399).
- Emit the record bytes or the exact refusal for each language that has a version.

**[RC]: codec generation.**
- Add `host_codec_support_v3`. It replaces the Rholang-only gate of `host_dynamic_inverse_support` (V: [RC]:880 and later).
- It emits these items for each versioned language:
  - route constants from the same derivation as the record
  - an iterative `host_forward_v3(root, sink)`
  - an iterative `host_inverse_v3(source, root)`, through the shared kernel (V: [RC]:868-873, 1538-1668 and 1670-1900)
  - assembly for closed data enums
  - a compile-time check that the route count equals the operator count of the record
- The V2 emission stays until G4.

**[TL].** Correct the comment that says no production language declares withholding (V: [TL]:244-268). Rholang declares it (V: [RL]:3080-3087).

**No change** to [OE] or to ast.

### 3.5 runtime

- **[RM].** Add the default methods `generated_projection_host_complete_profile_record_v3` and `generated_projection_host_complete_profile_refusal_v3` after the V2 methods (V: [RM]:91-103).
- **New `runtime/src/host_codec.rs`.** It holds the traits `HostTermSinkV3` and `HostTermSourceV3`, the node-view enum and the error type. The generated codecs depend only on these traits.
- **[FN].** Add `FltNode::encode_exact` and `FltNode::decode_exact`, versioned as `mettail-flt-template/1`. The fields of FltNode are at [FN]:65-86 (V). Which fields equality observes is not yet known (I).

### 3.6 rholang-runtime

- **[HP].** Add `RholangCompleteHostProfileProviderV3::from_generated()` with the ABI string `mettail-rholang-complete-host-codec/3`.
  - Put it beside the V1 and V2 constants (V: [HP]:30-31).
  - The executable commitment hashes the generated route table and the generator sources. V1 uses the same method (V: [SA]:959-1118).
- **New `rholang_raise.rs`.**
  - `raise_par(&Par, &mut RaiseBudget) -> Result<Proc, RaiseError>`.
  - It is iterative and metered, and it has a final lowering check.
  - Its refusals are `UnforgeableName`, `GuestValue`, `FoldArtifact`, `ConnectiveAtRoot`, `NoSurfacePreimage`, `NonCanonical`, `WorkLimit`, `Cancelled` and `AllocationFailed`.
- **New `semantic_service/inert_par.rs`.** It holds `encode_inert_par` and `decode_inert_par`.
  - Encoding checks the ground test of the existing V1 path (V: [PJ]:313-314).
  - Decoding encodes again, compares the bytes and checks the sort order.
- **New `semantic_service/host_value.rs`.** It holds `KernelHostSink` and `KernelHostSource`.
  - They generalize the funding traversal (V: [FP]:84-376).
  - That traversal refuses each other field today (V: [FP]:345-349).
- **[PJ].** Replace `ScalarCodec` (V: [PJ]:86-89) with `HostEndpointV3`.
  - `admit_host_input` (V: [PJ]:305-370) and `reflect_host_output` (V: [PJ]:372-428) dispatch on the endpoint kind.
  - `select_projection` (V: [PJ]:133-164) uses the V3 selector when V3 is bound.
- **[RA].** Add `lower_projected_host_proc_with_budget`.
  - It generalizes the funding-only path (V: [RA]:1000-1037).
  - The funding wrapper keeps its template check until G4.
- **[LI].** Add `HostProfileSelection { ScalarV1, CompleteV3 }` to the install policy.
  - `with_table` installs the selected provider.
  - `builtin_host_profile_binding` returns that binding.
  - Two places call it with the raw signature (V: [LI]:553-564 and 912-945).

### 3.7 languages and node

- **languages.** No grammar edit before G4. G4 pins the version (V: [RL]:52).
- **node.** Add a policy constructor that selects CompleteV3, and the tests in section 4.3. (I: the policy helper file comes from the import at [NT]:17)

### 3.8 Upgrade that needs an owner decision

- **Change.** A carrier form `["host", "Inert::Proc"]` would make the guest category exact and impossible to forge in guest source.
- **Gap today.** DDL carriers have no such form (V: [ES]:2741-2794). Dynamic admission refuses HostOpaque (V: [DA]:230).
- **Status.** This upgrade is not necessary for the M1 path.

## 4. Projection use

### 4.1 DDL syntax

**Inert carrier.** It uses existing syntax. The surface form of the carrier is unchecked (I).

```
Types { noadmit Expr; Code ![Bytes]; }
Terms { Thunk . code: Code |- "thunk" "(" code ")" : Expr; }
Rewrites { projection Carry : Code <~> host::Rholang::Inert::Proc via carrier; }
```

**Structural rows.** They use existing syntax: host constructors, premises and collection patterns (V: [EP]:1767-1774 and 1843). The exact field arities of the Rholang constructors are I.

```
projection Kind : Shape <~ host::Proc {
  SendKind : (Sending) <~ (host::Rholang::Proc::POutput c d);
  CallKind : (Calling) <~ (host::Rholang::Proc::MethodCall r m a);
}
```

### 4.2 Runtime path

**Inert carrier, host to guest:**
1. Encode the Par with `encode_inert_par`.
2. Admit it as `Literal{Inert::Proc, Bytes}`, through the existing pattern (V: [PJ]:340-369).
3. Run `execute_rule_projection_accounted` (V: [PJ]:560).
4. Reflect the guest result with the existing reflection (V: [PJ]:618).

**Inert carrier, guest to host:**
1. Admit the guest term with `to_kernel` (V: [PJ]:544).
2. Run the kernel.
3. Read the Bytes literal view.
4. Decode the Par with `decode_inert_par`.

**Structural codec, host to guest:**
1. Run the checked `raise_par`.
2. Run `host_forward_v3` into `KernelHostSink`.
3. Admit the result and run the kernel.

**Structural codec, guest to host:**
1. Read the output through `KernelHostSource`.
2. Run `host_inverse_v3`.
3. Run `lower_projected_host_proc_with_budget`.

**Unchanged behavior.**
- `check_candidate`, the ambiguity rule and budget accounting stay as they are (V: [PJ]:604-659).

### 4.3 Public node tests

Create `host_proc_projection.rs` beside [NT]. Its setup copies the existing test (V: [NT]:109-166), with the V3 policy.

**Test 1: `complete_host_profile_carries_arbitrary_processes_on_public_route`.**
- The test uses this corpus of processes:
  - nil
  - sends, a persistent send, receives, a peek, `new` with a URI, a contract
  - a match with a remainder
  - list, tuple, set and map literals
  - arithmetic, a method call, a bundle
  - an empty string and a Unicode string
- For each process P, the test does these steps:
  1. Call `project!([3, *h, "Carry", 1, P, 1, [], *a])`.
  2. Build `h:Expr` with `thunk(${code:Code})`.
  3. Call `project!` again with direction 0.
  4. Publish the result and P on public names.
  5. In Rust, assert that the two values are equal. Assert also with Rholang `==` (I).
- The test must also show these refusals, with no publication:
  - a send on a `new` name, which is a GPrivate
  - a revoked host profile handle
  - an unknown projection, which follows the existing pattern (V: [NT]:350-375)
- Also run the existing test under V3. This proves that V3 contains the V1 Bool and Str endpoints.

**Test 2 (after B3b): structural rows.**
- Host to guest: the test classifies a send, a method call and a parallel composition.
- Guest to host: the test builds a send and asserts equality of the Par.

## 5. Tests

**grammar-core and dovetail-runtime (B1)**
- V1 golden bytes and fingerprints for each language.
- ABI gates: `RequiresAbiV2`, `UnnecessaryAbiV2`, and a V1 decoder that refuses the new tag.
- Withheld shape and category refusals (the acceptance cases of 12066).
- Subterm bytes:
  - context-free
  - injective (proptest)
  - order-sensitive
  - memo-consistent
  - stack-safe on a chain of 100,000 receivers, within budget
- A machine leaf has no child edge. The same subterm at a context position still gets an e-node.
- Refusals of non-canonical Rational and FixedPoint values.
- V3 payload:
  - canonical order
  - duplicate and unknown references
  - wrong ABI
  - one-field mutation of each identity field
  - deterministic encoding (12062, 12063)
- Install refuses:
  - a wrong version
  - a wrong grammar
  - a wrong provider or codec
  - a conflicting binding
  - `install_static`
  - wrong rights (12068)
- Bytes, FloatBits and Unit literals, and the Collection view, round-trip.

**macros and languages (B2)**
- **Census.** An independent census compares the record with the static `terms()` and `types()` metadata, plus the implicit-variant families. The census checks these routes:
  - MethodCall is `[Withheld{Proc}, Token, Sequence{Proc}]`.
  - Each `Ddl*` operator is present.
  - PFlt is present with an FLT template field (V: [RL]:2686-2688).
  - The BigRat, Fixed and Bytes literals are present.
- **Fixtures:**
  - congruence_withholding_demo
  - a data fixture
  - a binder fixture
  - a fixture without features, whose bytes must not change
- **Codec proptests:**
  - fwd followed by inv gives the original term
  - semantic keys are equal
  - order stays the same
- **No nested rewrite.** In `(1 + 2).foo(3 + 4)`, the redexes stay in the receiver and the arguments (12067).
- **Differential.** Equal neutral payloads imply equal typed keys.
- **Identity (12065).** A change to the version, the grammar or the withholding layout changes the record digest.

**rholang-runtime (B3)**
- **Raise:**
  - `lower(raise(p)) == p` for p = lower(random Proc)
  - idempotence
  - each refusal
  - deep nesting
  - budget exhaustion and cancellation, with no partial output
- **Inert codec:**
  - round trip
  - refusal of unknown fields, non-minimal varints and unsorted Par
  - refusal of GPrivate
  - limits
- **Host values.** Sink and source round-trip through a real projected image.
- **9300.** The Str codec handles empty, NUL, combining, emoji and RTL text, and a limit plus one. The profile ID equals the generated digest.
- **Service.** Ambiguity, revocation and no publication on refusal.

**Rocq (B0).** Run coqc and coqchk on [MK] with zero admissions.

## 6. Batches and estimate

| Batch | Content | Rebuild | Days (I) |
|---|---|---|---|
| B0 | V1 golden capture on the current tree. Rocq files. Spikes on the typed-lane binder encoding, matching of host List and Bag, and multi-segment host names. | Rocq only, one test run for the goldens | 4-5 |
| B1 | prattail, grammar-core, dovetail-runtime | crate tests only. Do not build `languages`. | 6-8 |
| B2 | macros, runtime, census and codec tests | one heavy `languages` rebuild, then fix cycles | 9-13 |
| B3a | inert codec, V3 provider and policy, service, general lowering, 9300 | rholang-runtime | 7-9 |
| B4a | public test 1, the V3 run of the existing test | heavy node rebuild | 2-3 |
| B3b | checked raise, structural host-to-guest | rholang-runtime | 6-8 |
| B4b | public test 2, the 8719 evidence map | node | 1-2 |
| G4 (8714) | ca-canary move, version pin, V3 default, removal of V2 and funding, startup refusal tests | everything | 2-3 |

Land the B1 and B2 edits before the first `languages` build. A change to grammar-core cascades into macros and `languages`.

The failing test `compiled_compound_provider_binds_exact_typed_inverse_roster` (V: [HP]:621) leaves with V2 at G4.

## 7. Tracker map

| Leaf | Title | Closed by |
|---|---|---|
| 8717 | Prove host-profile binding, version, and codec laws | B0 |
| 12062 | Define the versioned canonical host-profile payload | B1 |
| 12063 | Validate domain-separated host-profile commitments | B1 and B2 |
| 12064 | Complete profile census | B2 |
| 12065 | Expose versioned host-profile bytes through LanguageMetadata | B2 |
| 12066 | Represent inert typed withheld subterms in the semantic machine | B0, B1 and B2 |
| 12067 | Encode and reconstruct withheld fields with the shared codec | B2 and B3a |
| 12068 | Validate executable host-profile bindings | B1 and B3a |
| 9300 | Exact ground Str transport | B3a and B4a |
| 12070, 12071, 12074 | Projection binding and receipts | advanced by B3a, closure not claimed |
| 8719 | Audit | partial at B4b, open until 8715 and 8716 close |
| 8714 | Pin the version and register the built-in profile | G4 |

8714 requires the amended `Ddl*` variants and the MethodCall withheld field in the roster. B2 supplies both. (V: 8714 tracker body)

## 8. Risks and unverified points

1. **Binders.** Host scopes mirror the typed-lane binder encoding in first-order form. Confirm that encoding in [RC]:1670-1900 and [TL]. (I) Kernel Abstraction nodes take two children, binder and body (V: [K]:10696-10707). The kernel representation of a ground binder is unchecked.
2. **Collection matching.** Matching of host List and Bag patterns, and the new Collection view, are unchecked. (I)
3. **Raise completeness.** The many-to-one lowering covers sugar, if, match, URIs, bundles, connectives and folds. The final check fails closed, but some processes can have no raise. (I)
4. **Unforgeable policy.** A process with a GPrivate cannot travel. The owner can revisit this later.
5. **FltNode codec.** The codec must cover exactly the fields that equality observes. It must also give canonical identity to OrdVar. (I)
6. **Ordered sequences.** The neutral machine projects ordered sequences as child spines (V: [SA]:1826-1833). The typed lane uses one leaf (V: [RL]:2575-2578 comment). This difference already exists. Record a follow-up item.
7. **Postcard append.** The assumption that appended variants keep V1 bytes is I. The B0 golden test detects a failure.
8. **Quadratic payloads.** Chains of method calls can make payloads grow quadratically. The 128 MiB payload limit bounds them. (V: [SM]:178-207)
9. **Concurrent edits.** Another session has uncommitted edits in ast, grammar-core, macros and prattail. Coordinate before B1.
10. **Inert codec ABI.** The inert codec depends on the rhoapi protobuf schema. The ca-canary move can change that schema. Bind the codec ABI and refuse old bytes with a typed error. (I)
11. **DDL surface.** The surface for `![Bytes]` and for host names with many segments is unchecked. (I)
12. **Census items to confirm.** Zipper carriers, `Uri`, and the behavior of signature validation for atom and carrier pairs. (I)
13. **One binding per install.** Only one profile binding per install prevents duplicate definitions of `host::Bool`.

### Critical Files for Implementation
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/macros/src/gen/runtime/dovetail_report/semantic_adapter.rs
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/grammar-core/src/semantic_term.rs
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/macros/src/gen/runtime/dovetail_report/reconstruct.rs
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/rholang-runtime/src/semantic_service/projection.rs
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/formal/rocq/runtime_grammar/theories/HostProfileLifecycle.v
