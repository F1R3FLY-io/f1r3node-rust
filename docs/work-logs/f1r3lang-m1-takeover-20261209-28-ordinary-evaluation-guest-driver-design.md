> **Record of the F1R3Lang M1 takeover of 2026-12-09** (pgmcp epic 5996, milestone 7397, record 14848).
> A read-only design agent wrote this report after owner ruling c5996/ruling/latent-activation-20261209 (OQ9 (c): add a guest driver to ordinary evaluation). The orchestrator checked three claims at the code: the channel tags in use (BD:246-266), the fired ledger (RN:28, :35, :404, :1657) and the deferral rule of ca-canary (CR:179-188, :724-742).
> `[WORKSPACE_ROOT]` is the directory that holds the campaign checkouts.
> **Status:** Not adopted. On 2026-12-10 the owner ruled "lookahead only!" (pgmcp c5996/ruling/lookahead-only-20261210). An FLT reduces only in lookahead, so the guest driver is not built, and record 14848 is cancelled. OQ15, OQ16, OQ17, OQ18, OQ21 and OQ23 are moot. OQ22 (a), the fired-ledger classification, still applies through section 6.5. OQ19: the owner chose "inert at a site", and report 27 sections 4.1, 5.3 and 5.6 now apply it to lookahead activations. OQ20: no change, because user decision 1 of 2026-10-16 (the DR-131 extension) already fixes the metering of lookahead. The in-Rho part of section 6.5 (registered in-Rho guests, the fired ledger and settle rule (c)) still gives the step-count rule of record 9001 under owner rule OQ10. The rest of this report records the design that was not adopted.

# M1 design pass: the guest driver for ordinary evaluation

Short names are the same as in reports 25 and 27 (R, N, SV, IP, LI, RA, SP, SE, SS, RD, UM). This report adds these:

- BD = R/rholang-codegen/src/system_process_band.rs
- RN = R/rholang-codegen/src/rho_net_drive.rs
- SM = R/rholang-runtime/src/semantic_service.rs
- PL = R/docs/design/plans/installed-gslt-lookahead-integration.md
- NF = N/node/src/rust/runtime/f1r3lang.rs
- NT = N/node/src/rust/api/repl_grpc_service.rs
- FF = [WORKSPACE_ROOT]/FIPS/under-review/2026-06-26-Foreign-Language-Terms/2026-06-26-Foreign-Language-Terms.md
- CR, CC, CP, CT, CH, CO = the ca-canary files reduce.rs, contract_call.rs, system_processes.rs, rho_runtime.rs, storage/charging_rspace.rs and accounting/costs.rs in rholang/src/rust/interpreter. Read them with `git -C N show origin/ca-canary:<path>`.

Evidence revisions: R at commit 15684259, N at commit 8113182c7, ca-canary at commit 5f7b930c1. The R working tree holds edits of the lookahead writer that are not committed. This report cites committed text, unless it says "working tree".

Marks: V means that the author read the code at the cited line in this pass. I means inferred. The design agent changed no files and wrote nothing to the tracker.

Terms:

- **Driver**: the new service on the drive band. It does one checked guest transition for each request.
- **Driver request**: the datum `[abi, [4, subject, grants, claims], count, k]`. A fifth field `done` is optional.
- **Site process**: the process that the lowering puts where an FLT is in process position.
- **Round**: one driver request and the run of its reply. A round is two COMMs.
- **Thread**: the chain of rounds that starts at one driver request.
- **Administrative COMM**: a COMM that a lowering or a driver adds. It is metered, and it is not a step (OQ10).
- **Fired ledger**: the channel `^fired:{fp}` of an in-Rho driver net. One rule label rests there for each rule firing.
- **Root, slot, grant, trampoline**: as in reports 25 and 27.

## 0. Summary

1. **What exists.** Only the kernel roster can step a term of an installed language (V, section 2). In-Rho nets and fold dataflow need a compile-time language definition.
2. **Driver.** A new deterministic system process on a reserved band does one checked guest transition for each request. It calls the same roster as lookahead. It is not a second evaluator.
3. **Seam.** The lowering puts a site process where an FLT is in process position. The reducer does not change. The design needs no ca-canary base edit (section 4).
4. **Activity rule.** A reflected root is active only as a top-level root of a request subject. The request is a lookahead request or a driver request. Every other root is inert in both evaluators (OQ15).
5. **Determinism.** The driver takes the first edge of the canonical roster. A run is a function of the request and the installed image.
6. **Normal form.** A finished run leaves no datum and no continuation. An optional `done` name receives the normal form.
7. **Metering.** One guest rewrite is one round of two COMMs. The base cost model prices both. Lookahead charges one round for each slot admission and each guest edge. The deploy budget is the one cross-language budget.
8. **Lookahead.** The sandbox captures a driver request and makes slots. It does not run the driver. Both evaluators run the same lowered process and the same step core.
9. **Step count.** Driver COMMs are administrative and never count (OQ10). For a registered in-Rho guest, the fired ledger of its net identifies the rewrite COMMs (section 6.5).
10. **Model.** The new Rocq file is OrdinaryGuestDriver.v (batch M0f). It holds language semantics only (D9).
11. **Cost.** New batches M0f and O1 to O5 add 19-27 engineer-days. Changes to L2, F1, X1 and D1 add 3-4 more. The program becomes 92-130 engineer-days in 24 batches.
12. **Limits.** The route stays standalone in M1. Before F1, a guest run at a site has no host-visible result other than cost and divergence.

## 1. Differences and proposed resolutions

The brief says: treat the FIPS as the reference, report each difference, and do not choose silently. These are the differences.

| # | Sources that differ | Proposed resolution |
|---|---|---|
| D1 | FF:583-591 asks for tag-keyed in-Rho drivers. FF:636-641 and PL:9 give an installed language only a verified kernel image. Record 8990 forbids a second evaluator. | The driver is a channel protocol on a reserved band. Its body is a deterministic system process that calls the kernel roster. The root tag selects the grant (OQ21). |
| D2 | OQ9 says that ordinary evaluation reduces each FLT. OQ11 (a) allows explicit grants only. A root that a variable reaches has no handle in ordinary evaluation. Report 27 section 3.3 activates it in lookahead (OQ12 (a)). | Such a root is inert in both evaluators, as FF:596-598 says for a caller without the right (OQ15). |
| D3 | Ruling Q2-FIPS: a program continues a state by running it. Report 25 section 3.5: a reply holds no handle. The brief: running must continue the guest parts. | Running a state is `*state` plus one driver request with explicit grants. Batch X1 gives the surface form (OQ18). |
| D4 | FF:596-598: without Reduce the FLT stays inert, and an explicit attempt gives a capability error. Report 27 section 4.1 refuses every slot without Reduce. | A site is inert. An explicit request fails. Lookahead follows the same split (OQ19). |
| D5 | DR-131 extension (user decision 1 of 2026-10-16): host work is not metered. SE:1939 asserts that guest edges are free. FF:855-868 and report 25 risk 4 ask for one budget. | Kernel work stays unmetered and bounded. Each guest transition costs the COMMs of one round (OQ20). |
| D6 | The provider refuses a language with no semantic image (IP:419-425 with SM:1816-1818). The FIPS treats a term with no enabled rule as a normal form. | The shared step core returns an empty roster for a missing image (section 3.6). |
| D7 | PL:63 forbids whole normalization as one opaque host COMM in lookahead. | The same rule holds in ordinary evaluation. One round is one transition. |
| D8 | A registered in-Rho guest counts each COMM of its net as a step (SE:1160-1204). OQ10 and record 9001 count one step for each guest rewrite. | The fired ledger separates rewrite COMMs from administrative COMMs (section 6.5, OQ22). |

