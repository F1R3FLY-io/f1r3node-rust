> **Record of the F1R3Lang M1 takeover of 2026-12-09** (pgmcp epic 5996, milestone 7397).
> A read-only design agent wrote this report after owner ruling c5996/ruling/OQ-multi-slot-20261209 (OQ7: build latent activation in M1). The orchestrator checked the corrections of section 1 against the code.
> `[WORKSPACE_ROOT]` is the directory that holds the campaign checkouts.
> **Status:** Design decided. The owner answered section 14 on 2026-12-09: OQ9 (c), OQ10 (a), OQ11 (a), OQ12 (a), OQ13 (b) and OQ14 (a). Each question in section 14 shows its answer. On 2026-12-10 the owner replaced OQ9 (c) with "lookahead only" (pgmcp c5996/ruling/lookahead-only-20261210): an FLT reduces only in lookahead, and no guest driver is built. Report 28 records the driver design that was not adopted. The owner answer OQ19 of report 28 changes the rights rule of sections 4.1, 5.3 and 5.6.

# M1 design pass: latent FLT activation in lookahead

Short names are the same as in report 25 (R, N, OC, SV, IP, LI, PJ). This report adds these:

- RA = R/rholang-runtime/src/rholang_ast.rs
- SP = R/rholang-runtime/src/speculation.rs
- SE = R/rholang-runtime/src/speculation/search.rs
- SS = R/rholang-runtime/src/speculation/service.rs
- RD = N/rholang/src/rust/interpreter/reduce.rs
- UM = N/rholang/src/rust/interpreter/util/mod.rs

Marks: V means that the author read the code at the cited line. I means inferred. The design agent changed no files and wrote nothing to the tracker.

Terms:

- **FLT**: a foreign-language term, a term of an installed language inside Rholang.
- **Latent FLT**: an FLT inside a receive body or a `new` body. It exists only when that body runs.
- **Slot**: the guest part of a lookahead state. A slot holds one FLT root and steps by the rules of its language.
- **Trampoline**: the lowering of an installed FLT with a run-time selector. The body asks the construct service for the term and waits for the reply before the rest of the body runs.
- **Grant**: a language handle in a v4 lookahead request. A slot steps only under a grant.

## 0. Summary

1. **Ordinary evaluation today.** It builds a latent installed FLT when its body runs, and then drops the FLT without an error. The guest never reduces (V, section 3.1).
2. **Correction to report 25.** One baseline row and risks 6 and 7 of report 25 were wrong. The N reducer does not raise an error. It drops the reflected expression and gives no signal (V, section 1). Report 25 now states the correct fact.
3. **Current lookahead stalls.** The lookahead sandbox has no construct service. So the trampoline of a latent FLT stalls, and no other process of that body runs (V for each code fact, I for the end-to-end result).
4. **Semantics.** Lookahead follows the FIPS: an FLT becomes a running slot when its body runs. Guest steps keep the host state, so host traces agree with ordinary evaluation (section 3.2).
5. **Administrative trampoline.** The sandbox gets the construct and pattern services. Their trampoline COMMs run as administrative reduction, so activation adds no step, and `[0]` activates FLTs in `new` bodies.
6. **Seam.** An R pre-scan finds each activated root before the reducer drops it. Only R changes. In N, only the tests change.
7. **Authority.** It stays explicit (OQ1). Each activation needs a v4 grant. The lowering emits a grant for each latent selector that is in scope at the lookahead site.
8. **Cost.** The new work is Rocq batch M0e and batches L1, L2 and L3. They add 17-24 engineer-days. The program of reports 25 and 27 becomes 70-99 engineer-days in 18 batches.

## 1. Corrections to report 25

| Report 25 text | Correction | Evidence |
|---|---|---|
| Baseline row: "The N reducer raises an error on any expression other than EVar or EMethod in process position" | `owned_evaluation_terms` keeps only EVar and EMethod expressions. It drops every other expression without an error, a reflected FLT root included. The `Undefined term` arm never receives an EList. | UM:145-154, RD:2370-2373 (V, checked again by the orchestrator) |
| Risk 6: a returned composite state that a program runs can hit reduce.rs:2370 | Ordinary evaluation drops the slot expressions without a signal. The guest part disappears and nothing reports the loss. | UM:145-154 (V), path (I) |
| Risk 7: a COMM that moves a Data FLT into process position aborts the branch | Ordinary evaluation and the current sandbox drop the FLT without a signal. With this design it activates under its grant, or the branch aborts (section 5.6). | UM:145-154 (V) |

