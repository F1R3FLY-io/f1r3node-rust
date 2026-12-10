> **Record of the F1R3Lang M1 takeover of 2026-12-09** (pgmcp epic 5996, milestone 7397).
> Author: a briefed read-only subagent of the takeover session. The text is the report of that subagent.
> `[WORKSPACE_ROOT]` is the directory that holds the campaign checkouts.
> **Status:** Applied on 2026-12-09 in R 0254e278 and N 66a053f8f, with the R revision pin 562f4d50. Section 9 lists the statements of this report that the implementation found false or imprecise.

# Design report: FIPS bounded lookahead with continuations (read-only)

Paths in this report:
- R is [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust.
- N is [WORKSPACE_ROOT]/f1r3node-rust-f1r3lang.

Each claim has a mark:
- V means that I read it at the cited file:line.
- I means inferred.
- "Proposal" marks a design choice.

I edited no file and made no tracker change.

## 1. Summary

**The defect.**
- The v2 reply sends `delivery.fips_reply()`, which is `[success, failure]`. `success` holds only the branches that reached quiescence [V R/rholang-runtime/src/speculation/delivery.rs:1965-1967, 2076-2093; server.rs:1249-1259].
- Branches that are still running at the bound go to the extra report `^spec-truncated-v2` [V server.rs:1269-1279].
- The surface syntax lowers host-only subjects to the v1 bare reply. It uses v2 only when the bound is greater than `i64::MAX` [V R/rholang-runtime/src/rholang_ast.rs:4321, 4351-4358]. The test oracle copies this behavior [V R/rholang-runtime/tests/support/rholang_ast_recursive_oracle.rs:741, 752-755].

**The design, in six parts.**

1. **Model.**
   - Add the language-only file `LookaheadBoundedTraces.v` in `runtime_grammar`. It defines bounded every-trace exploration. It proves the `[0]` case, a characterization of `success` and `failure`, the continuation law `[n]` then `[k]` = `[n+k]`, and the meaning of `[*]`. There are no axioms.
   - Change the publication rule in `InstalledLookaheadEveryTrace.v` and the reply section of `LookaheadTraceDelivery.v`.
2. **Rust.**
   - Add `SpeculationDelivery::fips_success`, which holds the quiescent entries plus the running entries. `fips_reply()` returns it.
   - Retire `^spec-truncated-v2`.
   - Keep `^spec-truncated`, the other provenance channels and v1. v1 stays the explicit, opt-in bare-result API.
   - The surface syntax always lowers to v2, or to v3 when there is a top-level FLT beside host processes.
   - Recommended: versioned requests always use EveryTrace. The node keeps EveryTrace too (12031).
3. **Continuation.**
   - The last node of each success trace is the continuation.
   - Under EveryTrace the law holds up to unforgeable names minted after step n.
   - An installed-FLT state needs an explicit owner binding when the program sends it again.
4. **Tests.** Change the R and N tests listed in section 4. Add three public node tests and four R properties.
5. **Documents.** Edit the R PathMap report, the N evaluation document and the property maps.
6. **Tracker.**
   - 12029 owns the reply and the lowering.
   - 12030 is re-scoped by the ruling: the continuation law plus the retirement of `^spec-truncated-v2`.
   - 12028 and 9001 receive bridge and boundary properties.

## 2. Model changes (do these first)

D9 applies: Rocq states F1R3Lang semantics only. Property tests carry the Rust correspondence. The correspondence is recorded in property maps, not in theorems.

### 2.1 New file: R/formal/rocq/runtime_grammar/theories/LookaheadBoundedTraces.v

Why it goes in `runtime_grammar`:
- The capped gate named in report 06 builds `runtime_grammar` [V N/docs/work-logs/...-06-...design.md].
- `all` runs `rocqchk` over `RUNTIME_GRAMMAR_SECURITY_MODULES` [V R/formal/rocq/runtime_grammar/Makefile:121-124].
- The zero-admission script reads the `_CoqProject` of `runtime_grammar` [V R/formal/scripts/check_rocq_zero_admission.py:11-28].
- That script bans `Axiom`, `Parameter`, `Admitted` and `admit`. Use `Section`/`Context` only.

Proposed core (the theorem statements are the contract):

```coq
From Stdlib Require Import List Lia PeanoNat.
Import ListNotations.
Module LookaheadBoundedTraces.
Section Semantics.
  Context {Process State Error : Type}.
  Inductive Edge := Fired (label : list Process) (next : State) | Aborts (error : Error).
  Context (saturate : Process -> State + Error)   (* administrative reduction *)
          (steps : State -> list Edge)            (* EVERY enabled host COMM / guest rewrite *)
          (view : State -> Process).              (* reification *)
  Inductive Leaf := Reached (trace : list Process) (state : State)
                  | Failed (trace : list Process) (error : Error).
  Fixpoint grow (bound : nat) (path : list Process) (state : State) : list Leaf :=
    match bound with
    | 0 => [Reached path state]
    | S rest => match steps state with
      | [] => [Reached path state]
      | edges => flat_map (fun edge => match edge with
          | Fired label next => grow rest (path ++ label ++ [view next]) next
          | Aborts error => [Failed path error] end) edges end end.
  Definition explore (bound : nat) (input : Process) : list Leaf :=
    match saturate input with
    | inl initial => grow bound [input; view initial] initial
    | inr error => [Failed [input] error] end.
  (* success/failure = flat_map projections of Reached/Failed *)
```

`label` is `[]` for a host COMM and `[marker]` for a guest rewrite. This matches the trace shape `[input, saturated-initial, (proof-marker?, state)...]` [V delivery.rs:12-18; speculation.rs:964-990].

**Theorems.** Each theorem gets a `Print Assumptions` line.

1. `zero_bound_is_one_saturated_trace`: if `saturate P = inl s0`, then `explore 0 P = [Reached [P; view s0] s0]`. The corollary `zero_bound_first_node_is_the_subject` states that the unique success trace has head `P`. This is the isomorphism with a plain send.
2. `unsaturable_subject_is_one_failure`: if `saturate P = inr e`, then for every bound, `explore n P = [Failed [P] e]`.
3. `success_is_running_or_quiescent`. This uses the inductive relation `path_run path s d t f` (one `Fired` edge per step). The statement is: `In (Reached t f) (grow n path s) <-> exists d, d <= n /\ path_run path s d t f /\ (d = n \/ steps f = [])`.
4. `failure_is_one_aborted_edge`: `In (Failed t e) (grow n path s) <-> exists d f, d < n /\ path_run path s d t f /\ In (Aborts e) (steps f)`. Failure rules do not change.
5. `grow_compose`: `grow (n + k) path s = flat_map (continue_leaf k) (grow n path s)`. Here `continue_leaf k (Reached t f) = grow k t f` and `Failed` passes through. The proof uses induction on n, the lemma `flat_map_flat_map` (prove it locally if Stdlib does not have it), and the fact that a quiescent state is fixed.
6. `grow_relabel`: `grow k (pre ++ path) s = map (relabel pre) (grow k path s)`. Add a lemma that each leaf path extends its start path, and a lemma that the last node of each `Reached t f` is `view f`.
7. `continuation_law`. This is the program view: send `trace.last()` again. The statement is: `(forall f, saturate (view f) = inl f) -> explore (n + k) P = flat_map (fun l => match l with Reached t _ => map (splice t) (explore k (last t P)) | Failed t e => [Failed t e] end) (explore n P)`, with `splice t (Reached u f) = Reached (t ++ skipn 2 u) f` (and the same for `Failed`). The hypothesis is the re-rooting law: reification denotes the state. States are taken modulo α-renaming of unforgeable names, so "up to fresh names" is exactly the gap between this hypothesis and the Rust bytes.
8. `[*]`. Define the inductive `settles bound s`: the state is quiescent, or every `Fired` successor settles in `bound - 1`. Prove:
   - `grow_stable`: `settles b s -> grow (b + e) p s = grow b p s`.
   - Define `explore_all P O := exists b, (forall s0, saturate P = inl s0 -> settles b s0) /\ O = explore b P`.
   - `explore_all_is_functional`.
   - `explore_all_success_is_quiescent`.

Build wiring (proposal):
- Add `theories/LookaheadBoundedTraces.v` to R/formal/rocq/runtime_grammar/_CoqProject before line 142 [V _CoqProject:142].
- Add `RuntimeGrammar.LookaheadBoundedTraces` to `RUNTIME_GRAMMAR_SECURITY_MODULES` next to line 97 [V Makefile:97].

### 2.2 Changes in R/formal/rocq/runtime_grammar/theories/InstalledLookaheadEveryTrace.v

- `publish_success` [V :1031-1038]. Make `StepComplete traces | StepTruncated traces` publish after the same `forallb live` recheck. `StepRefused` and `StepIncomplete` still give `None`.
- Replace `refusal_and_truncation_never_publish_success` [V :1280-1285] with these theorems:
  - `refusal_and_incomplete_never_publish_success`;
  - `truncated_traces_publish_as_success`;
  - `zero_step_publishes_its_root_trace`. Its statement: `authorized` and `live` are true at `trace_current trace` -> `publish_success live (at_zero authorized trace (CompleteRoster roster)) = Some [trace]` for any roster.
- Keep `zero_step_enabled_roster_is_truncated` [V :1219-1224]. Internal classification does not change.
- Change the proof of `published_traces_rechecked_live` [V :1264-1278] so that both arms take the same path.
- Update the `Print Assumptions` list [V :1398-1406].
- Add one header paragraph with the 2026-12-09 ruling [V :1-27]. Recommended: change "Production correspondence" (lines 10-19) to a pointer to the property map (D9).

### 2.3 Changes in R/formal/rocq/rho_bridge/theories/LookaheadTraceDelivery.v

- In `CompletePathMapReply` [V :156-286]:
  - Change `prepare_reply` and `publish_reply` to take `finished running failure`. The success name is `pathmap_name (done ++ live)`.
  - Restate `published_reply_has_exactly_two_pathmap_names`, `failed_render_publishes_no_reply` (three-way) and `refused_guard_publishes_no_reply`.
  - Change `published_reply_contains_every_prepared_branch` so that the success name is `In e done \/ In e live`.
- Delete these items and their `Print Assumptions` lines [V :201-209, 273-285, 301]:
  - `VersionedTruncation`;
  - `internal_truncation_v2`;
  - `publish_with_internal_truncation`;
  - `internal_truncation_does_not_change_public_reply`.
- Keep `truncated_handle_is_a_name_not_a_trace_node`. It is still true for the v1 `^spec-truncated` channel.
- Change the header list "Production correspondence" [V :11-18] to a pointer to the property map (D9).

### 2.4 Targets, receipts and property maps

**Gates.** Run these serially, under the campaign's systemd-run memory caps:
- `make -C formal check-capped FORMAL_CAPPED_TARGET=rocq-runtime-grammar` [V R/formal/Makefile:107-108];
- `make -C formal check-capped FORMAL_CAPPED_TARGET=rocq-rho-bridge` [V :222-223];
- `python3 formal/scripts/check_rocq_zero_admission.py`.

For development, optionally add focused targets. They follow the pattern at [V R/formal/Makefile:113-114]:
- `rocq-runtime-installed-lookahead` builds `theories/LookaheadBoundedTraces.vo` and `theories/InstalledLookaheadEveryTrace.vo`;
- `rocq-rho-bridge-lookahead-delivery` builds `theories/LookaheadTraceDelivery.vo`.

**Receipts** (proposal). Follow the layout at [V R/formal/rocq/runtime_grammar/evidence/20261203-kernel-diff-r1/].
- Directory: `R/formal/rocq/runtime_grammar/evidence/20261209-lookahead-bounded-traces-r1/`.
- Model files: `model-check.{json,log}` with the sha256 of the 3 `.v` files and the `Print Assumptions` text "Closed under the global context", and `zero-admission.json`.
- Rust files after implementation: `rust-r1-inputs.json`, `rust-r1-check-1.{json,log}` and `rust-r1-summary.json`.
- N receipts: `N/docs/work-logs/m1-lookahead-fips-success-r1-{checks,sources}.json`, in the shape of `m1-lookahead-admission-r1-checks.json` [V].

**Property maps.**
- New file `R/formal/rocq/runtime_grammar/property-maps/LookaheadBoundedTraces.json`. Use the keys of `InstalledSharedRoute.json` [V]. Map each law to its tests:
  - theorems 1-2 -> the R server zero test, the N `[0]` test and the Regex zero assertions;
  - theorem 3 -> `generated_reply_success_is_finished_and_running` and the server test for finished and running branches;
  - theorem 4 -> the existing out-of-phlogistons tests;
  - theorems 5-7 -> the generated continuation properties and the N public continuation tests;
  - the re-rooting hypothesis -> `generated_reified_state_reroots_to_itself`;
  - theorem 8 -> the `[*]`-equals-`[n]` cases.
- Update R/docs/design/audits/installed-lookahead-demo-proof-property-map.md at lines 117, 119, 141 and 143 [V]. Replace the deleted and renamed theorems and tests.
- Update the rows in installed-lookahead-demo-proof-property-evidence.json at lines 71, 77, 111, 190, 257 and 287-288 [V].

## 3. Rust edits

### 3.1 R/rholang-runtime/src/speculation/delivery.rs (the FIPS success name)

- Add the field `pub fips_success: Par` to `SpeculationDelivery` [V :1948-1959]. Keep `success`, `truncated` and `failure` as they are, for `^spec-delivery`, `as_slice` and `on_report_channels` [V :1978-2001].
- `fips_reply` [V :1965-1967]:
  - before: `[&self.success, &self.failure]`
  - after: `[&self.fips_success, &self.failure]`
- Move the reify-and-integrity body of `truncated_entry` [V :2042-2050] into `fn running_elements(leaf: &TruncatedLeaf) -> Result<Vec<Par>, ReificationError>`. Add `pub fn running_entry(leaf) -> Result<Par, _>`, which is `ground_list(running_elements(leaf)?)`. `truncated_entry` then pushes the `(handle, frontier)` tuple onto `running_elements(leaf)?`.
- `deliver` [V :2081-2092]. For each truncated leaf, call `running_elements` once and push both entries. Build:
  `fips_success: trace_pathmap(success.iter().cloned().chain(running))`.
  Each state is reified once. Any refusal still refuses the whole delivery.
- Header [V :12-18, 52-68]:
  - Add `running-entry ::= public-trace` and "reply success = success-entry ∪ running-entry".
  - Change the ⚠ paragraph to say this: a reified last node continues the branch up to fresh unforgeable names. The handle is an exact host-side name for the internal resume.

### 3.2 R/rholang-runtime/src/speculation/server.rs

- Delete the `^spec-truncated-v2` publication in `publish_response`. It is the whole `if versioned { publisher.publish(ground_list([2, delivery.truncated]), &spec(SPEC_TRUNCATED_V2_CHANNEL)) }` block [V :1269-1279]. `ground_list` and `new_gint_par` remain in use [V :1319, 1754, 1772].
- Remove `SPEC_TRUNCATED_V2_CHANNEL` from the import [V :185].
- Rewrite the paragraph at [V :92-99] as follows: the v2/v3 reply is one atomic `(success, failure)` datum. `success` holds the finished branches and the branches that still run at the bound. The last node is the continuation. v1 is the explicit bare API.
- Recommended, one line at [V :1169]:
  - before: `.with_trace_mode(self.trace_mode);`
  - after: `.with_trace_mode(if versioned { TraceMode::EveryTrace } else { self.trace_mode });`
  - This makes the FIPS semantics independent of each composition. The default is IndependenceReduced [V :401]. Installed guests already force EveryTrace [V search.rs:933-946].
  - Update the doc of `with_trace_mode` [V :419-427]: "applies to the v1 bare API".
- v1 does not change. It gives one bare projected term per quiescent branch and the companion provenance, and it refuses installed FLTs [V :470-475, 1260-1267].

### 3.3 R/rholang-runtime/src/lookahead.rs

- Delete `SPEC_TRUNCATED_V2_CHANNEL` [V :120-124]. It is not in `SPEC_REPORT_CHANNELS` [V :171-177].
- Rewrite the wire-shape block [V :35-40] to show these forms:
  - `x!(P)[*] ⟿ @"^spec-all-v2"!([2, ⟦P⟧, bindings], x)`
  - `x!(P)[n] ⟿ @"^spec-n-v2"!([2, ⟦P⟧, bindings], n, x)`
  - v3 for a top-level FLT beside host processes
  - the explicit bare API `@"^spec-all"!(⟦P⟧, x)` and `@"^spec-n"!(⟦P⟧, n, x)`
- Result-shape table [V :57-65]: delete the truncated-v2 row. Change the v2 row to "success = finished ∪ running". Mark the v1 row "explicit bare API, quiescent only".
- Replace "Truncation is a THIRD outcome" [V :71-78] with a short section: the internal three-way classification feeds v1, `^spec-truncated` and `^spec-delivery`. The FIPS reply puts running branches in `success`.
- Mark the `spec_n_request` doc [V :192-198] as v1-only.

### 3.4 Surface lowering: leaf 12029

- R/rholang-runtime/src/rholang_ast.rs:4321:
  - before: `None => crate::lookahead::spec_all_request(payload, channel),`
  - after: `None => crate::lookahead::spec_all_request_v2(payload, Vec::new(), channel),`
- rholang_ast.rs:4351-4358:
  - before: `None => match i64::try_from(bound) { Ok(signed_bound) => spec_n_request(...), Err(_) => spec_n_request_v2(payload, bound, Vec::new(), channel) },`
  - after: `None => crate::lookahead::spec_n_request_v2(payload, bound, Vec::new(), channel),`
- Make the same two changes in R/rholang-runtime/tests/support/rholang_ast_recursive_oracle.rs:741 and 752-755 [V]. The oracle is compiled into rholang_ast.rs tests [V rholang_ast.rs:67-68].

Admission: a host-only or static subject with `[]` bindings is admitted on v2 [V InstalledLookaheadEveryTrace.v:251-252; server.rs:476-499]. A composite payload with an unbound installed FLT now refuses on v2 ("bindings do not cover"). Before, it refused on v1. In both cases the refusal goes to `^spec-err` [V server.rs:470-475, 487-497, 1091-1098].

### 3.5 Documentation comments that become false (R)

- search.rs:186-194 [V]: the `[0]` leaf is classified Truncated internally, and the FIPS reply puts it in `success`.
- service.rs:16-23 and 276-281 [V]: the `delivery` row and the `handles` doc.
- speculation.rs:1038-1047 [V]: "would not be a continuation of anything" becomes "continues the branch up to fresh names". The handle keeps the exact state.
- search.rs:912-913 is already corrected in the working tree [V git diff].

### 3.6 Subject and bound matrix after the change

| Subject | `[*]` | `[0]` | finite `[n]` |
|---|---|---|---|
| host-only, surface (v2) | success = quiescent traces | success = {[P, ⟦sat P⟧]}, or failure {[P, [code, msg]]} | success = finished before n ∪ running at n |
| direct installed FLT, surface (v2 + binding, InstalledGuestRoot) | same as above, EveryTrace is forced | {[t, t]} for a closed root (public configuration = reflected term) [V search.rs:1015-1027] | same as above |
| top-level FLT beside host processes, surface | v3, same rules | same | same |
| received installed state | raw v2/v3 envelope with explicit owner binding. The surface form is refused, because there is no binding [V InstalledLookaheadEveryTrace.v:424-430] | same | same |
| raw v1 `^spec-all` / `^spec-n` | bare terms of quiescent branches and provenance | no bare term if E(S) ≠ ∅ | quiescent only, plus `^spec-truncated` |

### 3.7 N code

`N/node/src/rust/runtime/f1r3lang.rs:255-257` already contains `.with_trace_mode(TraceMode::EveryTrace)` in the working tree [V git diff]. This is 12031. It is not committed. Commit it with this batch.

## 4. Continuation check

**What the program does.**
- `trace.last()` is the reified state after the last step. It is `⟦sat P⟧` for `[0]` [V search.rs:1019-1027, 1433-1465].
- **Running it.** It runs as an ordinary process. Re-rooting makes host runs follow the same step relation from the same state.
- **Sending it again with `[k]`.** Under EveryTrace, the result is the `[n+k]` result with each trace spliced as `t ++ u[2..]`. Failures pass through. This is theorem 7.

**Why EveryTrace is needed.**
- The sleep sets are cleared on resume or re-root [V search.rs:1086-1090].
- Merge modes drop traces [V search.rs:243-251].
- The law therefore fails under IndependenceReduced or DistinctConfigurations.

**States that reification cannot express.**
1. Per-datum and per-continuation `Blake2b512Random`, and the `Produce`/`Consume` sources [V delivery.rs:60-68; service.rs:276-281; speculation.rs:1040-1047].
   - A continued branch mints different names for each `new` that runs after step n.
   - So the law holds up to α-renaming. It is exact when no `new` body fires after the cut.
   - Names minted before the cut are GPrivate literals in the state. Two runs of the state share them.
2. A system continuation (`ScalaBodyRef`) gives `SystemContinuation` [V delivery.rs:1648-1651].
3. A waiting receive with aggregate cost authority gives `UnreifiableCostAuthority` [V :1652-1656].
4. A malformed continuation gives `EmptyChannelGroup` or `PatternArityMismatch` [V :1657-1662].
   - Items 2-4 refuse the whole publication. The result is no reply and a datum on `^spec-err` [V service.rs:571-580, 595-597; server.rs:1249-1255].
5. Installed-language capability. A reflected term carries owner tags, not the handle. A re-sent installed state needs an explicit binding [V InstalledLookaheadEveryTrace.v:117-125, 424-430; server.rs:487-497].
   - The working form is `@"^spec-all-v2"!([2, state, [[[], *regex, "Computation", 0]]], *x)`. The fixture already uses this form for a received Pattern [V regex_gslt_application.rho:533].
   - For a composite state, the v3 expression index must be recomputed against the reified Par.
   - "Running" a guest term in the host does nothing. Continuation means `[k]`.
6. Registered (in-Rho) guests, R only. A state contains the guest prelude and `^spec-leaf` data. Running it in the host breaks the rule that `^spec-leaf` is never host-visible [V lookahead.rs:149-158].

Partial-order and merge modes break the law (above). The public route must stay EveryTrace (3.2 and 3.7).

## 5. Tests

### 5.1 R tests to change

1. delivery.rs:388-485, `generated_delivery_preserves_complete_rosters_and_refuses_late_invalid_leaves` [V].
   - Give the truncated leaves inputs different from the success leaves. Today they are identical, and set mode would collapse them.
   - Assert that `fips_reply()[0] == &complete.fips_success` and that its members are the success entries plus the running entries.
   - Keep the late-invalid refusal.
2. server.rs:1897-1938, `versioned_reply_is_one_two_pathmap_datum` [V]. Delete the truncated-v2 lines 1918 and 1932-1937.
3. server.rs:1940-1964 [V]. Replace it with `versioned_zero_bound_returns_the_subject_trace`, which uses the same tick subject and bound 0. Assert:
   - reply[0] has length 1;
   - the trace has 2 nodes;
   - `trace[0] == subject`;
   - failure is 0;
   - `^spec-truncated` has 1 datum;
   - `^spec-err` is empty.
4. server.rs:2743-2756 and 2768-2775 in `generated_installed_publication_checks_live_owner_at_the_rspace_commit` [V]. Delete the truncated-v2 assertions.
5. rholang_ast/session_tests.rs:163-200, `generated_lookahead_source_bounds_preserve_range_and_wire` [V]. The expected value is always `spec_n_request_v2(Par::default(), value, Vec::new(), reply)`.
6. tests/x5_lookahead_lowering.rs [V]:
   - lines 108-118 and 122-132 expect `spec_all_request_v2(subject, vec![], channel)` and `spec_n_request_v2(subject, 7, vec![], channel)`;
   - lines 176-187 become `composite_payload_with_a_lexical_flt_uses_v2_without_binding`;
   - lines 214-219 become `ordinary_lookahead_uses_the_v2_request_shape`;
   - line 225 checks `SPEC_N_V2_CHANNEL` exactly;
   - lines 384-389 use `on(SPEC_ALL_V2_CHANNEL) == 2`;
   - update the imports at lines 28-29.
7. tests/x7_lookahead_end_to_end.rs.
   - The cells at lines 220-265, 274 and after, 404, 433, 479 and 604 read the v1 bare reply through the surface `[*]`/`[3]` [V]. Rewrite their sources to the explicit bare API: `@"^spec-all"!({X}, @"results")` and `@"^spec-n"!({X}, 3, @"results")`.
   - `assert_every_request_was_served` [V :194-207] checks all of `SPEC_REQUEST_CHANNELS`.
   - Add `surface_lookahead_delivers_one_fips_pair` with a host-only subject. Do not use Lambda: EveryTrace on the Lambda drive is expensive. Assert one datum, 2 PathMap payloads, success 1 and failure 0.
8. demos/flt-lookahead/01-04.rho and RUN-SHEET.md use surface `[*]` and bare FLT receives [V 01:49-52, 02:16-21, 03:73-78, 04:52-55; RUN-SHEET:44-47, 137-160]. Rewrite them to the explicit bare API and update the narrative.
   - tests/lookahead_demo.rs:482-487 counts `)[*]` [V]. Count `@"^spec-all"!(` instead.
   - The served and provenance counts at lines 161-180 do not change (I).
9. tests/s2_speculative_branching.rs:716-733 [V]. Keep the legacy asserts. Add `pathmap_len(&delivery.fips_success) == 1` under `[0]`.

### 5.2 New R tests (proposal)

All new tests use EveryTrace and the funded standalone path.
- **Server: `versioned_bound_includes_finished_and_running_branches`.**
  - Subject: `@"a"!(0) | for (_ <- @"a") { Nil } | for (_ <- @"a") { @"b"!(0) | for (_ <- @"b") { Nil } }`.
  - `[1]` gives success 2, both traces of 3 nodes. `[*]` gives success 2, with trace lengths 3 and 4. Failure is 0 in both cases.
- **Server: `versioned_requests_use_every_trace`.** Use this test if 3.2 is adopted. Use the default engine with two independent COMMs. Expect success 2. It is the R twin of the N 12031 test.
- **Search/service: `generated_host_continuation_composes`.**
  - Generate small programs with string channels and no `new`. Use n and k in 0..=2.
  - Compare the FIPS success and failure of `[n+k]` with the union of the splices over the continuations of `[n]`.
  - Variant `..._up_to_fresh_names`: bodies contain `new`. Compare after renaming each GPrivate id to its index of first occurrence in each trace.
- **`generated_reified_state_reroots_to_itself`.** For each success-trace node t_i with i ≥ 1, `[0]` on t_i gives `[t_i, t_i]`.
- **`continuation_matches_handle_resume_up_to_fresh_names`.** This is the 12028 bridge. Compare `Explorer::resume(handle, k)` with the splice of `explore(last, k)`.
- **Optional, for 9001.** `consumed([n+k]) == consumed([n]) + Σ consumed([k] from last t)`.

### 5.3 N tests (node/src/rust/api/repl_grpc_service.rs)

**Change the Regex test** `actual_regex_application_uses_shared_provider_public_route`.
- Lines 1091-1096 [V]: zero.success is a Set of length 1. The trace is `[forkYes, forkYes]`, where `expected_fork_yes = reflected_constructor(owner, "ForkYes", vec![])` (I).
- Lines 1098-1112 [V]: one.success has length 2. Each trace has length 4 and starts with `[forkYes, forkYes]`. The last nodes are `{expected_terminal, reflected_constructor(owner, "CallNullable", vec![expected_pattern])}`. `expected_pattern` is defined at line 1022.
- Delete the truncated-v2 block at lines 1113-1134 [V]. Add a check that `SPEC_N_V2_CHANNEL` has no pending requests. Today the test checks only all-v2 and all-v3 [V :1048-1074].
- **Continuation.** Read `regex.lookahead.continued` directly. It must hold 2 data, each `[s, f]`. For each continuation trace u:
  - assert `u[0] == u[1]`;
  - find t in one.success with `t.last() == u[0]`;
  - the set of splices must equal the choices set (lines 902-918).
  - This is `[1]` then `[*]` = `[*]` for an installed guest. It is exact, because no names are minted.

**Fixture change.** R/rholang-runtime/tests/fixtures/regex_gslt_application.rho:
- Add `lookaheadContinued` to the `new` list at line 515 [V].
- In the receiver at lines 549-552 [V], add:
  `match success.keys().toList() { [first, second] => { @"^spec-all-v2"!([2, first.last(), [[[], *regex, "Computation", 0]]], *lookaheadContinued) | @"^spec-all-v2"!([2, second.last(), [[[], *regex, "Computation", 0]]], *lookaheadContinued) } }`
- Add: `for(@s, @f <= lookaheadContinued) { @"regex.lookahead.continued"!([s, f]) }`.
- The reducer supports these calls [V N/rholang/src/rust/interpreter/reduce.rs:9157-9182 (`keys` on a set-mode EPathMap), 9535 (`toList` on ESet), 3366/9896 (`last`)].

**New test `public_lookahead_continues_a_returned_state`.** It uses `finite_public_service(10_000_000)` [V :304-358], whose source limit is 4096 bytes. Let P be `@"public.chain.a"!(0) | for (_ <- @"public.chain.a") { @"public.chain.b"!(0) } | for (_ <- @"public.chain.b") { @"public.chain.done"!(0) }`. The program sends:
- `first!(P)[1]`;
- `direct!(P)[*]`;
- on reply from `first`: `again!(trace.last())[*]`, where trace comes from `success.keys().toList()` with `[trace]`;
- and it runs the state with `match trace.last() { state => state }`. A fallback is `for (@state <- ch) { state }`.

Assert:
- first.success has 1 trace of 3 nodes and failure 0;
- direct.success has 1 trace T of 4 nodes;
- again.success has 1 trace u with `u[0] == t[2]` and `u[1] == u[0]`;
- `T == t ++ u[2..]`;
- the host has exactly `public.chain.done` = `[0]` and no `public.chain.a`;
- `^spec-err` is empty and the v2 request channels are empty.

**New test `public_zero_bound_returns_the_subject_trace`.**
- Use `zero!(@"public.zero.tick"!(1) | for (@value <- @"public.zero.tick") { @"public.zero.out"!(value) })[0]`. The program runs the returned state.
- Assert: success has 1 trace of 2 nodes, failure is 0, `public.zero.out` = `[1]`, `public.zero.tick` is empty and `^spec-err` is empty.

**Helpers.** Lift `trace_set` and `trace_states` out of `public_host_only_lookahead_keeps_both_interleavings` [V :583-600] to module scope. Per N CLAUDE.md, the new N tests have no comments.

### 5.4 Commands

- N [V N/docs/node/f1r3lang-evaluation.md:238-243]:
  `cargo +nightly-2026-09-03 test --locked -p node --no-default-features --features mettail-frontend --lib rust::api::repl_grpc_service::prepared_route_tests -- --test-threads=1`
- R (I):
  - `--lib speculation` and `rholang_ast::session_tests`, with the features used in the receipt `m1-lookahead-admission-r1-checks.json`;
  - `--test x5_lookahead_lowering`, `x7_lookahead_end_to_end` and `s2_speculative_branching`, with `lambda-runtime`;
  - `--test lookahead_demo`, with `calculator-runtime`.
- Make the R and N batches together. N uses the R constants, so removing the constant breaks the N compile until the N tests are updated.

## 6. Documents

### 6.1 R/docs/design/exploring/lookahead-traces-as-a-pathmap.md

- Line 3: add "revised 2026-12-09 for the bounded-lookahead ruling".
- Replace §2 (lines 36-62) [V] as follows:
  - `x` gets one datum with the names `success` and `failure`;
  - `success-entry ::= process-trace`, which contains the branches finished before n and the branches running at n;
  - `failure-entry ::= prefix ++ [[code, message]]`;
  - `[0]` gives `{[P, ⟦sat P⟧]}`, and `trace.nth(0)` is exactly P;
  - `[*]` gives only quiescent traces;
  - the last node is the continuation. Cite `LookaheadBoundedTraces.continuation_law` and the fresh-name limit;
  - the three-way classification stays internal. It feeds v1, `^spec-truncated` `[trace, handle, frontier]` and the quiescent-only `success` of `^spec-delivery`. The handle is only an internal exact resume. `^spec-truncated-v2` is retired.
- §5, lines 164-171: describe the two reply maps, the legacy aggregate and the four staging vectors. Update the caption of Figure 3 at line 186 (I: the puml says three sets).
- §7, point 4 at lines 252-253: "A reified state continues its branch up to names minted after the cut. The host-side handle keeps the exact state." Add the new Rocq file, properties and N public tests to the list at lines 255-263.
- §8, lines 279-280: replace the two bullets.
  - "Resolved 2026-12-09: no third public collection. Running branches are success members, and the last node is the continuation."
  - "The public route and every v2/v3 request use EveryTrace. Installed guests always use EveryTrace. IndependenceReduced remains only for the v1 bare API with registered in-Rho guests, and the continuation law does not hold there."
- Optional: in R/docs/design/plans/installed-gslt-lookahead-integration.md:73 [V], replace "versioned compatible representation for truncated resumable branches" with the ruling.

### 6.2 N/docs/node/f1r3lang-evaluation.md (STE)

Insert after line 123, which is the end of "Host policy":

```
## Lookahead reply

The public route serves `x!(P)[n]` and `x!(P)[*]`.
The engine runs `P` in a new sandbox and follows every possible trace.
The node selects the every-trace mode. A program cannot change the mode.
A step is one host COMM or one guest rewrite.
Administrative reduction is not a step.

The engine puts one datum on `x`. The datum has two PathMap values:

| Value | Contents |
| --- | --- |
| `success` | Each trace that stopped before step `n`. Each trace that still runs at step `n`. |
| `failure` | Each trace that aborted. The last item is `[code, message]`. |

`[*]` has no step limit. Its `success` value has only traces that stopped.
`[0]` does not make a step. Its `success` value has one trace, `[P, S]`.
`S` is the state of `P` after administrative reduction.

Each trace starts with `P`. The next item is the state before the first step.
Each step adds the next state.
A guest rewrite also adds a proof marker before its state.
The last state of a trace is the continuation of that trace.

A program can continue a trace in two ways:

1. Run the last state as a process.
2. Send the last state again with `x!(state)[k]`.

The second way gives the same traces as one request with the bound `n + k`.
The new unforgeable names in the traces can be different.
A returned state does not keep the random values that make these names.

An installed FLT state needs an owner binding when a program sends it again.
Use a v2 request with an explicit binding:
`@"^spec-all-v2"!([2, state, [[[], *language, "Category", 0]]], *x)`.
The surface form `x!(state)[k]` has no owner binding for a received value.
The node refuses that request.

A refused request puts no datum on `x`. The node puts one report on `^spec-err`.
The node refuses a request in these conditions:

- An owner binding is forged or revoked.
- The owner bindings do not cover each installed FLT in the subject.
- A state contains a system continuation.
- A state contains a waiting receive with cost authority.
- The host cannot pay for the sandbox COMMs at settlement.

A trace that uses all of its phlogiston in the sandbox goes to `failure`.
The engine also writes provenance data on `^spec-success`, `^spec-failure`,
`^spec-truncated` and `^spec-delivery`. These channels are not part of the reply.
```

Replace the Regex sentences at lines 262-265 [V] with:

```
The conjunction guard consumes `abcb` and retains `ax`. The disjunction guard consumes `ax`.
Lookahead reports one nullable trace and two distinct choice traces.
`forkYes[0]` reports one trace. Both items of that trace are `forkYes`.
`forkYes[1]` reports two traces. One trace ends in `doneBool(yes)`.
The other trace still runs and ends in `callNullable(a?)`.
The application sends the last state of each trace again with `[*]`.
Each joined trace is one of the two `forkYes[*]` choice traces.
The mixed trace count equals half the combined lengths of those two guest traces.
This counts each possible position of the host COMM in each guest trace.
```

After the command at lines 238-243, add:

```
The group also runs `public_lookahead_continues_a_returned_state` and `public_zero_bound_returns_the_subject_trace`.
These two tests use host processes only.
```

## 7. Tracker map (milestone 7397, aggregate 8990)

All tracker writes belong to the lead or the owner. I made none.

| Leaf | Status | Role in this plan |
|---|---|---|
| 12029 `mettail-m1-component-9002-1` | pending | Owns `fips_success`/`fips_reply`, the surface lowering and oracle, the x5, session, x7, demo and s2 changes, the Regex zero/one assertions, the N `[0]` test, and the docs in section 6. Its acceptance ("Real node PathMap receive/query and two-PathMap compatibility") is met by the N tests. Its scope ("Bare-result convenience stays explicit and separate") becomes the raw v1 API [V tracker body]. |
| 12030 `...-9002-2` | pending; depends on 12029 (claimed_done gate) | Re-scope it under the ruling. There is no versioned truncation extension. It owns the Rocq continuation law, the retirement of `^spec-truncated-v2`, the R composition and re-rooting properties, and the N continuation tests (host and Regex). Map its acceptance cases (round-trip, exhaustion/resume, malformed extension, compatibility) to: the existing v2 and u64 envelope tests, out-of-phlogistons failures plus the continuation, the existing malformed-envelope refusals, and the x7 raw v1 cells. The owner must amend the acceptance text. |
| 12028 `...-9000-2` | pending; blocked by 12027 [V] | No code change. Internal outcomes and `Explorer::resume` stay. Its "resume equivalence" case gets `continuation_matches_handle_resume_up_to_fresh_names`. |
| 9001 explorer-cost | pending | Owns the exact `[n]` boundary cases (`[0]`, `[1]`, finished and running) and the optional metering law. Counting does not change. |
| 12031 `...-9003-1` | pending, 80% | Prerequisite. The code and the test `public_host_only_lookahead_keeps_both_interleavings` are uncommitted in N [V]. Add the server rule from 3.2. |
| 12032 | pending | Not affected. |
| 8993 proof-mixed; 9694 and 9697 (claimed_done) | | `publish_success` and the zero/truncation theorems change. The property-map and evidence rows named in 2.4 become stale. The owner decides whether to reopen them or add a note. |
| 9004 u64-bound (claimed_done) | | Surface `[n]` no longer splits at `i64::MAX`. The generated session property changes. The u64 wire does not change. Refresh the evidence. |
| 8997 request-abi (in_progress) | | No change. Host-only v2 with `[]` bindings is already admitted. |
| 9006 public-acceptance | pending, 80% | Its P[0]/P[1]/P[*] PathMap matrix takes the updated Regex assertions and the three new public tests. |
| 9007 fips-docs | pending | Takes the FIPS-level clarifications if the owner wants them: the `[0]` trace shape and `keys().toList()` in place of `{| t, ..._ |}`. The component docs stay with 12029 and 12030. The FIPS text at line 41 already matches the ruling [V FIPS:41]. |
| 8998, 8999/12025/12026, 9059-9062, 9364/12033-12035, 10775, 14829 | | Not affected. 12025 (typed holes) could later allow the form `regex:Computation\`${s:Computation}\`` for a re-sent state (I). |
| M2: 9708 provider-aware continuation (7398) | | Stays M2. The internal resume for installed guests is not needed for M1 (I, from the earlier search). |

## 8. Risks and unverified points

1. The ruling says that `[0]` gives "one trace that ends in P".
   - The plan keeps the uniform shape `[P, ⟦sat P⟧]`. The last node is exactly P for closed installed roots [V search.rs:1019-1020]. For host processes it is P after administrative reduction (I). `trace.nth(0)` is always exactly P [V search.rs:993, 1027].
   - Ask the owner to confirm.
2. These frontend constructs are not verified (I). The tests will show the result.
   - `match success.keys().toList() { [t] => ... }` and the process-variable run `match trace.last() { state => state }`.
   - The FIPS pattern `{| trace, ..._ |}`. The PathMap grammar has no remainder syntax [V R/languages/src/rholang.rs:203-207].
3. Byte-exact re-rooting (`u[1] == u[0]`) for host states, and equal guest proof markers across a continuation, are expected but not verified (I). The marker holds location, owner, image, ordinal and receipt [V speculation.rs:964-990]. If the bytes differ, compare content fingerprints instead.
4. The surface `x!(state)[k]` on an installed state refuses, and the program then waits on `x`. A raw envelope is required. This limit is documented, not removed.
5. If the server rule in 3.2 is adopted, v2 requests with a registered Lambda guest run under EveryTrace and can be very expensive. Phlogiston bounds them. R tests move to raw v1.
6. Removing one publish shifts the `Publisher` randomness indices of later reports. Event bytes change, but there is no consensus activation [V N/docs/node/f1r3lang-evaluation.md:169-176].
7. Provenance channels still put data in the host tuplespace for every request [V server.rs:1281-1322]. This does not change. A possible follow-up is to stop it for v2.
8. `fips_success` makes a temporary clone of the success entries. The cost is O(L·D).
9. A request refusal still sends no reply. Only aborts go to `failure`. This matches report 06.
10. The text of 12030 conflicts with the ruling. The evidence of 9694, 9697 and 9004 becomes stale. Rewriting the demos changes the R demo narrative, and the owner may choose to retire those demos.
11. I inferred the R test feature flags and the exact command names.

### Critical Files for Implementation
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/rholang-runtime/src/speculation/delivery.rs
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/rholang-runtime/src/speculation/server.rs
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/rholang-runtime/src/rholang_ast.rs
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/formal/rocq/runtime_grammar/theories/InstalledLookaheadEveryTrace.v (and the new LookaheadBoundedTraces.v beside it)
- [WORKSPACE_ROOT]/f1r3node-rust-f1r3lang/node/src/rust/api/repl_grpc_service.rs

## 9. Implementation results and corrections

The batch is in R 0254e278 and N 66a053f8f. The R selection passes 395 of 395 tests, the lookahead feature targets pass 58 of 58, and the N public-route tests pass 12 of 12. The implementation found these statements of this report false or imprecise.

1. **Order of reified components (section 4, risk 3).**
   - `reify` orders the data of one channel by their `Produce` hashes, and the receives of one channel by their `Consume` hashes. Both hashes include the random state.
   - So a re-rooted or continued host state can list these components in a different order. Nothing else differs. `Par` is commutative, so the two states are structurally equal.
   - Byte-exact re-rooting does not hold for host states. The server test compares trace nodes with their top-level sends and receives sorted, as risk 3 allows.
   - Section 4 says that the law "is exact when no `new` body fires after the cut". This is false for host states. The law holds up to fresh names and up to this order.
   - The Regex continuation mints no names, and it stays byte-exact.
   - The ⚠ paragraph of delivery.rs, the `ResumableBranch` documentation, the continuation test header and N/docs/node/f1r3lang-evaluation.md state the order difference.
   - The header of the committed LookaheadBoundedTraces.v says that fresh names are the only difference. Batch D1 corrects that header and refreshes its receipts.
   - The section 5.2 server subject has two receives on `@"a"`, so a byte comparison across two requests fails for it.
2. **`match` (section 5.3 and risk 2).** The R Rholang grammar has no `match`. The fixtures and the N tests use receives: `for (@[first, second] <- …)`, `for (@[trace] <- traces)` and `for (@state <- states) { state }`.
3. **Section 3.5.** search.rs:912-913 was not changed in the working tree. Those lines document `Explorer::new` and are still true. The `[0]` leaf documentation at search.rs:186-194 is corrected.
4. **Section 5 tests.**
   - The law 3 test `generated_reply_success_is_finished_and_running` does not exist. Law 3 maps to the delivery proptest and to the server test `versioned_bound_includes_finished_and_running_branches`.
   - Law 2 had no test. `unsaturable_subject_is_one_failure_for_every_bound` is new.
   - The N line numbers of section 5.3 do not match N at 8113182c7.
5. **Section 5.1, item 7.** `@"^spec-all"!({X}, @"results")` puts a name in a data position. The working form passes the process `"results"`.
6. **Section 6.1, the bullet for §8 of lookahead-traces-as-a-pathmap.md.** The v1 bare API keeps the configured mode for every subject that has no installed guest. Host-only subjects are included, not only registered in-Rho guests.
7. **The running Regex branch** is the `CallNullable` term `nullable(a?)`.
8. **Step count of in-Rho guests (owner ruling OQ10 of report 27).**
   - For installed FLTs, no COMM that the lowering adds reaches the explorer as a step.
   - For a registered in-Rho guest, every COMM of the guest network is a step today. The x7 test of `^spec-n` with bound 3 counts the COMMs of the λ network.
   - This does not meet the step rule of record 9001. The guest-driver design (report 28) must give the rule that counts one step for each guest rewrite.
9. **Metering.** The metering law holds for each branch. The metering row of LookaheadBoundedTraces.json gives a counterexample over published traces.