## 2. Verified baseline

| Fact | Evidence |
|---|---|
| Ordinary evaluation keeps only EVar and EMethod expressions in process position. It drops a reflected root with no error. Both bases do this. | UM:145-154, RD:2337-2351 (V). CR:519-531 (V). |
| An installed FLT with a run-time selector lowers to a construct trampoline. Its site becomes `*r`. The lowering replaces the first site of a body in any position. | RA:3672-3741, RA:4519-4550 (V) |
| The lowering records each trampoline result in `direct_flt_results`. The lookahead lowering uses that map to find a direct payload root. | RA:2560, :3733, :3565-3588 (V) |
| `*r` lowers through the general `PDrop` arm. A static FLT lowers in place to its reflected term. | RA:3018, :3022-3024 (V) |
| The construct service is a deterministic system process on a reserved band. It makes one produce on the reply name. An error aborts the call. | LI:3196-3273 (V) |
| The main runtime gets all services as one bundle. The node takes that bundle with no change. | LI:3175-3194, NF:304-309 (V) |
| A band gives a channel and a body reference. Bands 1 to 10 and channel tags 0xF0 to 0xF9 are in use. The channel bytes are consensus-visible. | BD:6-17, :142-246, :278-305 (V) |
| Only the lookahead provider calls the rewrite roster outside tests. It prepares the roster under the handle with the Reduce right. It runs one accounted roster step. | IP:419-450 (V). `git grep` at R HEAD (V). |
| The roster order is canonical. The provider refuses when an occurrence ordinal differs from its position. An Undetermined or Refuted decision is a refusal. | IP:465-476, :520-528 (V) |
| The provider admits one closed root binding today. | IP:91-100 (V) |
| A language with no semantic image makes the roster preparation fail. | SM:1816-1818, R/grammar-core/src/installed.rs:979 (V) |
| The endpoint `rho:mettail:flt:reduce` runs one named action and replies. It is not a loop, and it does not use the roster. | R/rholang-runtime/src/semantic_service/wire.rs:18-52, SM:166-174 (V) |
| In-Rho drivers exist for compile-time languages only. The opt-in list holds Lambda and Ambient. Admission needs a `LanguageDef`. | RN:237, :242, :282-388 (V). R/mettail-elab/src and R/grammar-core/src have no `LanguageDef` use (V). |
| An in-Rho driver is one persistent `^drive` receiver family. Matching, firing, descent and join are all COMMs. Each rule firing leaves one label on the fired ledger. | RN:1-17, :22-71, :28, :35, :404-408, :1657 (V) |
| For a registered in-Rho guest, the sandbox holds the guest prelude and the drive seed. The explorer makes one level for each fired COMM. | SV:235-257, :1165-1174, SE:1160-1204 (V) |
| The R live stepper already classifies driver channels as silent classes. | R/rholang-runtime/src/step.rs:83-108, :1222-1240 (V) |
| The node route has no compile-time guest. | NF:317 (V) |
| The default rights of an installed language include Reduce. | R/grammar-core/src/installed.rs:118-127, NF:207-214 (V) |
| Guest edges spend no phlogiston in lookahead today. Lookahead charges back one COMM unit for each fired sandbox COMM. | SE:1939, IP:83-109, SS:47-70, SE:832-849, SV:222-224 (V) |
| The installed predicates of one guard share one work counter. An undetermined verdict refuses the commit. | R/rholang-runtime/src/guard_par_substrate.rs:1262-1345 (V) |
| A fill is a term of the hole category or an adapted native scalar. The construct service refuses a host process fill. | LI:2136-2152, :2269 (V) |
| ca-canary: a system-process continuation runs inline. A Rholang body continuation is deferred to the dispatch scope of `inj`. | CR:179-188, :239-256, :633-667, :724-742 (V) |
| ca-canary: `ContractCall` holds only the dispatcher. Its producer is `FnOnce`. The produce goes through the reducer. A handler error propagates. | CC:24-45, dispatch.rs:35-51 (V) |
| ca-canary: `ProcessContext` has no space and no cost handle. No system process charges host work. The `extra_system_processes` seam exists. `create_rho_runtime` takes no matcher. | CP:667-678, :712-729, CT:1515, :1573, :2056-2062 (V) |
| ca-canary: `ChargingRSpace` prices produce, consume and COMM events with public cost functions. | CH:157-233, :394-512, CO:358-432 (V) |
| Old base: `ProcessContext` has `space` and `cost`. `RuntimeBudget`, `reserve_comm`, `unapply_owned` and `validate_extra_system_processes` exist only there. | N rholang/src/rust/interpreter: system_processes.rs:672-685, accounting/mod.rs:154, metering.rs:94, contract_call.rs:82, rho_runtime.rs:1567 (V) |
| Old base: a detached-spawn driver runs continuations. A long COMM chain does not grow the stack. | RD:141-153 (V) |
| The route refuses use outside standalone mode. | NF:160-182 (V) |
| The node installs trusted Rholang at startup with a checkpoint. | NF:95-155 (V) |
| LookaheadBoundedTraces.v has abstract `saturate`, `steps` and `view`. LookaheadMultiSlot.v and LookaheadLatentActivation.v do not exist yet. M0a and M0c are committed. | R/formal/rocq/runtime_grammar/theories (V), R commit 15684259 (V) |

**Conclusion for question 1.** The kernel roster is the only engine that can step an installed term by its rewrite rules. These parts are missing:

- a seam that sees an FLT in process position
- a step service for ordinary evaluation
- a rule that selects one edge for one run
- a loop that the reducer can run without deep nesting
- a price for guest steps in lookahead
- a rule for the sandbox.

## 3. Semantics

### 3.1 The activity rule

**Rule.** A reflected root is active only as a top-level root of a request subject. A request is a lookahead request or a driver request. The lowering emits a driver request for each FLT in process position. Every other root is inert data in both evaluators.

**Process position.** The FLT is the body, or a component of the parallel composition at the top of a body. A body is a receive body, a `new` body or the program. The site finder of RA already visits each body separately (RA:3672-3678, V).

| Position of the FLT or root | Ordinary evaluation | Lookahead |
|---|---|---|
| FLT in process position of a body | The site process starts a thread when the body runs. | The sandbox captures the request when the body runs. The root becomes a slot. |
| FLT in a send payload, a collection, a quote or a guard | data, inert | data, inert |
| FLT in a receive pattern | a pattern (OQ14) | a pattern (OQ14) |
| Top-level root of a lookahead payload | not applicable | a slot under its owner binding or grant (reports 23 and 25) |
| Top-level root of a driver request subject | a thread under the grants of the request | a slot, if each grant is a grant of the lookahead request |
| Root that a variable reaches (`*t`), or a bare root in a body | inert, the reducer drops it | inert, the reducer drops it |

**Why.** OQ11 (a) permits explicit grants only. A bare root holds a fingerprint and no handle, and a fingerprint grants nothing (PL:51, V). FF:596-598 says that an FLT stays inert for a caller without the right.

**How a program runs a received term.** It uses the single-hole template ``h:Cat`${t:Cat}` `` in process position, or it sends an explicit driver request. Report 25 section 3.5 cites the template rule (I in this pass).