## 2. Verified baseline

| Fact | Evidence |
|---|---|
| An installed FLT has a run-time selector. In a body it becomes `new ret in { construct!(req) \| for (r <- ret) { body' } }`, and its site becomes `*r`. | RA:3672-3742, RA:4519-4550 (V) |
| The trampoline holds back the whole body. All other processes of the body run only after the construct reply. | RA:3736-3740 (V) |
| Receive bodies and `new` bodies each go through `enter_body`. The site finder does not enter nested binders, so each body gets its own trampolines. | RA:4954, :3192, :3224, :6074 (V) |
| An FLT with a static selector lowers in place to its reflected EList. | RA:3019-3023, :7562-7575 (V) |
| An installed FLT receive pattern uses a second trampoline, on the pattern band. | RA:4700-4745 (V) |
| The construct request holds template text, holes, the root category, host fills and the reply channel. The service parses the text at activation. | LI:3196-3205, :3366-3404 (V) |
| Fills are host BoundVars of the enclosing scope. | RA:7577-7598 (V). They take their values when the trampoline send runs (I). |
| `*r` goes through the EVar arm. The reducer then evaluates the term as a process, and the filter drops the EList. | RD:2337-2350, UM:145-154 (V) |
| The main runtime gets install, parse, construct, pattern, theorem and semantic services as one bundle. | LI:3175-3194 (V) |
| An installed lookahead request carries no definitions. Its sandbox has only the base system processes. | SV:1149-1156, SS:416-430, SP:1488-1494 (V) |
| `lookahead_payload_binding` reads only the top-level drops of the payload. A latent FLT gets no binding. | RA:3598-3640 (V) |
| `composite_public` refuses a reflected root in every host datum, pattern, guard and continuation body. | IP:254-300 (V) |
| `fire` commits, then `dispatch` evaluates the body with the matched environment. This is R code. | SP:1700-1729, :1920-1941 (V) |
| Guest siblings keep the host state. | SE:1396-1414 (V) |
| The N reduction observer cannot reach the sandbox space. `create_rho_runtime` always wraps the space in `ChargingRSpace`, and `ChargingRSpace` does not forward `observe_reduction` or `step_gate`. | rho_runtime.rs:2062-2101, charging_rspace.rs:51-79, rspace_interface.rs:260-268 (V) |
| The observer never sees the body after a COMM. It sees match, if and new bodies without their environment. | rspace++/src/rspace/logging.rs:104-107, RD:2823-2836, :2884-2940 (V) |
| The R Rholang grammar has no `match`, `if`, `contract` or `bundle`. It has `<=` and `!?`. The lowering emits no Match, If or Bundle. | languages/src/rholang.rs:1077-1154 and a keyword search, RA:7423 (V) |
| LookaheadBoundedTraces.v exists. Its re-rooting hypothesis is `forall f, saturate (view f) = inl f`. LookaheadMultiSlot.v does not exist yet. | LookaheadBoundedTraces.v:77-84, :161-190 (V) |

## 3. Semantics

### 3.1 Ordinary evaluation today (V, section 2)

1. The body runs after its COMM. A `new` body runs at once.
2. `new ret` makes a fresh name. The send puts the request on the construct channel.
3. The system process builds the term and sends it on `ret`.
4. The trampoline receive fires. The rest of the body runs with `r` bound to the term.
5. `*r` makes the term a process, and the reducer drops it.

So ordinary evaluation never reduces an installed FLT, at the top level or latent. Only lookahead and explicit semantic services step guest terms (I).

### 3.2 Reference semantics and agreement

- **Lookahead follows the FIPS.** An FLT in process position is a process, and it reduces by its guest rules (FLT FIPS 580-581, V in report 25). The integration plan calls the inert reading incorrect (installed-gslt-lookahead-integration.md:9, V).
- **Guest steps are invisible to the host in M1.** A guest step never changes the host state (SE:1396-1414, V).
- **Agreement statement.** Remove the slots and the guest steps from a lookahead run. The result is a run of ordinary evaluation. Each ordinary run lifts to a lookahead run, or to a branch that aborts at an activation that is not admissible.
- **"Modulo nondeterminism".** This covers the order of confined administrative COMMs (section 5.1).
- **Outside lookahead.** An FLT reduces only in lookahead (owner ruling of 2026-12-10, which replaces OQ9 (c)). Ordinary evaluation drops an active FLT, as the reducer does today, so the FLT stays inert. A program that runs a returned state outside lookahead runs only its host part. A trace with slots continues only through a new lookahead.

### 3.3 The activation rule

- A reflected root becomes active when the host evaluator puts it in process position.
- Activation is part of the host step that runs the body. It is not a separate step.
- The trampoline COMMs are administrative reduction. They are not FIPS steps, because in the source the FLT is one process. The owner rule (OQ10): each lookahead step is one rewrite transition, not one COMM event, and one rewrite transition can need many COMMs.
- **`[0]`.** Yes, `new` activates. `new` is administrative (RD:2922-2940, SP:1660-1674, V). So `x!(new n in { L:Expr`a` })[0]` returns `[P, S]`, and S holds the slot. A receive body needs a COMM, so it stays latent.

| Position in the subject | Becomes active when | Mechanism |
|---|---|---|
| Installed FLT in a receive body | the receive fires | the trampoline settles, and the pre-scan finds `*r` |
| Installed FLT in a `new` body | the `new` runs (administrative) | same |
| Reflected value in a variable | a body evaluates the variable as a process | the pre-scan reads the value from the environment |
| Direct root in a body (static, or substituted) | the body runs | the pre-scan finds it in the top-level expressions |
| Root in a pattern | never | it is a pattern |
| Root in a payload, key or value | when a body evaluates it as a process | Data |

## 4. Authority and instances

### 4.1 Grants (v4) and claims (v2)

- **One grant.** A grant is a language handle (OQ1). An activation needs exactly one grant. The fingerprint of the root selects it.
- **Construct origin.** The handle in the construct request must also be equal to that grant (I).
- **Lowering.** Walk the whole payload, nested receive and `new` bodies included. Each run-time selector that is bound outside P becomes a grant. A selector bound inside P gets no grant. Its activation aborts unless the caller supplies the handle with `using` (X1) or raw v4.
- **v2 claims.** A claim on a Latent occurrence is now accepted (report 25 refused it). The claim admits the occurrence as inert, and its handle joins the activation grants.
- **Rights.** A slot needs Reduce, as today (IP:156-174, V). An inert Latent occurrence needs only a live grant. An activation under a live grant without Reduce stays inert: the root is not a slot, and the branch continues (owner answer OQ19 of report 28, 2026-12-10, after FLT FIPS lines 596-598). An explicit request whose top-level root lacks Reduce still fails with a capability error.
- **Category.** A construct origin gives the root category of the request. Other origins use the claim category or the root constructor (OQ1).
- **Grant normalization.** The provider sorts the grants and removes duplicates, so grant indexes stay stable across a continuation (I).
- **Publication.** `InstalledLookaheadPublication` checks every slot handle again at produce commit (SV:1101-1113, V). It covers activated slots with no change.

### 4.2 Instances

- **One slot for each run.** Each run of a body is a new instance. A persistent receive (`<=`) runs a fresh copy of the body for each COMM, so each COMM gives a fresh `ret`, a fresh construction and a new slot.
- **No `contract`.** The R grammar has no `contract` (V). The persistent receive covers that case.
- **Slots are a multiset.** Two firings can give equal terms. These are two slots, and EveryTrace lists the proofs of both, as SE:1396-1414 does for equal targets (V).
- **Unbounded activation.** Persistent data and a persistent receive activate without a limit. `[n]` bounds this, because each firing is a counted host step. Phlogiston bounds `[*]` (section 5.5). No slot limit exists (OQ13).

### 4.3 Holes that receive bindings fill

- **Values at activation.** A fill is the BoundVar of a receive binder (RA:7577-7598, V). The trampoline send substitutes it when the body runs, so each instance reads its own values (I).
- **Value and name fills.** A value fill converts by the H1 rules. A fill that holds a name is refused at construction, so the branch aborts (section 4.4).
- **Live holes.** A live hole (F1, OQ2) gives a `^live-slot-v1` envelope. Its port name is the name bound at activation. Until F1 lands, L2 aborts on an envelope.

### 4.4 Unforgeable names (report 25 section 3.6, ruling 9290)