**`[0]`.** A `new` body is administrative. Its construct COMMs and its captured request are administrative too. So `x!(new n in { h:Cat`t` })[0]` still returns a state with the slot, as report 27 section 3.3 says.

### 3.2 The driver request and one round

```text
request = ["mettail-language-flt-drive/1", [4, subject, grants, claims], count, k]
        | ["mettail-language-flt-drive/1", [4, subject, grants, claims], count, k, done]

site    = new k in { D!(request, count 0) | for (p <- k) { *p } }

reply on k, one for each request:
  step  = D!(request with the successor roots and count + 1) | for (p <- k) { *p }
  halt  = Nil                 when the request has no done name
        | done!(roots)        when the request has a done name
```

- **Channel.** D is `LANGUAGE_FLT_DRIVE_BAND.channel(0, abi)`: band 11, channel tag 0xFA. One channel serves all languages. A runtime fixes its system processes at creation (CT:1515, :1573, V), so a channel for each installed language is not possible.
- **Envelope.** `[4, subject, grants, claims]` is the v4 envelope of report 25 section 3.2. One decoder and one admission serve lookahead and the driver.
- **Subject.** The driver reads only the top-level reflected roots of the subject. It does not run other components.
- **Grants.** The fingerprint of a root selects exactly one grant. A site sends its selector as the one grant. It sends one claim with the root category of the template.
- **Count.** `count` is the number of guest steps that the thread has done. It also makes each request datum distinct.
- **Reply.** The driver makes exactly one produce on k for each request. On an error it produces nothing and the call fails.
- **Reuse of k.** The step process holds the same name k. A round never leaves a continuation behind.
- **Admission.** Each round admits each root again: live owner, Reduce right, codec check and name check. The provider does the same for each roster (IP:427-438, V).

```text
 Source     for (_ <- c) { h:Cat`t` | Q }
                │
                │ lowering (RA): the FLT is in process position
                ▼
 Lowered    for (_ <- c) {
              new ret in {
                construct!([abi, h, template, fills, *ret])
                | for (r <- ret) {
                    Q
                    | new k in { D!([abi, [4, *r, [h], claims], 0, *k])
                               | for (p <- k) { *p } } } } }
                │
                │ COMM on c                                    step (host)
                ▼
            construct COMM and reply COMM on ret               administrative
                │
                │ r = T0, a reflected root (data)
                ▼
      ┌──▶  request [abi, [4, Ti, [h], claims], i, k] rests on D
      │         │
      │         │ D COMM: the driver admits Ti under h and asks
      │         │ the kernel for the canonical roster of Ti
      │         ▼
      │     roster not empty ───────────────────────────────  step (guest)
      │         │ the driver takes edge 0, Ti ⟶ Ti+1, and produces on k:
      │         │   D!([abi, [4, Ti+1, [h], claims], i+1, k]) | for (p <- k) { *p }
      │         ▼
      └──── k COMM: the site continuation runs the reply       administrative

            roster empty ───────────────────────────────────  administrative
                │ the driver produces on k:  Nil   (or done!(Tn))
                ▼
            k COMM: the reply runs                             administrative
                │
                ▼
            normal form Tn: no datum and no continuation remain
```

**Why a round has a Rholang hop.** On ca-canary a system-process continuation runs inline (CR:179-188, V). A driver that sends the next request to itself nests one future for each guest step. A Rholang body continuation is deferred (CR:724-742, V). The reply on k passes through such a body, so the depth stays constant (I). One reply for each call also fits the `FnOnce` producer (CC:35-42, V).

**Invariants.**

1. One request gives one produce, or one failure.
2. The reply is a function of the request, the installed image and the policy limits.
3. A failure produces nothing.
4. A finished thread leaves no datum and no continuation.

### 3.3 Rule choice and determinism

- **One root.** The driver takes edge 0 of the roster. The roster order is canonical (IP:520-528, V).
- **Several roots.** The driver starts at root `count mod s` for s roots. It takes the first root with a roster that is not empty, and edge 0 of that roster. A root that stays enabled waits at most s - 1 rounds (I).
- **Replay.** The handler has a deterministic body reference outside `non_deterministic_ops()`, as the construct service has. Replay executes the handler again and gets the same reply (I).
- **Guest nondeterminism.** A guest relation can have several edges. The regex fixture has such rules (R/rholang-runtime/tests/fixtures/regex_gslt_application.rho:197-200, V). Ordinary evaluation follows one path. Lookahead explores all paths (section 6.3).
- **Meaning of "where ordinary process reduction is enabled".** A thread is enabled when its request rests on D. The tuple space interleaves thread rounds and host COMMs in any order.

OQ16 gives the alternatives.

### 3.4 What remains at a guest normal form

- A thread halts when every root has an empty roster.
- Without a `done` name the reply is `Nil`. Nothing remains in the tuple space.
- With a `done` name the reply sends the final roots as one datum on `done`.
- A normal form holds no host process in M1, because a fill is a guest term or a native scalar (LI:2269, V). So nothing can run after the halt.
- **Consequence.** Before F1, a thread at a site changes only cost and termination. The `done` name, running fills (F1) and returned states make guest results visible to the host.

### 3.5 Holes, fills and live ports

- **Static holes.** The construct service splices fills when the trampoline send runs. The driver receives a closed root.
- **Names.** A fill that holds a name makes construction fail (ruling 9290). The driver admission repeats the name check.
- **Live envelope before F1.** The driver refuses `[^live-slot-v1, ...]`, as lookahead does (report 27 section 5.6).
- **Port sources with F1 (I).** The driver cannot read the tuple space (CP:667-678, V). For an envelope with ports, the reply is a peek join on the ports, followed by a resolved request. The join waits until each port has a datum. That is the rule "no datum, no edge" of report 25 section 3.4. The peek COMM is administrative. The next D COMM grafts the values and takes the first rule step.
- **Child sources with F1 (I).** The request holds each child as a root under its own grant (FF:593-598). The rotation steps the children. The driver drops them when the parent resolves.
- **Scope.** The driver side of running fills is part of F1. It adds 2-3 engineer-days there.

### 3.6 A language with no rewrite rules

- A language with an image and zero rules gives an empty proven roster. The thread halts in one round.
- A language with no semantic image makes the roster preparation fail today (SM:1816-1818, V). The shared step core returns an empty roster in that case (D6).
- Lookahead changes with the core: such a slot is quiescent and no longer a refusal (I).
- The lowering cannot skip the request, because the selector is a run-time value.

### 3.7 Refusals

"Fails" means that the handler returns an `InterpreterError`, as the construct service does (LI:3196-3204, V). The evaluation then fails.

| Condition | Site request | Explicit request (`done` name) | Lookahead capture |
|---|---|---|---|
| Wrong ABI or wrong shape | fails | fails | the branch aborts |
| A root has no grant of its fingerprint, or has two | fails | fails | the branch aborts (report 27 section 5.6) |
| A grant is not a grant of the lookahead request | not applicable | not applicable | the branch aborts (OQ11 (a)) |
| The handle is not live or lacks Reduce | inert: the thread halts at once | fails with a capability error | inert for a site request (OQ19) |
| A root holds an unforgeable name | fails | fails | the branch aborts |
| Undetermined, Refuted, or a codec or budget refusal | fails | fails | the branch aborts |
| A live envelope before F1 | fails | fails | the branch aborts |
| A `done` request inside a lookahead payload | not applicable | not applicable | the branch aborts in M1 |

## 4. The seam (question 3)

### 4.1 Options