- **Activated roots.** An activated root holds no GPrivate, GDeployId, GDeployerId or GSysAuthToken, except the reserved tags. If it holds one, the branch aborts.
- **Fills.** A fill that holds a name makes construction fail. The error of the system process aborts the branch (SE:1386-1392, V). In ordinary evaluation, the same error fails the deploy (I).
- **Reply names.** The `ret` names are sandbox names. A settled trampoline consumes them, so they never reach a slot.
- **An unsettled construct COMM.** When a construct COMM cannot settle (section 5.1), the published state holds the request and its handle. The handle came from the subject of the caller (I).
- **Determinism.** Settle fires in a fixed order, so every validator gets names from the same split positions (SE:968-972, V).
- **Renaming.** The continuation law holds up to a renaming of sandbox names, as in design 23.

## 5. Explorer and provider

The diagram shows one host step with activation. Only the host COMM at the top is a counted trace step.

```text
host COMM fires (one counted trace step)
        │
        ▼
dispatch(body, environment)
        │
        ├──► pre-scan of the body ─────────────────────────► activations
        ▼
reducer.eval(body)          the trampolines send construct requests
        │
        ▼
settle ◄────────────────────────────────────────────────┐
  1. service rendezvous on the construct or pattern band │
     fire it, no trace step, record the reply name       │
  2. confined reply rendezvous                           │
     fire it, no trace step, pre-scan its body ──────────┤──► activations
        │                                                │
        └── a rendezvous is still enabled ───────────────┘
        │
        ▼ no rendezvous is enabled
FiredStep { activated }
        │
        ▼
after_host_comm(previous, host, activated)
        │
        ▼
admit_activation, for each root:
  grant ─► live owner and Reduce ─► checked_input and name check
        ─► retained bytes ─► canonical insert
        │
        ├── the grant lacks Reduce ──► the root stays inert (OQ19)
        ├── a check refuses ──► the host edge aborts (one failure leaf)
        ▼
next configuration: host state and slots in canonical order
```

### 5.1 Settle: the administrative closure

The sandbox runs `settle` after `saturate` and after each `fire`:

1. Enumerate E(S) in its deterministic order (SE:64-75, V).
2. Find a service rendezvous. Its channel is on the construct or pattern band, its continuation is the installed system process, and no other continuation waits on that channel.
3. Fire it with no trace step. Decode the request. Record its reply name, handle and category.
4. Find a confined reply. Its channel is a recorded reply name with one datum and one linear, single-bind continuation. The name occurs nowhere else in the store.
5. Fire it with no trace step. The pre-scan (section 5.2) records the activated roots.
6. Do steps 1-5 again until neither kind of rendezvous is enabled.

Notes:

- **Why confinement makes eager firing sound.** No other process holds the name, so no other COMM can use it. If the check fails, the reply stays an ordinary host COMM.
- **The services.** They are `language_flt_construct_definition` and `language_flt_pattern_definition` (LI:3175-3194, V), built with the provider runtime.
- **Excluded services.** Install and theorem services stay out, because they change shared state (I). Parse and semantic services also stay out in M1, so an explicit call to them stays pending, as it does today.
- **Metering.** Each settle COMM is metered as a COMM (DR-131). No new metering seam is necessary.

### 5.2 Activation capture (the R pre-scan)

- **Where it runs.** `dispatch` has the body and its environment before `eval` (SP:1926-1941, V). `saturate` has the closed program (SP:1671-1674, V).
- **What it walks.** The pre-scan walks only the administrative region:
  - A reflected root in the top-level expressions is an activation.
  - For an EVar, the pre-scan reads the value from the environment and walks it as a process.
  - It walks the bodies of `news`, and treats the new binders as opaque.
  - It skips sends (data) and receives (latent).
- **Abort cases.** A root that is reachable through an EMethod, a Match, an If, a Bundle or a cost-signed term aborts the branch. R cannot decide these cases without evaluation. Of these forms, the R lowering emits only EMethod (V).
- **Implementation.** First apply the public N substitution to the administrative region, then scan it. This reuses the N environment semantics (I: confirm that the API is public).
- **Origin.** A value received on a recorded reply name has origin Construct. Other roots have origin Value or Direct.
- **Output.** `FiredStep` gets a new field, `activated: Vec<Activation>`.

### 5.3 Dynamic slots and locators

- **Admission.** `initial` and `after_host_comm` receive the activations. `admit_activation` does these steps for each one:
  1. Select the grant (section 4.1).
  2. Check the live owner. If the grant lacks the Reduce right, the root stays inert, and steps 3 to 5 do not run (OQ19).
  3. Run the exact re-admission `checked_input` (IP:609, V) with the name check.
  4. Charge the retained bytes, as IP:613-620 does (V).
  5. Insert the slot in canonical order.
- **Refusal.** If any step refuses, the host edge aborts with one failure leaf.
- **Canonical order.** It is the order of the slot expressions in the published composite `reify(host).append(slots)` (IP:305-310, V). Use the same comparator as the published Par (I: check whether that Par is sorted).
- **Locators.** Slot `i` has the locator `["expr", h + i]`, with `h = 0` (I). Activation can move the locators of later slots. Each trace node is a whole configuration, so traces stay exact.
- **Slot identity.** `GuestSlotState.binding_index` becomes the grant index (S1). An activated slot has no binding of its own.
- **Inert roots.** `composite_public` accepts a granted inert root in a datum or a body. A pattern root follows OQ14.
- **No provider.** If the explorer has no provider, any activation aborts the branch.
- **Resume.** `resume` passes no activations (SE:1063-1070, V).

### 5.4 EveryTrace and the continuation law

- **EveryTrace.** The provider still forces EveryTrace (SE:936-946, V). Activation adds no sleep set.
- **Re-rooting.** `reroot_roundtrip` with dynamic slots needs three facts:
  1. Settle completes at every node. A reified host holds only pending sends and receives, so a new saturation activates nothing (I).
  2. Slots re-admit as top-level expressions under the same grants.
  3. Slots stay in canonical order.
- **Unconfined replies.** A reply that failed the confinement check stays pending in both states. The check reads only the state, so it gives the same result after renaming.
- **C1.** A continuation must pass the grants of activated slots, with `using` or raw v4.

### 5.5 Budgets (existing seams only, D11 and D12)

| Item | Bound |
|---|---|
| Settle COMMs | sandbox phlogiston, as for any COMM |
| Pre-scan | existing reification limits (IP:255, V) |
| Admission | provider `ReflectedCodecBudget` (IP:115-154, V) |
| Active slots | no limit of their own (OQ13). Phlogiston and the byte limits of the reply bound them. |
| Guest steps | the limits of each slot language, as in S1 |

### 5.6 Refusal matrix

| Case | Result |
|---|---|
| Top-level root | slot (v2, v3, v4) |
| Data root | inert under a grant. It activates under that grant when a body evaluates it. |
| Latent root that the scan finds in a body | inert under a v2 claim or a v4 grant |
| Latent installed FLT (trampoline) | activates when its body runs |
| Activation without exactly one grant | abort |
| Activation under a grant without Reduce | inert (OQ19 of report 28) |
| Activation that holds a name, or a construct error | abort |
| Activation through EMethod, Match, If, Bundle or a cost-signed term | abort (OQ12) |
| Live envelope before F1 | abort |
| Pattern root | never a slot or a claim (OQ14) |
| v1 subject that activates a root | abort |

## 6. The seam

- **R only.** All edits are in rholang-runtime, so no batch needs the heavy `languages` rebuild.
- **N.** The N source does not change, and the reducer filter stays as it is. N gets public tests only. D11 is satisfied.
- **The N observer.** It could cover EMethod, Match and If exactly. It needs a forward in `ChargingRSpace`, which is N code outside R. This design does not use it (OQ12).
- **Soundness of the pre-scan.** It aborts where it cannot decide, so it is sound. It is complete for all programs that the R lowering emits, except EMethod results that hold roots (I).

## 7. Rocq plan (D9: language semantics only)

**New file.** Batch M0e adds R/formal/rocq/runtime_grammar/theories/LookaheadLatentActivation.v. It imports LookaheadBoundedTraces.v and LookaheadMultiSlot.v (M0b). With a separate file, S1 can close on M0b alone.

**Section variables:**

- `host_edges : Host -> list (Host * list Root + Error)`. Each host COMM, with the roots that its body puts in process position, up to administrative quiescence.
- `inject : Process -> (Host * list Root) + Error`. Administrative reduction of the subject.
- `admit : list Grant -> Root -> (nat * Term) + Error`.
- The per-slot guest roster and the canonical insert from M0b, and `reify` and `embed`.
- Rust facts become hypotheses. Example: settle and the pre-scan compute `host_edges`, and a reified host injects with no roots.

**Theorems:**