| Option | What changes | Source of the handle | What consensus sees | ca-canary base edits | Verdict |
|---|---|---|---|---|---|
| (a) The lowering emits driver requests. A reducer hook handles roots that a variable reaches. | RA, a new service, and the reducer filter | Site: the selector. Hook: none. The hook must find a language by fingerprint. | Driver COMMs, and a new reducer rule in every evaluation | CR:519-531 and a hook interface. Two register entries. | Reject the hook. It gives authority by fingerprint (OQ11, PL:51). It edits consensus code against the plan default. |
| (b) The reducer routes each reflected root in process position to a driver channel. | The reducer filter and a new service | None for any root | A new reducer rule, and driver COMMs that the source does not show | CR:519-531 and the produce path | Reject. Every root has the authority problem. |
| (c) An FLT in process position is a tag-keyed send that a driver contract consumes. | RA and a new service. The reducer does not change. | The selector of the site, or the grants of an explicit request | Ordinary produce, consume and COMM events on a reserved channel and a fresh name | None | **Recommended.** |

A variant of (c) lets the construct service return a process that holds the request. Reject it. The value then carries the handle to every receiver.

### 4.2 Why the driver body is a system process

- An in-Rho net needs a `LanguageDef` at compile time (RN:282-388, V). An installed language has only a verified kernel image (FF:636-641, PL:9, V).
- The kernel roster is the one authored relation. A net for an installed language is a second evaluator. Record 8990 forbids that.
- The channel protocol keeps the FIPS shape: a send that a driver consumes, with dispatch by the language tag.

### 4.3 Consensus visibility of option (c)

- **New constants.** Band 11, channel tag 0xFA, the ABI string and the body reference are consensus-visible (BD:278-287, V).
- **Events.** Each round adds two COMMs with their produce and consume events.
- **Replay.** The handler is deterministic. A validator needs the same installed-language table to replay. That table is local to one node today (I). The route refuses use outside standalone mode (NF:160-182, V). M1 keeps that refusal (OQ23).
- **State.** A finished thread leaves the tuple space unchanged.
- **Base edit register.** This design adds no entry.
- **Port.** Phase B5 adapts the driver definition together with the construct definition. The handler needs only the dispatcher and one produce (CC:31-45, V).

## 5. Metering (question 4, D12)

### 5.1 Ordinary evaluation

- A round is two COMMs, two produces, one send evaluation and one receive evaluation. The unchanged base prices them.
- **Old base.** DR-131 gives one unit for each COMM. One guest rewrite costs two units (I).
- **ca-canary.** `ChargingRSpace` prices each COMM with `comm_copy_cost`, `event_storage_cost` and `comm_event_storage_cost` (CH:394-512, CO:415-432, V). The D COMM costs about 192 units plus one unit for each 32 bytes of the request (I).
- The design adds no metering code and no cost constant on this path.
- The driver does not charge host work. No system process does on ca-canary (CP, V).
- Each call has a work bound: the limits of the installed theory and the codec budget (IP:115-154, :444-450, V).
- A call that exceeds a bound gives Undetermined. The handler fails and produces nothing (FF:629-634).

```math
\mathrm{comms}_{\mathrm{ord}}(j) = 2\,(j + 1)
```

Here j is the number of guest rewrites of one thread. The last round finds the empty roster.

### 5.2 Lookahead (report 25 risk 4, report 27 risk 4)

**Law.** Lookahead charges, for each slot, the COMMs that ordinary evaluation fires for that slot.

- A captured site request fires two sandbox COMMs. Settle meters them as COMMs (L1).
- A slot from a top-level payload root has no request. The explorer charges one round at admission.
- Each explored guest edge charges one round.
- **Old base.** One round adds two to the consumed count of the sandbox (SP:1569). The server charges that count back with `charge_host_comms` (SE:832-849, V). No second charge path exists.
- **ca-canary.** One round is the sum of the base cost functions for the two COMMs and the reply evaluation (I). Phase B5 writes it. A differential test compares it with a real ordinary round.
- SE:1939 asserts a zero cost for guest edges. That assertion changes.
- Kernel and codec work stays unmetered, as user decision 1 of 2026-10-16 says (IP:83-109, V).

```math
\mathrm{charge}_{\mathrm{look}}(j) = 2\,(1 + j) = \mathrm{comms}_{\mathrm{ord}}(j)
```

The equation holds for one slot on a quiescent branch with j rewrites.

### 5.3 Off-interpreter work is bounded and reject-safe

- **Guards.** The matcher evaluates a where-guard outside the interpreter. The predicates of one guard share one work counter, and an undetermined verdict refuses the commit (guard_par_substrate.rs:1286-1313, V).
- **Rule premises.** The kernel evaluates conditional rules inside one roster call under `SemanticTransitionLimits` (IP:444-450, V).
- **Driver.** The handler is the third site. Each call has the same limits and the same refusal.
- **ca-canary.** `create_rho_runtime` takes no matcher (CT:2056-2062, V). The guard port is a G4 item. This design does not change it.

### 5.4 One cross-language budget

- Termination is not modular for combined rewrite systems (Toyama 1987, cited at FF:855-868). A budget for each language proves nothing for a composite.
- The deploy phlogiston is the one budget. Every round of every language draws on the same budget.
- With budget B and a minimum round price c, the total count of guest rewrites has this bound:

```math
j_{\mathrm{total}} \le \left\lfloor B / c \right\rfloor, \qquad c \ge 2 \text{ COMM prices}
```

- In lookahead, the sandbox takes its funds from the host budget (SP:1541, V). Host edges and all slots draw on that one fund.

## 6. Agreement with lookahead (question 5)

### 6.1 The driver does not run in the sandbox

- The ordinary driver takes one edge. Lookahead must return every branch (EveryTrace, ruling Q2-FIPS).
- So the sandbox binds the drive band to a capture handler. The provider steps the slots with the same step core.
- Both evaluators share the lowered process, the request decoder, the admission and the roster. They differ in one point: edge 0, or all edges.

### 6.2 The capture rule

1. The drive band joins the band set of settle rule (a) of L1.
2. The capture handler decodes the request. It records the roots, the grants and the claims as activations.
3. The handler produces `Nil` on k.
4. Settle rule (b) of L1 fires that reply as a confined reply. The site process is then gone from the host store.
5. `admit_activation` (L2) checks that each grant is a grant of the lookahead request. It then admits each root as a slot.

Capture adds no trace step. The public state shows the slot as a bare root, as report 25 decided.

### 6.3 The agreement theorem

Let P be a lowered program. `Ord_any` is the ordinary machine in which the driver can take any roster edge. `Ord_pick` is the machine with the rule of section 3.3. `vis` removes the administrative COMMs from a run. `Look` is the lookahead system of batch M0e.

```math
\mathrm{vis}\bigl(\mathrm{Runs}(\mathrm{Ord}_{\mathrm{pick}}, P)\bigr) \subseteq \mathrm{vis}\bigl(\mathrm{Runs}(\mathrm{Ord}_{\mathrm{any}}, P)\bigr) = \mathrm{Paths}\bigl(\mathrm{Look}, \mathrm{inject}(P)\bigr)
```

- **Sound.** The visible steps of each ordinary run are a path of the lookahead graph. The end configuration erases to the end state of that path.
- **Complete.** Each lookahead path with no aborted edge is the visible part of some run of `Ord_any`.
- **Refinement.** Each run of `Ord_pick` is a run of `Ord_any`.
- **Limits.** A missing lookahead grant aborts only in lookahead (OQ11 (a)). A `done` request aborts only in lookahead in M1.