1. `slots_after_host_edge`: after a host edge, the slots are the old slots plus the admitted roots of that edge.
2. `guest_edge_frame_dynamic`: a guest edge keeps the host and the slot count.
3. `slots_come_from_activations`: each slot comes from `inject` or from a fired host edge. A latent root stays inert until its body runs.
4. `host_projection_sound`: if you remove the slots, each lookahead run becomes an ordinary host run. Guest edges become stutter steps.
5. `host_projection_complete`: each ordinary host run lifts to a lookahead run, or to one aborted edge at the first root that is not admissible.
6. `one_slot_per_activation`: the slot count after a run is the initial count plus the activations of its host edges.
7. `slot_grant_in_request`: the grant of each slot is a request grant.
8. `inadmissible_activation_is_one_failure` (OQ3).
9. `zero_bound_activates_administrative_roots`: an instance of `zero_bound_is_one_saturated_trace`.
10. `reroot_roundtrip_dynamic`: `saturate (view c) = inl c`. It follows from `inject (reify h) = inl (h, [])` and from idempotent admission.
11. `continuation_law_dynamic`: follows from `continuation_law` and theorem 10.
12. `every_trace_dynamic`: exploration is `grow` over the host and guest edges, with no pruning.
13. `confined_admin_closure_preserves_traces`: in an abstract system, eager firing of confined, deterministic steps keeps the visible traces. The run-time confinement check discharges the hypothesis.

**Wiring.** Follow report 25 section 2.5:

- Add the file to `_CoqProject` and to `RUNTIME_GRAMMAR_SECURITY_MODULES`.
- Add the target `rocq-runtime-lookahead-latent-activation` and the property map `LookaheadLatentActivation.json`.
- Both capped gates must show no Axiom, Parameter, Admitted or admit.

## 8. Rust edits

| File | Lines | Change |
|---|---|---|
| LI | 3175-3194 | Add `language_sandbox_definitions(runtime)`, with construct and pattern only. |
| LI | 3205-3273, 3366-3404 | Make the request decoder available to settle. |
| SP | 1441-1520 | New sandbox constructor with the sandbox definitions. |
| SP | 1671-1674, 1729, 1920-1969 | Add the pre-scan to `saturate` and `dispatch`. Add `settle` and `FiredStep.activated`. |
| SP | 1022-1036 | Use the grant index (S1). |
| new speculation/activation.rs | none | `Activation`, the pre-scan and the confinement check. |
| SE | 712-739 | `initial` and `after_host_comm` take activations. |
| SE | 987-1039, 1325-1340, 1063-1070 | Call settle and pass the activations. Abort in the host-only explorer. |
| IP | 248-311, 315-392, 590-630 | `admit_activation`, dynamic slots, granted inert roots. |
| SS | 416-455 | Use the sandbox definitions when a runtime exists. Send requests that have only grants to the provider. |
| SV | 464-692, 1138-1169 | Accept v2 Latent claims. Route grants with no slots. |
| RA | 3590-3641, 4299-4361 | Walk the payload for latent selectors and emit v4 grants. |

The sketch shows the new types and the two changed call sites. It is a design sketch, not code that compiles as written.

```rust
pub(crate) struct Activation {
    pub root: Par,
    pub origin: ActivationOrigin,
}

pub(crate) enum ActivationOrigin {
    Construct { handle: Par, category: String },
    Value,
    Direct,
}

// SE:734-738 after the change
fn after_host_comm(
    &mut self,
    previous: &CheckedGuestConfiguration,
    host: &SpeculativeState,
    activated: &[Activation],
) -> Result<CheckedGuestConfiguration, SpeculationError>;

// SP:1928-1940 after the change
let environment = build_env(payloads.clone());
self.ledger
    .extend(administrative_roots(&body, &environment, &self.reply_origins)?)?;
self.runtime
    .reducer
    .eval(body, &environment, Blake2b512Random::merge(randoms))
    .await?;
```

## 9. Tests

**R unit tests and proptests** (`cargo test -p rholang-runtime --lib speculation::`):

- L1:
  - `latent_flt_body_runs_like_ordinary_evaluation` (this test fails today, because the body stalls)
  - `construct_and_reply_are_not_trace_steps`
  - `unconfined_reply_stays_a_host_step`
  - `foreign_receive_on_construct_channel_blocks_settle`
  - `install_service_is_absent_in_sandbox`
  - `installed_pattern_receive_matches_in_sandbox` (report 25 risk 3)
  - proptest `settle_order_does_not_change_the_state`