### 6.4 Continuation of a returned state

- A returned state is `reify(host)` with the slot roots as top-level expressions (report 25 section 3.3).
- `*state` runs the host part. The reducer drops the bare roots.
- One driver request with `state` as its subject runs the roots under explicit grants.

```text
*state
| new k in { D!([abi, [4, state, [*h1, *h2], []], 0, *k]) | for (p <- k) { *p } }
```

- The handle is a request input. The reply of lookahead still holds only traces.
- `x!(state)[n] using (h1, h2)` continues the same state in lookahead (C1). Both forms start from the same slots.
- A state with no slot runs as today.
- Batch X1 gives the surface form for the process position. The owner reviews the FIPS text first.
- This closes risk 12 of report 27.

### 6.5 Step count (record 9001, OQ10)

**Rule.** A step is one COMM of the source program or one guest rewrite. A COMM that a lowering or a driver adds is administrative. It is metered, and it is not a step.

**Kernel-backed driver (installed FLTs).**

- The construct COMM and its reply are settle rules (a) and (b) of L1.
- The D COMM of a captured request and its `Nil` reply use the same two rules.
- A guest rewrite is a provider edge. It fires no sandbox COMM (SE:1396-1418, V).
- A branch with h host COMMs and j guest rewrites has trace length h + j.

**Net-backed driver (registered in-Rho guests).**