- L2:
  - `receive_body_flt_activates_one_slot`
  - `persistent_receive_activates_a_slot_per_firing`
  - `new_body_flt_is_active_at_zero_bound`
  - `hole_takes_the_value_bound_at_activation`
  - `data_flt_evaluated_by_a_body_activates_under_grant`
  - `nested_trampolines_activate_each_root_once`
  - `activation_without_grant_aborts`
  - `name_fill_aborts_at_activation`
  - `method_reached_root_aborts`
  - `activated_slot_steps_under_its_grant`
  - proptests `host_projection_equals_host_only_exploration`, `prescan_matches_reference_evaluator`, `reroot_roundtrip_with_activated_slots` and `canonical_slot_order_is_stable`
- L3: `lowering_grants_latent_selector`, `inner_selector_gets_no_grant`, `v2_latent_claim_is_inert` and `grant_only_request_uses_provider`.

**N public tests.** They go in `prepared_route_tests` and run with the command of report 25:

- `public_lookahead_activates_latent_flt_after_one_step` (the `[1]` path, leaf 12023)
- `public_lookahead_new_body_flt_active_at_zero_bound`
- `public_lookahead_persistent_receive_one_slot_per_firing`
- `public_lookahead_latent_body_host_part_runs`
- `public_lookahead_latent_flt_without_grant_fails`
- C1: `public_lookahead_continues_activated_state`

## 10. Documentation

- installed-gslt-lookahead-integration.md: add the activation rule, settle and the refusal matrix, near :9 and :41-55.
- InstalledLookaheadEveryTrace.v: update the header at :10-19. Write the header of the new file.
- N/docs/node/f1r3lang-evaluation.md: add activation, the gap in ordinary evaluation and the new tests.
- The L1 work log records the corrections of section 1.
- FLT FIPS (under review): give the owner proposed text for the activation point and for trampolines that traces do not show.

## 11. Tracker map

- **9710** keeps charge invariants and the full proof of scanner termination. Its Latent activation clause moves to record L.
- **M1 record 14840 (record L): latent FLT activation in lookahead.**
  - Children: M0e, L1, L2 and L3.
  - It needs A and B (S1), 12034 (P2) and design 23.
  - It blocks C (F1), C1 and D1.
- **12023** (the `[1]` path): add the first N test of section 9 to its acceptance (I).
- **9364**: replace "a claim on a Latent occurrence is refused" with the matrix of section 5.6.
- **Report 25 risk 3** becomes an acceptance test of L1.

## 12. Batches

| # | Batch | After | Days |
|---|---|---|---|
| 4e | M0e activation model | M0b | 3-4 |
| 5a | L1 sandbox services and settle | P2 | 4-6 |
| 5b | L2 capture, admission and dynamic slots | S1, L1, M0e | 6-9 |
| 5c | L3 lowering grants, admission and routing | S1 | 2-3 |
| 11 | F1 (now also after L2) | S1, H2, M0d, L2 | 8-12 |
| 13 | C1 (1 more day for dynamic slots) | S1, F1, L2 | 3-4 |
| 14 | D1 (1 more day) | all | 4-5 |

**Totals.** The new work adds 17-24 engineer-days. The program of reports 25 and 27 becomes 70-99 engineer-days in 18 batches.

**Order:**

- L1 can run beside S1, after P2. It also removes the stall in host-only subjects.
- M0e runs beside S1, after M0b.
- L2 waits for S1, L1 and M0e. L3 runs beside L2.
- F1 comes after L2, so that a latent FLT can have a live fill. C1 and D1 come last.
- Critical path: M0b, S1, L2, F1, C1, D1.

## 13. Risks