- **Today.** The sandbox holds only the prelude and the seed (SV:1165-1174, V). Each fired COMM makes one level (SE:1160-1204, V). The test `a_bounded_lookahead_truncates_and_says_so` sends `^spec-n` with bound 3 (R/rholang-runtime/tests/x7_lookahead_end_to_end.rs:443-444, V). That bound counts three COMMs of the λ network. The working tree states the gap at R/rholang-runtime/src/lookahead.rs:200-206 (V, not committed).
- **Fact 1.** Each firing arm sends one rule label on the fired ledger in the body that commits the firing (RN:28, :35, :1657, V). Descent, join, substitution and return COMMs send no label (RN:22-71, V).
- **Fact 2.** The channel `^drive` carries firing COMMs and descent COMMs (RN:22-45, V). So a channel class cannot separate them. The classifier of the live stepper marks the whole channel as silent (step.rs:83-108, V).
- **Definition.** `fired(S)` is the count of data on the ledger in state S. `resting_on_string` reads it (R/rholang-runtime/src/speculation/delivery.rs:2227, V).
- **Classification.** A COMM from S to S' is a guest rewrite when `fired(S') = fired(S) + 1`. It is administrative when `fired(S') = fired(S)`. Any other difference refuses the request.
- **Mechanism.** The server gives the request a step ledger at SV:1167-1170. Settle gets rule (c):
  1. Take the enabled COMMs in the deterministic order.
  2. Fire the first COMM with no mark on a snapshot.
  3. If the ledger did not grow, keep the new state and start again.
  4. If the ledger grew, restore the snapshot and mark the COMM as a rewrite COMM.
  5. Stop when every enabled COMM has a mark.
- The explorer then offers exactly the marked COMMs as edges. The label of such an edge holds the rule label from the ledger.
- **Mark stability.** The class of a COMM depends only on its datum and its continuation, because the body starts with a `match` on the datum (RN:22-24, V). The mark stays valid while the COMM is enabled (I).
- **Soundness.** Theorem 13 of report 27 (`confined_admin_closure_preserves_traces`) covers the eager firing. Its hypothesis holds if each administrative driver COMM has one receiver on a private name. `^drive` is one persistent receiver on a reserved private channel, and each return name is fresh (RN:101, V for the channel rule, I for confluence).
- **Termination.** Each `^drive` call descends or uses one firing with fuel (RN:82, V). So rule (c) ends between two firings.
- **Cost.** Administrative COMMs stay metered as COMMs. Only the step count changes.
- **`[0]`.** Settle runs the descent COMMs until each enabled COMM is a rewrite COMM. That state is P after administrative reduction (ruling ZERO-BOUND).
- **Limits.** The counted relation is the relation of the driver strategy (RN:73, V). A trace state shows driver frames and not a rebuilt term (I). A later sandbox with host processes beside a net needs an ownership test (I).

**Tests that show the rule.**

| Test | File | What it shows |
|---|---|---|
| `a_bound_counts_guest_rewrites_not_driver_comms` (new) | R/rholang-runtime/tests/x7_lookahead_end_to_end.rs | The subject has one Beta firing. `^spec-n` with bound 1 delivers the normal form and publishes no truncated entry. Bound 0 delivers nothing and publishes one entry. The test fails today, because one firing needs several COMMs. |
| `a_bounded_lookahead_truncates_and_says_so` (existing, :443) | same file | Bound 3 on `plus 2 3` still truncates, because the term needs six Beta firings (I). Its text changes: three steps are three rewrites. |
| `in_rho_trace_length_equals_fired_ledger_count` (new proptest) | SE tests | For each leaf of `[*]`, the trace length equals `fired(leaf)`. |
| `in_rho_settle_order_does_not_change_the_state` (new proptest) | SE tests | Rule (c) gives the same state for each firing order. |
| `drive_request_and_reply_are_not_trace_steps` (new) | SP and SE tests | A latent site with j guest rewrites adds j steps and no other step. |
| `public_lookahead_counts_one_step_for_each_guest_rewrite` (new) | N, section 9.5 | The same rule through the public route. |

### 6.6 Changes to report 27

| Report 27 text | Change | Reason |
|---|---|---|
| Section 3.3, row "Reflected value in a variable" | inert in both evaluators | OQ11 (a), FF:596-598 |
| Section 3.3, rows "Direct root in a body" and "Root in a payload, key or value" | inert, unless the root is a top-level root of a request subject | same |
| Section 5.2 pre-scan, and the OQ12 row of section 5.6 | No pre-scan. The capture of driver requests finds each activation. A root that a method or a match reaches is inert. | Risks 2 and 3 of report 27 end. |
| Section 4.1 "Construct origin" | The grant of a captured request must be a grant of the lookahead request. | same rule, new carrier |
| Section 4.1 "Rights" | A captured site whose handle lacks Reduce is inert (OQ19). | FF:596-598 |
| Section 5.5 "Guest steps" | One round for each slot admission and each guest edge (OQ20) | report 27 risk 4 |
| Section 6 "The N source does not change" | still true | section 8.2 |

## 7. Rocq plan (question 6, D9: language semantics only)

**New file:** R/formal/rocq/runtime_grammar/theories/OrdinaryGuestDriver.v (batch M0f). It imports LookaheadBoundedTraces.v, LookaheadMultiSlot.v and LookaheadLatentActivation.v.

**Section variables and hypotheses.** Each Rust fact is an explicit hypothesis.

- `host_edges`, `inject`, `admit`, `reify` and `embed` come from M0b and M0e.
- `roster : Root -> list Step + Error` is the shared step core. Hypothesis `roster_shared`: the slot edges of lookahead are exactly this roster.
- `pick : nat -> list Root -> option (nat * Step)`. Hypotheses `pick_member` and `pick_none_iff_all_empty`.
- Hypothesis `handler_is_function`: one request gives one reply.
- Hypothesis `driver_names_confined`: no host edge uses D or a continuation name. The reserved band and the fresh name discharge it.
- Hypothesis `same_host_reducer`: the host edges of both machines are equal.
- `round_cost : nat` with hypothesis `round_cost_pos`.
- For the ledger section: `fired : St -> nat`, and hypotheses `fired_step`, `admin_confluent` and `admin_terminates`.

**Theorems, in this order.**

1. `driver_round_refines_roster`: a round with a roster that is not empty is one roster edge and administrative steps.
2. `driver_halts_iff_all_rosters_empty`.
3. `pick_run_is_any_run`: refinement of section 6.3.
4. `ordinary_run_is_lookahead_path`: soundness.
5. `lookahead_path_is_ordinary_run`: completeness.
6. `driver_admin_steps_preserve_traces`: an instance of `confined_admin_closure_preserves_traces` (theorem 13 of M0e).
7. `run_of_returned_state_continues`: from `continuation_law_dynamic` (M0e) and theorems 4 and 5.
8. `bare_root_never_steps`: a root with no thread and no slot has no guest edge.
9. `pick_run_is_deterministic`: with a fixed host schedule, two runs are equal.
10. `rotation_is_fair`: an enabled root steps within s rounds.
11. `budget_bounds_guest_steps`: the bound of section 5.4 for any mix of languages.
12. `lookahead_charge_equals_ordinary_charge`: the equation of section 5.2.
13. `ledger_steps_count_rewrites`: the visible length of a run from S to S' is `fired S' - fired S`.
14. `ledger_admin_closure_preserves_traces`: an instance of theorem 13 for rule (c).

**Wiring (report 25 section 2.5).**

- Add the file to R/formal/rocq/runtime_grammar/_CoqProject near :142-144.
- Add it to `RUNTIME_GRAMMAR_SECURITY_MODULES` in R/formal/rocq/runtime_grammar/Makefile (:11, :97-99).
- Add the target `rocq-runtime-ordinary-guest-driver` to R/formal/Makefile near :118-129.
- Write the property map R/formal/rocq/runtime_grammar/property-maps/OrdinaryGuestDriver.json.
- Store receipts in R/formal/rocq/runtime_grammar/evidence/<date>-ordinary-guest-driver-r1/.
- Run `make -C formal check-capped FORMAL_CAPPED_TARGET=rocq-runtime-grammar`.
- Run `make -C formal check-capped FORMAL_CAPPED_TARGET=rocq-critical-zero-admission`.
- Both gates must show no Axiom, Parameter, Admitted or admit. `Print Assumptions` and `coqchk` must pass (plan rule 8).

## 8. Rust edits (question 7)

### 8.1 R

| File | Lines at R HEAD | Change | Batch |
|---|---|---|---|
| BD | :6-17, after :239, :392-420 | Add `LANGUAGE_FLT_DRIVE_BAND` (band 11, tag 0xFA). Add it to the header table and to the collision test. | O1 |
| R/rholang-codegen/src/lib.rs | :329 | Export the band. | O1 |
| LI | :74-80 | Add `LANGUAGE_FLT_DRIVE_URN = "rho:mettail:flt:drive"` and `LANGUAGE_FLT_DRIVE_ABI_V1 = "mettail-language-flt-drive/1"`. | O1 |
| LI | after :3273, beside :3342-3420 | Add `language_flt_drive_definition`, `FltDriveCall`, the encoder, the decoder, and the builders of the site process and the step process. Follow the construct service. | O1 |
| LI | :3175-3194 | Add the driver definition to the bundle. | O1 |
| R/rholang-runtime/src/guest_step.rs (new) | none | Shared step core: admit the roots of a v4 envelope, and return the canonical roster of one root. Move the code from IP:115-311 and :394-565. | O1 |
| IP | :394-565 | Call the shared core. Map a missing image to an empty roster. | O1 |
| RA | :3684-3696, :6103-6120 | The site replacement reports process position: only `PPar` and `PParInfix` above the site. Decide `GuardThen` (I). | O2 |
| RA | :2560, :3733 | Store the position flag with the node. | O2 |
| RA | :3018 | For a flagged result, emit the site process with the selector, the claim and count 0. | O2 |
| R/rholang-runtime/tests/support/rholang_ast_recursive_oracle.rs | :1157 | Mirror the site process in the recursive oracle. | O2 |
| LI | `language_sandbox_definitions` of L1 | Add the capture definition on the drive band. | L2 |
| SP | settle of L1 | Add the drive band to rule (a). | L2 |
| R/rholang-runtime/src/speculation/activation.rs (new in L2) | none | The activation origin is a captured request with its grants and claims. Remove the pre-scan from the L2 scope. | L2 |
| IP | `admit_activation` of L2 | Check the grants against the request grants. Apply the inert rule of OQ19. | L2, O3 |
| SP | :1569 | Add a charge of n rounds to the consumed count. | O3 |
| SE | :1192-1204, :1396-1418, :1939 | Charge one round for each slot admission and each guest edge. Change the test. | O3 |
| SS | :47-70 | Update the metering text. | O3 |
| SV, SS | SV:1167-1170, SS:416-425 | Add the step ledger to the request of a registered guest. | O5 |
| SP, SE | settle of L1, SE:1160-1204 | Add settle rule (c) and the ledger label. | O5 |
| R/rholang-runtime/src/lookahead.rs | :200-206 (working tree) | Remove the warning after O5. | O5 |

**The handler of O1.**

1. Decode the request. Fail on a wrong ABI or shape.
2. Run the blocking work on the blocking pool, as the construct service does.
3. Admit each top-level root under its grant.
4. If a grant gives an access error, apply the rule of section 3.7.
5. Select a root with the rule of section 3.3.
6. Ask the shared core for the roster of that root.
7. Build the step process or the halt process.
8. Make one produce on k.

### 8.2 N

| File | Lines | Change | Batch |
|---|---|---|---|
| NT | :197-199 | Add `mod guest_driver;`. | O4 |
| N/node/src/rust/api/repl_grpc_service/prepared_route_tests/guest_driver.rs (new) | none | The tests of section 9.5. No comments. Use the helpers at NT:305-385. | O4 |
| N/docs/node/f1r3lang-evaluation.md | section 10 | Documentation edits. | O4 |
| NF | no change | `language_runtime_definitions` at NF:304 carries the driver definition. | none |

**Base edits: none.** The base edit register gets no entry.

**Port items for G4 (I).**

- B5 ports the driver definition with the other R definitions. It uses `ContractCall { dispatcher }` and `unapply`.
- B5 writes the round price of lookahead with the ca-canary cost functions.
- B6 rewrites the cost assertions of the new N tests, as it does for NT:387-425.

## 9. Tests (question 8)

### 9.1 O1, driver service (`cargo test -p rholang-runtime --lib` in R)

- `drive_request_takes_one_canonical_step`
- `drive_request_at_normal_form_replies_nil`
- `drive_request_with_done_returns_the_normal_form`
- `drive_reply_is_one_produce_on_the_continuation_name`
- `drive_request_without_reduce_is_inert_at_a_site_and_fails_when_explicit`
- `drive_request_without_grant_fails`
- `drive_request_with_a_name_in_a_root_fails`
- `drive_undetermined_roster_fails_and_produces_nothing`
- `drive_language_without_image_is_normal_at_once`
- `drive_rotation_steps_each_enabled_root`
- `completed_thread_leaves_no_datum_and_no_continuation`
- Proptest `driver_run_equals_first_edge_path_of_the_roster`.
- Proptest `driver_step_is_a_member_of_the_lookahead_roster`.
- Proptest `drive_reply_decodes_to_a_valid_request`.

### 9.2 O2, lowering

- `process_position_flt_lowers_to_a_site_process`
- `payload_flt_stays_a_bare_root`
- `lookahead_payload_root_is_unchanged`
- `nested_body_site_inside_a_payload_lowers_to_a_site_process`
- The differential test of the production lowering against the recursive oracle.

### 9.3 L2 and O3, sandbox (`cargo test -p rholang-runtime --lib speculation::`)

- `drive_request_is_captured_as_a_slot`
- `drive_request_and_reply_are_not_trace_steps`
- `captured_request_needs_a_request_grant`
- `captured_site_without_reduce_stays_inert`
- `done_request_in_a_payload_aborts`
- `variable_reached_root_stays_inert_in_the_sandbox`
- `slot_admission_charges_one_round` and `guest_edge_charges_one_round`
- Proptest `ordinary_run_is_a_lookahead_trace`.
- Proptest `lookahead_charge_equals_ordinary_charge_on_quiescent_branches`.
- L2 tests that leave: `data_flt_evaluated_by_a_body_activates_under_grant`, `method_reached_root_aborts` and `prescan_matches_reference_evaluator`.

### 9.4 O5, in-Rho step ledger

See the table in section 6.5. The x7 tests need the features `rholang-runtime` and `lambda-runtime`.

### 9.5 O4, N public route

Command: `cargo +nightly-2026-09-03 test --locked -p node --no-default-features --features mettail-frontend --lib rust::api::repl_grpc_service::prepared_route_tests -- --nocapture --test-threads=1`

- `public_process_position_flt_runs_to_normal_form`
- `public_drive_request_returns_normal_form`: it reads the `done` datum with `public_values` (NT:373-385).
- `public_drive_request_takes_first_canonical_edge`: it uses `forkYes` and compares with the first trace of `[*]`.
- `public_returned_state_continues_with_grant`
- `public_divergent_guest_exhausts_funding_and_rolls_back`: model it on the test at NT:427. It needs a small theory with one cyclic rule inside the 4096-byte source limit (NT:305-359).
- `public_bare_root_in_process_position_stays_inert`
- `public_drive_request_without_grant_fails`
- `public_lookahead_counts_one_step_for_each_guest_rewrite`
- `public_lookahead_and_ordinary_agree_on_a_latent_site`
- `public_guest_step_fires_two_comms`: it reads the cost events of the old base. B6 rewrites it.

## 10. Documentation (question 9)

- N/docs/node/f1r3lang-evaluation.md:188-197: replace "A term has no effect when it runs as a process" with the activity rule and the site process.
- Same file, :163-225: add the continuation of section 6.4. At :99-110 add the round price. At :391-397 add the refusals of section 3.7. At :461-466 add the new tests.
- PL:9 and :45-63: add the driver, the activity rule, the capture rule and the step rule for in-Rho guests.
- R/docs/architecture/installed-flt-judgments.md near :428: relate the driver to the Reduce right.
- R/docs/architecture/rho-native-integration/10-adaptive-evaluation-model.md and its README.md: add the kernel-backed driver beside the in-Rho drivers.
- BD:6-17: add the band row. SS:47-70: update the metering text.
- Write the header of OrdinaryGuestDriver.v, with each failed proof strategy.
- FLT FIPS (under review), FF:578-598: give the owner proposed text for process position, the explicit request, the inert rule, the step unit and the cost.
- Lookahead FIPS implementation-status section (leaf 9007): add the continuation form. Do not make it a development log.
- Reports 25 and 27: add the amendments of section 6.6 after the owner answers.

## 11. Tracker map (question 10)

- **14848** (`mettail-m1-ordinary-evaluation-guest-driver`, task, parent 8990, pending, no acceptance criteria): make it the parent of M0f, O1, O2, O3 and O4. Its completion evidence is the Rocq model first, then the tests of sections 9.1 to 9.3 and 9.5.
- **8990** ("Demo blocker: integrate P[n]/P[*] lookahead with installed GSLT/FLT languages"): its rule holds. The driver calls the existing kernel roster and the authored relation.
- **14840** (latent activation) and its children:
  - 14844 (M0e): only a hypothesis text changes. "Settle and the capture compute `host_edges`."
  - 14845 (L1): no change. The drive band joins rule (a) in L2.
  - 14846 (L2): replace the pre-scan with the capture rule. Change the acceptance list as section 9.3 says. Add edges to O1 and, for its N tests, to O2.
  - 14847 (L3): no change. O2 edits RA after L3.
- **14836** (multi-slot) and **14837** (v4 grants): O1 depends on their S1 part. The driver request uses the v4 envelope and its admission. C1 adds the form of section 6.4 to its tests.
- **14838** (running fills): add the driver side of section 3.5 to F1. Add an edge to O1.
- **14839** (syntax, X1): add the surface form for running a state in process position.
- **12023** (`mettail-m1-component-9060-1`, the `[1]` path): add a property. One driver round equals the first successor of `x!(term)[1]` (I).
- **9001** (`mettail-m1-lookahead-explorer-cost`): O5 belongs here. Its criterion now needs the tests of section 6.5 and the charge tests of section 9.3.
- **9007**, **9364** and **9710**: 9007 gets the FIPS text. 9364 gets the refusal matrix of section 3.7. 9710 keeps the charge invariants.

## 12. Batches (question 11)

The table merges reports 25, 27 and 28. Bold rows are new. M0a and M0c are committed (R commit 15684259, V).

| # | Batch | After | Days | Source |
|---|---|---|---|---|
| 1 | M0a paths model | none | 3-4 | 25 |
| 2 | P1 visitor | M0a | 5-7 | 25 |
| 3 | P2 roster and N tests | P1 | 2-3 | 25 |
| 4 | M0b multi-slot model | design 23 Rocq | 3-4 | 25 |
| 4e | M0e activation model | M0b | 3-4 | 27 |
| 4f | **M0f driver model** | M0b, M0e | 3-4 | 28 |
| 5 | S1 multi-slot, v3, v4, lowering | M0b, P2, design 23 Rust | 7-10 | 25 |
| 5a | L1 sandbox services and settle | P2 | 4-6 | 27 |
| 5d | **O1 driver service and step core** | S1, M0f | 5-7 | 28 |
| 5c | L3 lowering grants, admission and routing | S1 | 2-3 | 27 |
| 5e | **O2 site lowering** | O1, L3 | 3-4 | 28 |
| 5b | L2 capture, admission and dynamic slots (1 day less, no pre-scan) | S1, L1, M0e, O1, O2 for N tests | 5-8 | 27, 28 |
| 5f | **O3 guest charge and agreement tests** | L2, O1 | 3-5 | 28 |
| 5g | **O5 step ledger for in-Rho guests** | L1 | 2-3 | 28 |
| 6 | M0c holes model | none | 2-3 | 25 |
| 7 | H1 hole record, ABI 2, host scalars | M0c, design 24 B3a | 5-7 | 25 |
| 8 | H2 foreign chain | H1 | 4-5 | 25 |
| 9 | H3 host::Proc and structural endpoints | H1, design 24 B3a and B4a | 2-3 | 25 |
| 10 | M0d running-fill model | M0b, M0c | 3-4 | 25 |
| 11 | F1 running fills (2-3 more days for the driver side) | S1, H2, M0d, L2, O1 | 10-15 | 25, 27, 28 |
| 12 | X1 surface syntax (1 more day) | OQ4, OQ5, the design 24 B2 window | 5-7 | 25, 28 |
| 13 | C1 continuation | S1, F1, L2, O3 | 3-4 | 25, 27 |
| 13a | **O4 N public tests and documents** | O2, O3, C1 | 3-4 | 28 |
| 14 | D1 docs and receipts (1 more day) | all | 5-6 | 25, 27, 28 |

**Totals.** The six new batches add 19-27 engineer-days. The changes to L2, F1, X1 and D1 add 3-4. The program becomes 92-130 engineer-days in 24 batches.

**Order:**

- M0f runs beside S1, after M0b and M0e.
- O1 waits for S1 and M0f. If S1 has not landed, S1 writes the roster for one slot in guest_step.rs.
- O2 follows O1 and L3, because both edit RA.
- L2 uses the decoder of O1. Its N tests need O2.
- O5 needs only L1. It can run beside S1.
- Critical path: M0b, S1, O1, O2, L2, F1, C1, O4, D1. That path is 44-62 engineer-days.
- R permits one builder at a time. So the R batches run in sequence.
- If the owner rejects OQ15, L2 keeps the pre-scan and the program is 93-131 engineer-days.

## 13. Risks (question 12)

1. **Raw band channels.** Lowered code holds reserved channels as raw names (RA:3723-3724, V). A program that can destructure a quoted process can learn such a name and listen on it (I). The construct band has this risk today. The drive band adds one channel, and requests hold handles.
2. **Reply injection.** A listener on D could send its own closed process on k (I). It gains no authority, and the victim pays the cost. Risk 1 is the cause.
3. **One strategy.** Edge 0 can diverge where another edge ends. Lookahead shows the other edges.
4. **Unpriced kernel work.** A round has a work bound and a COMM price. The ratio depends on the policy limits.
5. **Changed decisions.** OQ15 and OQ19 change rows of report 27 and the acceptance text of records 14844 to 14847.
6. **Changed outputs.** Guest edges are no longer free in lookahead. SE:1939 and public cost assertions change. Step counts of registered in-Rho guests change with O5.
7. **Concurrent writers.** RA and speculation/* have other writers. The move of the step core out of IP can conflict with S1.
8. **Consensus.** The installed-language table is local to a node (I). A validator cannot replay driver COMMs. The route must stay standalone.
9. **Port.** ca-canary has no `space` in `ProcessContext`, no `unapply_owned` and no matcher parameter (V). B5 must port every R definition.
10. **No visible result before F1.** A user can expect the normal form of a site somewhere. Only `done` and returned states give it.
11. **`done` in lookahead.** A payload with an explicit `done` request aborts in M1.
12. **Category by root constructor.** An explicit request with no claim uses that rule. Report 25 risk 2 did not check it (I).
13. **Trace order.** The test of the first canonical edge assumes that the reply lists traces in roster order (I).
14. **Repeated admission.** Each round checks each root again. A long run on a large term costs time that grows with the term size (I).
15. **Copy cost.** A request with many roots sends all roots in each round.
16. **Compile-time guests.** A static FLT in process position stays inert (I). The node route has no such guest (NF:317, V).
17. **Ledger assumptions.** Rule (c) assumes that nothing consumes the ledger and that administrative driver COMMs commute (I). The two proptests of section 6.5 guard both.
18. **Old base memory.** The detached driver of the old base keeps the stack flat (RD:141-153, V). The memory of a long thread is not measured (I).

## 14. Owner questions (question 13)

**OQ15. A root that a variable reaches.** This changes OQ12.
- (a) It is inert in both evaluators. Only sites and explicit requests activate. **Recommended.**
- (b) Keep the pre-scan in lookahead only. Lookahead then shows guest steps that ordinary evaluation never takes.
- (c) Add a reducer hook. It is a ca-canary base edit, and it has no handle (against OQ11).

**OQ16. The edge that one run takes.**
- (a) Edge 0 of the canonical roster, with rotation over several roots. **Recommended.**
- (b) A choice from the random state of the request. It is deterministic and harder to test.
- (c) A race in the tuple space over all successors. It needs several produces for each call and costs more. Defer to M2.

**OQ17. The normal form.**
- (a) Nothing remains. An optional `done` name receives it. **Recommended.**
- (b) Each site publishes its normal form on a name. That needs new syntax.
- (c) No `done` name. Tests can then observe only cost and failure.

**OQ18. Running a returned state.**
- (a) `*state` plus one driver request with explicit grants. X1 gives the surface form. **Recommended.**
- (b) A state holds pending driver requests. Running needs no grant, and a reply then holds handles. This breaks "The reply holds only traces".

**OQ19. A site whose handle lacks Reduce.** This changes a row of report 27 section 4.1.
- (a) The site is inert in both evaluators. An explicit request fails. This follows FF:596-598. **Recommended.**
- (b) Every such request fails. This is simpler, and it differs from the first clause of the FIPS.

**OQ20. The price of guest work in lookahead.**
- (a) One round for each slot admission and each guest edge. Kernel work stays unmetered and bounded. **Recommended.**
- (b) Free, as today. A divergent guest under `[*]` then spends no phlogiston.

**OQ21. The form of the driver.**
- (a) A kernel-backed system process on a reserved band is the M1 form of the tag-keyed driver. The owner reviews proposed FIPS text. **Recommended.**
- (b) An in-Rho net for each installed language. That needs a language definition for installed languages. It is large, and it adds a second evaluator.

**OQ22. The step count of a registered in-Rho guest.**
- (a) Classify each COMM by the fired ledger. The generated net does not change. **Recommended.**
- (b) Add a commit channel to the generated net. The generated bytes and the rho_bridge models change.
- (c) Keep the COMM count and document it. This conflicts with the criterion of record 9001.

**OQ23. Consensus scope in M1.**
- (a) The route stays standalone. The driver is deterministic and ready for replay. The cutover is M2 work. **Recommended.**
- (b) Design the consensus cutover now. It needs the language table in consensus state.

### Critical Files for Implementation

- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/rholang-runtime/src/language_install.rs
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/rholang-runtime/src/speculation/installed_provider.rs
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/rholang-runtime/src/rholang_ast.rs
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/rholang-runtime/src/speculation/search.rs
- [WORKSPACE_ROOT]/f1r3node-rust-f1r3lang/node/src/rust/api/repl_grpc_service.rs

## 15. Questions settled by earlier rulings

The orchestrator settled four questions of section 14 under rulings that the owner already made. The owner can reopen each one.

| Question | Answer | Ruling that decides it |
|---|---|---|
| OQ18 | (a) `*state` plus one driver request with explicit grants. Batch X1 gives the surface form. | Report 25 section 3.5: the handle is always a request input, and the reply holds only traces. Option (b) puts handles in replies. |
| OQ21 | (a) A kernel-backed system process on a reserved band. The owner reviews the proposed FIPS text in batch D1. | The owner's condition on records 8990 and 14848: reuse the existing engine, kernel and authored relations, and build no second evaluator. An in-Rho net for each installed language is a second evaluator. |
| OQ22 | (a) The fired ledger classifies each COMM. The generated net does not change. | Owner ruling OQ10 and the criterion of record 9001. Options (a) and (b) both meet them, and option (a) changes no generated bytes and no rho_bridge model. Option (c) does not meet the criterion. |
| OQ23 | (a) The route stays standalone in M1. The consensus cutover is M2 work. | Owner decision D1 (Casper-path leaves leave M1) and the standalone refusal of the route (NF:160-182). |