1. **Confinement cost.** The confinement check scans the store once for each reply (I). Large states make settle slower.
2. **Pre-scan drift.** The pre-scan copies part of the evaluator. A differential proptest guards it, but a later N change can still make it drift.
3. **Abort where ordinary evaluation drops.** Activation through EMethod, Match or If aborts. Ordinary evaluation drops the root instead, so these branches differ (OQ12).
4. **Unmetered guests.** A divergent guest spends no phlogiston (report 25 risk 4). Activation adds slots, so this risk grows. No slot limit exists (OQ13). Phlogiston bounds the activations, because each activation after the first saturation needs a metered host COMM. Metering does not change: lookahead charges each committed sandbox COMM, and the theory limits bound each kernel operation, which is not metered (user decision 1 of 2026-10-16, the DR-131 extension, IP:126-151).
5. **Output growth.** EveryTrace output grows with each slot (report 25 risk 5). Persistent receives make it grow fastest.
6. **Published bytes.** An inserted slot moves later locators and markers. Published bytes change between builds (report 25 risk 12).
7. **Late errors.** A template error appears only at activation, because the language parses the template then.
8. **Compile-time guests.** The prelude and seed path does not change, so static FLTs there stay inert (I).
9. **Construction work.** Sandbox services run `spawn_blocking` work for each construction. Only the COMM charge meters it (I).
10. **Inert N observer.** The N observer seam does not work through `create_rho_runtime` (V). This can affect the live stepper. Tell the N owners.
11. **Changed outputs.** Subjects with latent installed FLTs show a stalled trampoline today. After L1 they show slots or failures.
12. **Returned states.** Ordinary evaluation drops the slots of a returned state without a signal, because an FLT reduces only in lookahead (owner ruling of 2026-12-10). The design 23 continuation by running the last state works only for host-only states. A state with slots continues through a new lookahead.

## 14. Owner questions

**OQ9. What does ordinary evaluation do with an active FLT?**

- Options:
  - (a) Keep the silent drop in M1 and document the gap. A trace continues only through a new lookahead.
  - (b) Make the reducer refuse an active FLT. This is an N reducer change that consensus sees.
  - (c) Add a host-side guest driver to ordinary evaluation.
- Recommendation: (a) in M1, then a decision between (b) and (c) in M2.
- Owner answer (2026-12-09): (c), in M1. Ordinary evaluation reduces each FLT by its guest rules. Report 28 designs the driver.
- Owner ruling (2026-12-10) replaces that answer: "lookahead only!" An FLT reduces only in lookahead, and ordinary evaluation keeps the drop of option (a). No guest driver is built (pgmcp c5996/ruling/lookahead-only-20261210).

**OQ10. Are trampoline COMMs administrative?**

- Options:
  - (a) Yes. Construct COMMs, pattern COMMs and confined replies are not steps, and `[0]` includes them. A reply that is not confined stays a host step.
  - (b) No. Each trampoline COMM is a step, so `[n]` depends on the lowering.
- Recommendation: (a).
- Owner answer (2026-12-09): (a), with this rule in the owner's words: "Option 1, each lookead step corresponds to a rewrite transition, not a COMM event. Multiple COMMs might be required for a single rewrite transition."

**OQ11. What gives authority to an activation?**

- Options:
  - (a) Explicit grants only. The lowering grants the selectors that are in scope at the lookahead site. Other selectors need `using` or raw v4.
  - (b) The handle in the construct request also gives authority.
- Recommendation: (a). It agrees with OQ1 and with report 25 section 3.5.
- Owner answer (2026-12-09): (a).

**OQ12. Which seam captures activations?**

- Options:
  - (a) The R pre-scan. Activation through EMethod, Match, If, Bundle or cost-signed terms aborts.
  - (b) The N observer, after a forward in `ChargingRSpace`.
- Recommendation: (a) in M1. Open a separate record for (b) as an N seam defect.
- Orchestrator note: ca-canary has its own wrapper at rholang/src/rust/interpreter/storage/charging_rspace.rs (V). So option (b) is also an edit of a ca-canary base file at G4, and that edit goes in the base edit register of phase B3.
- Owner answer (2026-12-09): (a).

**OQ13. Is there a limit on active slots?**

- Options:
  - (a) A server constant, for example 32. A step past the limit aborts.
  - (b) Only phlogiston and the reply byte limits.
- Recommendation: (a).
- Owner answer (2026-12-09): (b). No slot limit. Sections 4.2, 5.3, 5.5, 5.6, 7, 9 and 13 show this answer.

**OQ14. Does the Pattern class stay refused?**

- Options:
  - (a) A pattern root is never a slot or a claim. A host receive with an installed FLT pattern becomes inert under a grant with the Match right, after the L1 sandbox test passes.
  - (b) Refuse every pattern root in M1.
- Recommendation: (a). If the L1 test fails, use (b).
- Owner answer (2026-12-09): (a).

## 15. Critical files for the implementation

- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/rholang-runtime/src/speculation.rs
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/rholang-runtime/src/speculation/installed_provider.rs
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/rholang-runtime/src/speculation/search.rs
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/rholang-runtime/src/rholang_ast.rs
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/rholang-runtime/src/language_install.rs
