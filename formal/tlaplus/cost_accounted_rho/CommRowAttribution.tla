------------------------- MODULE CommRowAttribution -------------------------
(***************************************************************************)
(* Design C+ (DR-139; the attribution ruling of 2026-11-28, with the       *)
(* coordinator's decisions on its red-team, decision 9 of the              *)
(* coordinator's decisions on lane K3's report of 2026-11-28, and ruling 5 *)
(* of the coordinator's rulings of 2026-11-30, which narrows decision 9 to *)
(* path 1; added by the ca-canary merge of 2026-11-28, lane K3, task K3-3, *)
(* changed for decision 9 by the ca-canary merge of 2026-11-29, lane K3,   *)
(* task K3-4, and narrowed for ruling 5 by the ca-canary merge of          *)
(* 2026-11-30, lane K3, task K3-5): who pays the measures of one COMM row  *)
(* whose regions come from different sides. NativeOwnerRefusal.tla models  *)
(* the shares and the item test of the role split. This module models the  *)
(* regions of one row: their identities, the merge, the collapse, the      *)
(* guard, the mask and the sums.                                           *)
(*                                                                         *)
(* The rule, per COMM row:                                                 *)
(* - C is the set of regions of the resolved continuation seal. D is the   *)
(*   set of the data-seal regions that are not in C.                       *)
(* - Scope (stated by the ca-canary merge of 2026-12-01; the arbitration   *)
(*   of 2026-12-01 of lane T4's test 2, Q2): C is the stored receive's     *)
(*   seal. A fired body's own seal is outside the row; its work is the     *)
(*   firing's used (FiringLimit Part C).                                   *)
(* - The guard holds when some region of C has units > 0.                  *)
(* - Under the guard, each region of C pays the whole measurement (its     *)
(*   cell and the byte measures), and each region of D pays only its cell  *)
(*   (F:264, F:265). When the guard fails, every region pays the whole     *)
(*   measurement, as today (F:267).                                        *)
(* - One membrane (one owner and one origin) is one region (F:204, F:529). *)
(*                                                                         *)
(* Received code (added by the ca-canary merge of 2026-12-01, lane K5,     *)
(* part 2; F:305; the ARB3 verdict of 2026-12-01, Q4 and Q5; the RT3       *)
(* verdict of 2026-12-01, Q5 output (10)). No held reducer exists: a       *)
(* received value runs in the context of its exit, under the membrane of   *)
(* the continuation (F:305: "Data received at run time and substituted     *)
(* into a continuation runs under the continuation's membrane"). So the    *)
(* held places of the row merge into the places of the context, and        *)
(* decision 9, paths 1 to 3 and residual (g') become moot (ARB3, Q4). No   *)
(* send records a caller (ARB3, change 1 and output 7): a send that        *)
(* recorded one (the removed SendRecord::Caller arm of an owner body,      *)
(* whose region was entropy_opened_region) records none, so its region is  *)
(* the region that its context opens (opened_region), as for any other     *)
(* send of the body (RT3, Q5 output (10)). These changes are in the tree   *)
(* (the ca-canary merge of 2026-12-01, lane F305, DR-146), and the control *)
(* "CallerRecorded" models the arm that the change removed.                *)
(*                                                                         *)
(* A row has two or three region occurrences, and at least one is on side  *)
(* D. An occurrence has:                                                   *)
(* - an owner: the client of the running deployment, another wallet        *)
(*   (alice), or Unit genesis code;                                        *)
(* - the origin of its membrane: the running deployment, or an earlier     *)
(*   deployment (two earlier occurrences of one row have one earlier       *)
(*   deployment);                                                          *)
(* - an encoding: a Ground or a Name signature (the encoding also stands   *)
(*   for a declared firing limit, which identity (i) separates in the same *)
(*   way);                                                                 *)
(* - units: 0 for a Unit signature, else 1 (scope, stated by the           *)
(*   ca-canary merge of 2026-11-30 for R-17: a compound signature with two *)
(*   or more leaves is outside this module; its usage is its units times   *)
(*   its usage counted once, and the run bound counts each region once,    *)
(*   which FirstComeGate.v (once) and LocatedAuthoritySettlement.v         *)
(*   (bound_usage) model);                                                 *)
(* - a side, C or D;                                                       *)
(* - a caller, none or one (before part 2 of lane K5, only the region of   *)
(*   a datum that a fired body sends recorded a caller: the                *)
(*   SendRecord::Caller arm of reduce.rs, for a datum that carries code of *)
(*   another holder; since part 2 no occurrence records one, except under  *)
(*   the control "CallerRecorded");                                        *)
(* - the place where it was opened: the top level of its deployment        *)
(*   ("top"), an own-origin fired body ("ownBody": a body whose seal       *)
(*   recomputes under (i) with the deploy id of the run that fires it), an *)
(*   earlier-origin fired body of the running deployment's run             *)
(*   ("earlierBody": also genesis code and resolved in-deployment          *)
(*   residue), or the inline place ("inline"). (Changed by the ca-canary   *)
(*   merge of 2026-12-01, lane K5, part 2: the held places are removed.    *)
(*   They were a held reducer of path 1 of the running deployment's run    *)
(*   ("held": a held variable or method target, whose holder came from a   *)
(*   data seal or a match segment, with the origin of its held seal), and  *)
(*   an opaque held place of the running deployment's run ("opaqueHeld":   *)
(*   a held term, path 2, or a process that a system body held for its     *)
(*   caller, path 3, whose origin the code could not test.)                *)
(*   The inline place ("inline"; added by the ca-canary merge of           *)
(*   2026-11-30 for the same-signer verdict): a received value that runs   *)
(*   at the top level or in an own-origin fired body of the running        *)
(*   deployment. Before part 2 it was a held value whose holder had the    *)
(*   signature of its context, for which held_switch made no switch.       *)
(*   Since part 2 every received value runs in the context of its exit,    *)
(*   so the same-signer case is the rule (ARB3, Q4). Its occurrence has    *)
(*   the membrane of the continuation: the owner of the client and the     *)
(*   running origin (F:305). Its datum is of an earlier deployment. A      *)
(*   datum of the running deployment gives the same occurrence, so the     *)
(*   model leaves it out. A received value that an earlier-origin body     *)
(*   runs is an occurrence of that body ("earlierBody").                   *)
(*                                                                         *)
(* Identity:                                                               *)
(* - (i) origin_cost_region hashes the origin, the price, the firing limit *)
(*   and the signature encoding.                                           *)
(* - (ii), as decisions 1 and 2 narrow it: a caller-less region opened at  *)
(*   a top level, at the inline place or in an own-origin fired body takes *)
(*   identity (i), with the deploy id of the run that opens it. Every      *)
(*   other region keeps the entropy identity of its occurrence: a region   *)
(*   with a caller (decision 1; since part 2 only under the control        *)
(*   "CallerRecorded") and the regions of earlier-origin bodies and of     *)
(*   genesis code (decision 2). (Changed by the ca-canary merge of         *)
(*   2026-12-01, lane K5, part 2: decision 9 and ruling 5 are moot,        *)
(*   because no held reducer exists. Before, decision 9 gave identity (i)  *)
(*   to a held reducer of path 1 whose held seal recomputed under (i) with *)
(*   the running deploy id, a held process of an earlier origin kept the   *)
(*   entropy identity (decisions 2 and 9), and so did the opaque held      *)
(*   place, whatever its origin (ruling 5). Before decision 9, the regions *)
(*   of every held reducer kept the entropy identity.)                     *)
(* - An inline occurrence is caller-less and opened at a top level or in   *)
(*   an own-origin fired body, so rule (ii) gives it identity (i) with the *)
(*   running deploy id, and the collapse (iii) joins it with the           *)
(*   own-origin regions of the client (added by the ca-canary merge of     *)
(*   2026-11-30 for the same-signer verdict).                              *)
(* - The price and the firing limit are in the preimage of (i). So the     *)
(*   model folds them into the origin and the encoding: two regions with   *)
(*   one identity have one price and one limit.                            *)
(* - The merge (merge_canonical) joins the regions of one identity. Two    *)
(*   regions with one identity and different terms are a                   *)
(*   RegionIdentityConflict, and the COMM fails.                           *)
(* - (iii) The own-origin regions (identity (i) with the running deploy    *)
(*   id) of one owner collapse to one region, which is in C when one of    *)
(*   them is in C. Decision 5 skips Unit regions and breaks ties on the    *)
(*   lowest instance_id; no claim depends on the region that is kept.      *)
(*                                                                         *)
(* Measures. A region pays its cell (Cell = 1) and the byte measures       *)
(* (bytes, a value of ByteSizes, so bytes >= 1), times its units. The      *)
(* native total, the client part and the owner part sum the paid usage     *)
(* over the same filtered pairs: regions.rs filters occurrences and        *)
(* indexed_occurrences through one helper (decision 7). The sums are phlo  *)
(* usage, as in the exact identity of v6/meter.rs.                         *)
(* Prices (changed by the ca-canary merge of 2026-11-30 for R-21, the      *)
(* arbitration verdict of 2026-11-30, section 3). An owner region has a    *)
(* price, 0 or at least 1 (the model writes 1 for at least 1). The         *)
(* regions of the client and of genesis code have price 1, which plays no  *)
(* part. The client part is kappa (native_kappa, the caller's bound): the  *)
(* regions of the client's lane and the owner regions at price 0 (DR-135   *)
(* item 13: "Owner work at price 0 still counts against the caller's       *)
(* bound"). The owner part is the owner regions at a price of at least 1,  *)
(* each leaf counted (DR-141 item 1). The fold of G-4 (OwnerTotals.usage)  *)
(* counts every owner region. The REV row of the client holds only the     *)
(* regions of the client's lane, so an owner region at price 0 is in no    *)
(* REV row (F:265, F:524). It was: "the client part (the regions of the    *)
(* client's lane) and the owner part (the regions of other wallets) sum    *)
(* the paid usage [...]. Prices are not modeled: the sums are phlo usage". *)
(*                                                                         *)
(* Invariants (each holds after the attribution of a billed row;           *)
(* CanonicalIds holds for every row):                                      *)
(*   OneCellPerMembrane       two occurrences opened at a top level, at    *)
(*                            the inline place or in an own-origin fired   *)
(*                            body, with one owner and one origin, and,    *)
(*                            for an earlier origin, one encoding, lie in  *)
(*                            one region, so their membrane pays one cell  *)
(*                            (F:204, F:265, F:529). The inline place is   *)
(*                            in the claim, with the origin of the         *)
(*                            continuation (F:305; added by the ca-canary  *)
(*                            merge of 2026-11-30). (Changed by the        *)
(*                            ca-canary merge of 2026-12-01, lane K5, part *)
(*                            2: the claim has no held reducer, and it     *)
(*                            claims a send of a fired body whatever       *)
(*                            caller it recorded before, because no send   *)
(*                            records one now. It was: "two caller-less    *)
(*                            occurrences opened at a top level, in an     *)
(*                            own-origin fired body, or in a held reducer  *)
(*                            of path 1 whose held seal recomputes under   *)
(*                            (i) with the running deploy id [...]. The    *)
(*                            opaque held place is outside this claim      *)
(*                            (residual (g')).")                           *)
(*   MeteredIdentity          the native total is the client part plus the *)
(*                            owner part (v6/meter.rs,                     *)
(*                            check_metered_usage).                        *)
(*                            The client part is kappa and the owner part  *)
(*                            the priced owner regions, each leaf counted  *)
(*                            (R-21; added by the ca-canary merge of       *)
(*                            2026-11-30).                                 *)
(*   ClientRowExcludesOwners  the REV row of the client sums only the      *)
(*                            regions of the client's lane: an owner       *)
(*                            region at price 0 is in kappa and in no REV  *)
(*                            row (F:265, F:524; R-21, added by the        *)
(*                            ca-canary merge of 2026-11-30).              *)
(*   EachMeasurePaidOnce      under the guard, when C is one region: each  *)
(*                            region with units > 0 pays one cell, and one *)
(*                            region pays the byte measures (F:265,        *)
(*                            F:288). A compound C pays the bytes once per *)
(*                            region (D24; F:296), outside this claim.     *)
(*   BytesNeverVanish         when some region has units > 0, some region  *)
(*                            pays the byte measures (F:267).              *)
(*   ContinuationPaysItsWork  under the guard, each region of C with units *)
(*                            > 0 pays its cell and the byte measures, and *)
(*                            the side decides what a region pays, not its *)
(*                            lane: two regions of one side with units > 0 *)
(*                            pay the same measures (F:256, F:264). With   *)
(*                            EachMeasurePaidOnce, no region of D pays the *)
(*                            byte measures of the continuation.           *)
(*   MembraneIsOneOrigin      no region joins occurrences of two origins   *)
(*                            (F:204, F:529).                              *)
(*                            The origin of an inline occurrence is the    *)
(*                            origin of the continuation (F:305; added by  *)
(*                            the ca-canary merge of 2026-11-30).          *)
(*   CanonicalIds             two occurrences with one identity have equal *)
(*                            terms: the owner, the encoding and the       *)
(*                            caller, and so the price and the limit (SA2; *)
(*                            authority.rs, RegionTerms::matches).         *)
(*                                                                         *)
(* Defect selects a control (each removes one rule; the target follows the *)
(* arrow):                                                                 *)
(*   "None"               design C+.                                       *)
(*   "PerRegionCell"      no rule (ii): every region keeps the entropy     *)
(*                        identity of its occurrence, so a cell is counted *)
(*                        per occurrence (defect D2) -> OneCellPerMembrane *)
(*   "EncodingSplit"      no collapse (iii): a Name and a Ground region of *)
(*                        one own-origin membrane stay two regions ->      *)
(*                        OneCellPerMembrane                               *)
(*   "PaidUsageRouting"   the owner part sums the paid usage, but the      *)
(*                        native total and the client part sum the priced  *)
(*                        usage (the first ruling's item 3: two usages per *)
(*                        share) -> MeteredIdentity                        *)
(*   "OwnerOnly"          the mask covers only the regions of D on an      *)
(*                        owner lane: the client's lane stays unfiltered   *)
(*                        (the first ruling's design and design B; the     *)
(*                        guard stays, so that the control removes one     *)
(*                        rule) -> ContinuationPaysItsWork; it also        *)
(*                        violates EachMeasurePaidOnce, because a client   *)
(*                        region of D pays the byte measures a second time *)
(*                        (the coupling of the single-target check)        *)
(*   "EveryRegion"        no mask: every region pays the whole measurement *)
(*                        (today's rule, defect D1) -> EachMeasurePaidOnce *)
(*   "NoGuard"            the mask is set also when the guard fails ->     *)
(*                        BytesNeverVanish                                 *)
(*   "ClientLaneWide"     rule (ii) in every body of the run whose owner   *)
(*                        is None (the client's lane), with the running    *)
(*                        deploy id, as the ruling first said ->           *)
(*                        MembraneIsOneOrigin                              *)
(*   "CallerSharedId"     (retired by the ca-canary merge of 2026-12-01,   *)
(*                        lane K5, part 2: no send records a caller, so    *)
(*                        the control does not act) the region of the      *)
(*                        SendRecord::Caller arm keeps the shared identity *)
(*                        (i) (no decision 1) -> CanonicalIds              *)
(*   "HeldAlwaysOrigin"   (retired with the held places by the ca-canary   *)
(*                        merge of 2026-12-01, lane K5, part 2; the ARB3   *)
(*                        verdict of 2026-12-01, Q5) rule (ii) in every    *)
(*                        held reducer of path 1, with the running deploy  *)
(*                        id (no condition of decision 9), so an           *)
(*                        earlier-origin held process joins the running    *)
(*                        membrane -> MembraneIsOneOrigin                  *)
(*   "HeldNeverOrigin"    (retired as HeldAlwaysOrigin is) rule (ii) in no *)
(*                        held reducer of path 1 (decision 2 without       *)
(*                        decision 9: the rule of this module before       *)
(*                        2026-11-29), so a held process of the running    *)
(*                        deployment and the deployment's own code keep    *)
(*                        two regions -> OneCellPerMembrane                *)
(*   "InlineKeepsDatumOrigin"                                              *)
(*                        an inline occurrence takes identity (i) with the *)
(*                        earlier origin of its datum, not the origin of   *)
(*                        the continuation, so the held value and the own  *)
(*                        code of the running deployment keep two regions  *)
(*                        for one membrane -> OneCellPerMembrane (added by *)
(*                        the ca-canary merge of 2026-11-30 for the        *)
(*                        same-signer verdict)                             *)
(*   "PriceZeroTwice"     the owner part counts every owner region, at     *)
(*                        price 0 too, as the fold of G-4 does (today's    *)
(*                        code) -> MeteredIdentity, whenever an owner      *)
(*                        region at price 0 has units > 0 (added by the    *)
(*                        ca-canary merge of 2026-11-30 for R-21)          *)
(*   "PriceZeroToClientRow"                                                *)
(*                        the REV row of the client also sums the owner    *)
(*                        regions at price 0 (the expectation of the       *)
(*                        R-21 test before the verdict) ->                 *)
(*                        ClientRowExcludesOwners (added by the            *)
(*                        ca-canary merge of 2026-11-30 for R-21)          *)
(*   "CallerRecorded"     the removed SendRecord::Caller arm: a send of a  *)
(*                        fired body records a caller, so its region keeps *)
(*                        the entropy identity (decision 1), and a send of *)
(*                        an own-origin fired body and the own code of its *)
(*                        membrane keep two regions -> OneCellPerMembrane  *)
(*                        (added by the ca-canary merge of 2026-12-01,     *)
(*                        lane K5, part 2; the RT3 verdict of 2026-12-01,  *)
(*                        Q5 output (10))                                  *)
(*   "EncodingBlindId"    identity (i) leaves out the encoding, and with   *)
(*                        it the declared firing limit, so two regions of  *)
(*                        one membrane with different encodings share one  *)
(*                        identity and have different terms ->             *)
(*                        CanonicalIds (added by the ca-canary merge of    *)
(*                        2026-12-01, lane K5, part 2: the control of      *)
(*                        CanonicalIds after CallerSharedId)               *)
(*                                                                         *)
(* Outside the claims. The residuals of design C+ (the coordinator's       *)
(* decisions, "Red-team of C+", and, for (g'), ruling 5):                  *)
(*   (a)  the guard fails with two or more regions of D of different       *)
(*        membranes: each pays the byte measures.                          *)
(*   (b)  decision 85 counts two cells for genesis code; the Unit region   *)
(*        adds no cell.                                                    *)
(*   (c)  the client's own earlier datum is billed at the current price    *)
(*        (the prices of the client's regions are not modeled; changed by  *)
(*        the ca-canary merge of 2026-11-30 for R-21, which models the     *)
(*        prices of owner regions; it was: "prices are not modeled").      *)
(*   (d)  earlier-deployment regions of one membrane whose encodings or    *)
(*        limits differ stay two regions.                                  *)
(*   (e)  R9: restorations are not modeled.                                *)
(*   (f)  internal COMMs of undecorated fired owner bodies, and of the     *)
(*        client's earlier-origin bodies, cost two cells.                  *)
(*   (g') (moot since the ca-canary merge of 2026-12-01, lane K5, part 2:  *)
(*        no held reducer exists, so no held term and no residue-held      *)
(*        process opens a region; the ARB3 verdict of 2026-12-01, Q4) an   *)
(*        opaque held occurrence of the run (a held term, path 2, or a     *)
(*        residue-held process, path 3) that meets the run's own code      *)
(*        costs two cells for one membrane. The code cannot test (i)       *)
(*        there: a held term carries no origin, and a field for it would   *)
(*        change the stored bytes, which never change (C2-3; DR-131); a    *)
(*        residue-held process has no held seal. So the occurrence keeps   *)
(*        the entropy identity whatever its origin. It overcharges one     *)
(*        cell and never undercharges.                                     *)
(*                                                                         *)
(* The persistent rekey and compound signatures are not modeled. (Changed  *)
(* by the ca-canary merge of 2026-12-01, lane K5, part 2: the two          *)
(* consequences of the decisions that were outside the claims are gone.    *)
(* No region has a caller, so none keeps its own cell for it (decision     *)
(* 1), and no held process exists, so none keeps the entropy identity for  *)
(* an earlier origin (decisions 2 and 9): a received value that an         *)
(* earlier-origin body runs is an occurrence of that body, as in residual  *)
(* (f). Lane K3's report of 2026-11-28, that under decision 2 alone a held *)
(* process of the running deployment that meets the deployment's own code  *)
(* cost two cells for one membrane, is moot too: the value runs inline,    *)
(* and OneCellPerMembrane claims it. It was: "Two consequences of the      *)
(* decisions are outside the claims too. A region with a caller keeps its  *)
(* own cell, as today (decision 1). A held process of an earlier origin    *)
(* keeps the entropy identity (decisions 2 and 9), so two held processes   *)
(* of one earlier membrane in one row cost two cells, as the               *)
(* earlier-origin bodies of residual (f) do. [...] Decision 9 resolves     *)
(* that case for path 1, and OneCellPerMembrane claims it there. For paths *)
(* 2 and 3 the case stays as residual (g').")                              *)
(*                                                                         *)
(* Rust correspondence (rholang/src/rust/interpreter/; functions by name,  *)
(* because lane S5-R edits these files; the code of design C+, decision 9  *)
(* for path 1 included, is in the tree: the ca-canary merge of 2026-11-29, *)
(* DR-139 item 14, lane S5-R; the line numbers of the exact-identity entry *)
(* are those of the live tree at 2026-11-28 20:40 UTC). (Changed by the    *)
(* ca-canary merge of 2026-12-01, lane F305, DR-146: the changes of F:305  *)
(* for received code, the ARB3 verdict of 2026-12-01, changes 1 to 4, are  *)
(* in the tree. The entries for decision 1, decisions 2 and 9, residual    *)
(* (g'), the same signer and rule (a') name the code that the change       *)
(* removed, and the control "CallerRecorded" models the arm of decision 1. *)
(* Since the change, every send of a body takes the region that its        *)
(* context opens (reduce.rs eval_send, with opened_region of               *)
(* accounting/owner_funding.rs), and every received value runs inline, in  *)
(* the context of its exit (reduce.rs, the EVarBody and EMethodBody        *)
(* exits).):                                                               *)
(*   C, D, merge, rekey      accounting/observation_construction.rs        *)
(*                           comm_authority: authority::merge_canonical,   *)
(*                           then collapse_own_origin (the collapse        *)
(*                           (iii)), then the guard continuation_pays,     *)
(*                           then authority::rekey, then                   *)
(*                           data_only_positions (the mask positions)      *)
(*   guard units             accounting/native_phlo_rules/execution.rs     *)
(*                           signature_leaf_units (Unit adds 0)            *)
(*   mask filter             accounting/native_phlo_rules/measurements/    *)
(*                           regions.rs pays, the one helper of            *)
(*                           occurrences and indexed_occurrences;          *)
(*                           region_demands_filtered refuses a mask that   *)
(*                           is not canonical                              *)
(*   identity (i), SA2       accounting/authority.rs origin_cost_region    *)
(*                           (identity (i)), canonical_regions (the        *)
(*                           RegionIdentityConflict), RegionTerms::matches *)
(*   rule (ii)               accounting/owner_funding.rs signed_region:    *)
(*                           identity (i) when opens_origin_regions holds. *)
(*                           The root reducer of reduce.rs sets own_origin *)
(*                           (the top level), and fired_body_context sets  *)
(*                           it through seal_is_own_origin. opened_region  *)
(*                           (the implicit region), the signed binds of    *)
(*                           reduce.rs eval_receive and                    *)
(*                           eval_cost_signed_term open their regions      *)
(*                           through signed_region                         *)
(*   decision 1              reduce.rs, the SendRecord::Caller arm         *)
(*                           (entropy_opened_region)                       *)
(*   decisions 2 and 9       path 1: owner_funding.rs held_reducer,        *)
(*                           through held_switch from var_exit_holder and  *)
(*                           method_exit_holder; the holder comes from a   *)
(*                           HeldSpan of the held map, whose spans come    *)
(*                           from data_spans (H0) and from match segments  *)
(*                           (H3). A held reducer on a client lane of the  *)
(*                           running binding has no owner, so its regions  *)
(*                           are the running deployment's. Rule (ii)       *)
(*                           applies there when the held seal recomputes   *)
(*                           under (i) with the running deploy id: a flag  *)
(*                           from seal_is_own_origin travels in HeldSpan   *)
(*                           to held_reducer (decision 9)                  *)
(*   residual (g')           path 2: reduce.rs eval_cost_signed_term       *)
(*                           (held_term_holder, then held_reducer without  *)
(*                           that flag; CostSignedTerm of                  *)
(*                           models/src/main/protobuf/RhoTypes.proto       *)
(*                           carries no origin); path 3: reduce.rs         *)
(*                           held_process_reducer (residue_owner; no held  *)
(*                           seal)                                         *)
(*   same signer (inline)    accounting/owner_funding.rs held_switch: no   *)
(*                           switch when the signature of the holder       *)
(*                           equals context_signature(), so held_reducer   *)
(*                           does not run and the value runs inline (the   *)
(*                           same-signer verdict of 2026-11-30; F:305)     *)
(*   rule (a')               accounting/owner_funding.rs held_switch       *)
(*                           (R-19; the ca-canary merge of 2026-12-01): no *)
(*                           switch either for a value that is solely one  *)
(*                           signed term whose seal names a wallet         *)
(*                           (seal_names_a_wallet; a Unit seal, or a stack *)
(*                           whose signature has no element but a kind,    *)
(*                           names none), at both exits, so held_reducer   *)
(*                           does not run it. The value runs in the        *)
(*                           context of its exit, whose membrane checks    *)
(*                           its seal (F:306), and its signed region opens *)
(*                           there (eval_cost_signed_term, signed_region)  *)
(*   exact identity          check_metered_usage in casper/src/rust/v6/    *)
(*                           meter.rs. metered_run runs it in play and in  *)
(*                           replay, so the v6 meter compares the three    *)
(*                           sums. It skips a run with an exhausted        *)
(*                           firing, which is the failure FiringExhausted  *)
(*                           (fix F20). The ca-canary merge of 2026-11-28  *)
(*                           moved the check from direct_wallet_funding    *)
(*                           (producer.rs, replay.rs, settlement.rs).      *)
(*                           R21-1 (R-21; the ca-canary merge of           *)
(*                           2026-12-01) makes the owner term of the       *)
(*                           identity OwnerTotals::priced_usage            *)
(*                           (OwnerUsage): the usage of the billed owner   *)
(*                           shares at a price of at least 1, each leaf    *)
(*                           counted, which OwnerReservation sums in       *)
(*                           grant, bill_reservation and bill_firing       *)
(*                           (accounting/native_phlo_rules/execution.rs)   *)
(*                           and native_kappa takes out of kappa           *)
(*                           (ClientUsage). It was OwnerTotals::usage, the *)
(*                           owner phlo of G-4 (FoldOwnerUsage), which     *)
(*                           control PriceZeroTwice models.                *)
(*                                                                         *)
(* Tests (section 8.3 of the ruling, as the coordinator's decisions amend  *)
(* it; they are written after the code of design C+). Each item names an   *)
(* invariant, the control that the tests refute, and the tests. Decisions  *)
(* 1 and 2 are the coordinator's decisions on the red-team, decision 9 is  *)
(* the coordinator's decision on lane K3's report of 2026-11-28, ruling 5  *)
(* is the coordinator's ruling of 2026-11-30 that narrows decision 9 to    *)
(* path 1, and D85 is decision 85 of the decision records.                 *)
(*                                                                         *)
(* - OneCellPerMembrane, PerRegionCell: casper/tests/v6/region_spec.rs     *)
(*   surfaces_under_one_seal_pay_once, term 1 (:2013; comm_phlo 1 at       *)
(*   :2038); forms_spec.rs                                                 *)
(*   the_one_party_form_pays_once_for_a_redex_under_one_seal (:351; to be  *)
(*   re-measured); the rholang shape (b) of R-a (row 4085).                *)
(* - OneCellPerMembrane, EncodingSplit: term 2 of                          *)
(*   surfaces_under_one_seal_pay_once (:2016, a seal [d] and the implicit  *)
(*   region), and a new test that term 2 is one region.                    *)
(* - MeteredIdentity, PaidUsageRouting: the rholang datum-peek shape       *)
(*   asserts used 7990 = client 7985 + owner 5; under the control, used    *)
(*   would be 12070. The v6 meter compares the three sums (see the Rust    *)
(*   correspondence), but no casper test of section 8.3 asserts the used   *)
(*   usage of a run with a masked owner region.                            *)
(* - MeteredIdentity, PriceZeroTwice (R-21; added by the ca-canary merge   *)
(*   of 2026-12-01): rholang                                               *)
(*   accounting/native_phlo_rules/execution/tests.rs                       *)
(*   a_price_zero_share_counts_in_the_owner_phlo_and_not_in_the_priced_owner_usage *)
(*   (shares at price 0 through grant, bill_reservation and bill_firing,   *)
(*   beside a priced compound share of 2 units: (usage, priced_usage) is   *)
(*   (11, 6), then (15, 6), then (22, 6)); casper/tests/v6/region_spec.rs  *)
(*   a_price_zero_owner_of_a_called_continuation_stays_in_the_callers_bound *)
(*   (an owner of C at price 0) and                                        *)
(*   the_metered_identity_counts_each_leaf_of_a_priced_owner_beside_a_price_zero_owner *)
(*   (an owner of D at price 0 beside a priced compound owner). With the   *)
(*   owner term of the control, both casper runs stop at the identity      *)
(*   error.                                                                *)
(* - ClientRowExcludesOwners, PriceZeroToClientRow (R-21; added by the     *)
(*   ca-canary merge of 2026-12-01):                                       *)
(*   a_price_zero_data_owner_stays_in_the_client_part of region_spec.rs    *)
(*   expects the REV row of the client to hold the cell of the owner at    *)
(*   price 0, (comm, byte) = (2, introduced + moved); that expectation is  *)
(*   the control. Under R21-1 the run executes and the row is (1,          *)
(*   introduced + moved), so the test fails until lane S5-C re-specifies   *)
(*   it (the arbitration verdict of 2026-11-30, section 3, change 2).      *)
(*   a_price_zero_owner_of_a_called_continuation_stays_in_the_callers_bound *)
(*   asserts the row (1, introduced) and kappa (2, introduced + moved).    *)
(* - EachMeasurePaidOnce, EveryRegion: gated_executor_spec.rs              *)
(*   an_expired_grant_returns_its_funders_shares_in_play_and_replay        *)
(*   (:2027; the sponsor draws U256::ONE, not 861); the two tests of       *)
(*   section 6 of the ruling that region_spec.rs restores; the rholang     *)
(*   shapes (datum-peek: storer 35, not 28595); a new test of a join of    *)
(*   two owners with a client's send.                                      *)
(* - BytesNeverVanish, NoGuard: a new test of a Unit continuation (no      *)
(*   mask, and today's numbers).                                           *)
(* - ContinuationPaysItsWork, OwnerOnly: the new join test (the client's   *)
(*   send and the owner's datum pay the same measures); the restored       *)
(*   each_surface_of_a_comm_pays_one_cell_at_its_origin_price (Bob's       *)
(*   byte_phlo 768, his introduction only).                                *)
(* - MembraneIsOneOrigin, ClientLaneWide: a new test that a client-signed  *)
(*   contract that deployment D1 installs and D2 fires pays its own cell,  *)
(*   and D2's code pays another (decision 2); a new test that a client's   *)
(*   send that meets its resolved residue costs two cells, both the        *)
(*   client's (D85).                                                       *)
(* - CanonicalIds, CallerSharedId: a new test that a client-lane body      *)
(*   forwards foreign code to its own receive, and the COMM succeeds with  *)
(*   the cells of decision 1. (Changed by the ca-canary merge of           *)
(*   2026-12-01, lane K5, part 2, and lane F305, DR-146: control           *)
(*   CallerSharedId is retired, and the forwarded datum records no caller. *)
(*   The test is rholang accounting/native_runtime/tests/body_owner.rs     *)
(*   a_client_body_forwarding_foreign_code_to_its_own_receive_pays_one_cell *)
(*   (it was                                                               *)
(*   a_client_body_forwarding_foreign_code_to_its_own_receive_keeps_todays_cells): *)
(*   the row has the one region that OneCellPerMembrane claims (the ARB3   *)
(*   verdict of 2026-12-01, Q6, list C: "no caller region; derive the row  *)
(*   from C+"), and control CallerRecorded keeps the two regions that the  *)
(*   test asserted before the change. CanonicalIds keeps the control       *)
(*   EncodingBlindId; lane K5 names no test for it.)                       *)
(* - OneCellPerMembrane, HeldNeverOrigin:                                  *)
(*   a_received_process_of_the_running_deployment_sends_as_the_owner       *)
(*   (rholang accounting/native_runtime/checked_operations/trace/replay/   *)
(*   session/execution/tests/owner_replay/owner_pays.rs; it was            *)
(*   a_held_process_of_the_running_deployment_pays_one_cell, decision 9    *)
(*   for path 1, by lane S5-R, whose row paid 4085, and 4090 under the     *)
(*   control). Control HeldNeverOrigin is retired with the held places by  *)
(*   the ca-canary merge of 2026-12-01, lane K5, part 2. The ARB3 verdict  *)
(*   of 2026-12-01, Q6, list C, re-specifies the test: "the client's       *)
(*   process becomes the owner's surface, and the row has the owner's      *)
(*   cell". Since lane F305 (DR-146) the process sends as the owner: the   *)
(*   row has the client's receive (side C, 5 units), which pays            *)
(*   5 x (1 + 630 + 128) = 3795, and the owner's send (side D, 1 unit),    *)
(*   which pays its cell, 1, so the row pays 3796.                         *)
(* - MembraneIsOneOrigin, HeldAlwaysOrigin:                                *)
(*   a_received_process_of_an_earlier_deployment_sends_as_the_owner (the   *)
(*   same file; it was                                                     *)
(*   a_held_process_of_an_earlier_deployment_keeps_its_own_cell, decision  *)
(*   9 for path 1, whose row paid 4090, and 4085 under the control).       *)
(*   Control HeldAlwaysOrigin is retired with the held places, and the     *)
(*   ARB3 verdict re-specifies the test as it does the test above. Since   *)
(*   lane F305 the process sends as the owner, and the row pays 3796, as   *)
(*   the row above does.                                                   *)
(* - OneCellPerMembrane, InlineKeepsDatumOrigin:                           *)
(*   an_earlier_datum_of_the_same_signer_runs_inline_and_pays_one_cell     *)
(*   (the same-signer verdict of 2026-11-30; the same file): the earlier   *)
(*   datum of the client runs at the top level of the client and meets the *)
(*   own code of the client. The row has one region of identity (i) and    *)
(*   pays 4085. Its control was                                            *)
(*   a_held_process_of_an_earlier_deployment_keeps_its_own_cell, whose row *)
(*   paid 4090 with two regions. Since lane F305 that test is re-specified *)
(*   (above), so no test runs the control.                                 *)
(* - Residual (g'), outside the claims and with no control:                *)
(*   a_held_term_of_the_running_deployment_keeps_its_own_cell (ruling 5;   *)
(*   the same file). A held term of the running deployment that met the    *)
(*   deployment's own code paid 4090, one cell more than the 4085 of one   *)
(*   membrane. (Moot since the ca-canary merge of 2026-12-01, lane K5,     *)
(*   part 2. The ARB3 verdict of 2026-12-01, Q6, list C, retires the test  *)
(*   with (g') and replaces it with "a received process that an owner's    *)
(*   nested receive runs is the owner's surface". Since lane F305 the old  *)
(*   test stays as a comment in the file, and the new test is              *)
(*   a_received_process_that_an_owners_nested_receive_runs_is_the_owners_surface, *)
(*   whose row pays 3796, as the rows above do.)                           *)
(* - Premises outside the claims, each with a new test: identity (i)       *)
(*   leaves the measurements equal; the mask follows the rekeyed positions *)
(*   of two peeks of a persistent datum; a flipped mask bit fails replay   *)
(*   with Observation; a non-canonical mask is malformed;                  *)
(*   observation_bytes equals the encoded length; an owner of D with price *)
(*   0 stays in the client part (R-c). The client part is kappa, the       *)
(*   caller's bound, not the REV row of the client (stated by the          *)
(*   ca-canary merge of 2026-11-30 for R-21, the arbitration verdict of    *)
(*   2026-11-30, section 3; ClientRowExcludesOwners claims it).            *)
(***************************************************************************)
EXTENDS Integers, FiniteSets

CONSTANT
  \* @type: Str;
  Defect

\* Changed by the ca-canary merge of 2026-11-29 (DR-139; decision 9): controls "HeldAlwaysOrigin" and "HeldNeverOrigin"
\* are added. It was:
\* Defects ==
\*   {"None", "PerRegionCell", "EncodingSplit", "PaidUsageRouting", "OwnerOnly", "EveryRegion", "NoGuard",
\*    "ClientLaneWide", "CallerSharedId"}
\* Changed by the ca-canary merge of 2026-11-30 (the same-signer verdict; F:305): control "InlineKeepsDatumOrigin" is
\* added. It was:
\* Defects ==
\*   {"None", "PerRegionCell", "EncodingSplit", "PaidUsageRouting", "OwnerOnly", "EveryRegion", "NoGuard",
\*    "ClientLaneWide", "CallerSharedId", "HeldAlwaysOrigin", "HeldNeverOrigin"}
\* Changed by the ca-canary merge of 2026-11-30 (R-21, the arbitration verdict of 2026-11-30, section 3): controls
\* "PriceZeroTwice" and "PriceZeroToClientRow" are added. It was:
\* Defects ==
\*   {"None", "PerRegionCell", "EncodingSplit", "PaidUsageRouting", "OwnerOnly", "EveryRegion", "NoGuard",
\*    "ClientLaneWide", "CallerSharedId", "HeldAlwaysOrigin", "HeldNeverOrigin", "InlineKeepsDatumOrigin"}
\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2; the ARB3 verdict of 2026-12-01, Q4 and Q5; the RT3
\* verdict of 2026-12-01, Q5 output (10)): the controls "HeldAlwaysOrigin" and "HeldNeverOrigin" are retired with the
\* held places, and the control "CallerSharedId" is retired, because no send records a caller, so it does not act. The
\* controls "CallerRecorded" (the removed SendRecord::Caller arm) and "EncodingBlindId" (the control of CanonicalIds
\* now) are added. It was:
\* Defects ==
\*   {"None", "PerRegionCell", "EncodingSplit", "PaidUsageRouting", "OwnerOnly", "EveryRegion", "NoGuard",
\*    "ClientLaneWide", "CallerSharedId", "HeldAlwaysOrigin", "HeldNeverOrigin", "InlineKeepsDatumOrigin",
\*    "PriceZeroTwice", "PriceZeroToClientRow"}
Defects ==
  {"None", "PerRegionCell", "EncodingSplit", "PaidUsageRouting", "OwnerOnly", "EveryRegion", "NoGuard",
   "ClientLaneWide", "InlineKeepsDatumOrigin", "PriceZeroTwice", "PriceZeroToClientRow", "CallerRecorded",
   "EncodingBlindId"}

ASSUME Defect \in Defects

\* The client of the running deployment, another wallet, and Unit genesis code.
Owners == {"client", "alice", "genesis"}

\* The deployment of a membrane: the running deployment, or one earlier deployment.
Origins == {"run", "earlier"}

Encodings == {"Ground", "Name"}

Sides == {"C", "D"}

Callers == {"none", "one"}

\* Added by the ca-canary merge of 2026-11-30 (R-21, the arbitration verdict of 2026-11-30, section 3): the price of a
\* region, 0 or at least 1 (written 1). Only the price of an owner region plays a part: the client part (kappa) holds
\* the owner regions at price 0, and the owner part the others.
Prices == {0, 1}

\* Changed by the ca-canary merge of 2026-11-30 (DR-139; ruling 5 of the coordinator's rulings of 2026-11-30): the
\* opaque held place "opaqueHeld" of paths 2 and 3 (a held term, a residue-held process) is added, and "held" is the
\* held reducer of path 1 (a held variable or method target). It was:
\* Places == {"top", "ownBody", "earlierBody", "held"}
\* Changed by the ca-canary merge of 2026-11-30 (the same-signer verdict; F:305): the inline place "inline" is added. A
\* held value whose holder has the signature of its context runs inline (held_switch makes no switch), under the
\* membrane of the continuation. It was:
\* Places == {"top", "ownBody", "earlierBody", "held", "opaqueHeld"}
\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2; F:305; the ARB3 verdict of 2026-12-01, Q4: "The held
\* places of CommRowAttribution merge into the places of the context", and Q5): no held reducer exists, so a received
\* value runs in the context of its exit. In a context of the running deployment (its top level or an own-origin fired
\* body) its occurrence is at the inline place; in any other body it is an occurrence of that body. It was:
\* Places == {"top", "ownBody", "earlierBody", "held", "opaqueHeld", "inline"}
Places == {"top", "ownBody", "earlierBody", "inline"}

\* Changed by the ca-canary merge of 2026-11-29 (DR-139; decision 9): the held reducer is an own place under the
\* condition of OwnPlace. It was:
\* \* The places where rule (ii) gives a caller-less region the origin identity (i).
\* OwnPlaces == {"top", "ownBody"}
\* The places where rule (ii) can give a caller-less region the origin identity (i). The opaque held place is not one
\* of them (ruling 5).
\* Changed by the ca-canary merge of 2026-11-30 (the same-signer verdict; F:305): the inline place is an own place,
\* because an inline value runs at the top level or in an own-origin fired body of the running deployment. It was:
\* OwnPlaces == {"top", "ownBody", "held"}
\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2; the ARB3 verdict of 2026-12-01, Q4 and Q5): the held
\* place is removed. It was:
\* OwnPlaces == {"top", "ownBody", "held", "inline"}
OwnPlaces == {"top", "ownBody", "inline"}

\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2; the ARB3 verdict of 2026-12-01, Q4: "Decision 9,
\* paths 1 to 3 and residual (g') ... become moot, because no held reducer exists"): an own place is a place of
\* OwnPlaces. It was:
\* \* Decision 9, for path 1 only (ruling 5): a held reducer of path 1 is an own place only when its held seal recomputes
\* \* under (i) with the running deploy id, that is, when the held process has the origin of the running deployment. A
\* \* held process of an earlier origin keeps the entropy identity (decision 2), because its seal does not recompute. The
\* \* opaque held place of paths 2 and 3 is never an own place, so its regions keep the entropy identity whatever their
\* \* origin: a held term carries no origin, and a residue-held process has no held seal (residual (g')).
\* OwnPlace(o) == o.place \in OwnPlaces /\ (o.place = "held" => o.origin = "run")
OwnPlace(o) == o.place \in OwnPlaces

\* The COMM cell of a region: the Compute quantity 1 of a COMM row.
Cell == 1

\* The values of the byte measures of the row (introduction, transfer and trace): at least 1.
ByteSizes == {1, 2}

MaxOccurrences == 3

\* @type: Str;
NoField == "-"

\* A region occurrence that the code can make. Genesis code is an earlier-origin body with a Unit signature. Only the
\* region of a datum that a fired body sends records a caller. The encoding of a region with the entropy identity plays
\* no part, so the model fixes it.
\* Changed by the ca-canary merge of 2026-11-29 (DR-139; decision 9): a held region of the running deployment's origin
\* takes identity (i), so its encoding plays a part, and only the held regions of an earlier origin have the fixed
\* encoding. It was:
\*   /\ o.place \in {"earlierBody", "held"} => o.enc = "Ground"
\* Changed by the ca-canary merge of 2026-11-30 (DR-139; ruling 5): the regions of the opaque held place keep the
\* entropy identity, so they have the fixed encoding. It was:
\*   /\ (o.place = "earlierBody" \/ (o.place = "held" /\ o.origin = "earlier")) => o.enc = "Ground"
\* Added by the ca-canary merge of 2026-11-30 (R-21): the conjunct on the price. Only an owner region (of alice) has a
\* price of 0 or at least 1; the price of the other regions plays no part, so the model fixes it.
\* Added by the ca-canary merge of 2026-11-30 (the same-signer verdict; F:305): the last conjunct. An inline occurrence
\* has the membrane of the continuation: the owner of the client and the running origin.
\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2; the ARB3 verdict of 2026-12-01, Q4 and Q5, and output
\* 7: "datums and residues carry no caller"; the RT3 verdict of 2026-12-01, Q5 output (10)): the held places are
\* removed, so only the regions of earlier-origin bodies have the fixed encoding. No send records a caller: a send that
\* recorded one (the SendRecord::Caller arm, with entropy_opened_region) records none, so its region is the region that
\* its context opens (opened_region), as for any other send of that place. Only control "CallerRecorded" (the removed
\* arm) records a caller. The lines were:
\*   /\ (o.place \in {"earlierBody", "opaqueHeld"} \/ (o.place = "held" /\ o.origin = "earlier")) => o.enc = "Ground"
\*   /\ o.caller = "one" => o.side = "D" /\ o.place \in {"ownBody", "earlierBody"}
ValidOccurrence(o) ==
  /\ (o.units = 0) <=> (o.owner = "genesis")
  /\ o.owner = "genesis" =>
       /\ o.origin = "earlier"
       /\ o.place = "earlierBody"
       /\ o.enc = "Ground"
       /\ o.caller = "none"
  /\ o.owner = "alice" => o.origin = "earlier"
  /\ o.place = "earlierBody" => o.origin = "earlier"
  /\ o.place = "earlierBody" => o.enc = "Ground"
  /\ o.caller = "one" => Defect = "CallerRecorded" /\ o.side = "D" /\ o.place \in {"ownBody", "earlierBody"}
  /\ o.owner # "alice" => o.price = 1
  /\ o.place = "inline" => o.owner = "client" /\ o.origin = "run"

\* Changed by the ca-canary merge of 2026-11-30 (R-21): an occurrence has a price. It was:
\* Occurrences ==
\*   {o \in [owner : Owners, origin : Origins, enc : Encodings, units : {0, 1}, side : Sides, caller : Callers,
\*           place : Places] : ValidOccurrence(o)}
Occurrences ==
  {o \in [owner : Owners, origin : Origins, enc : Encodings, units : {0, 1}, side : Sides, caller : Callers,
          place : Places, price : Prices] : ValidOccurrence(o)}

VARIABLES
  \* The region occurrences of the COMM row.
  row,
  \* The byte measures of the row.
  bytes,
  \* "open" before the attribution, "attributed" after it.
  phase,
  \* The attribution of the row (comm_authority, the mask and the sums).
  bill

vars == <<row, bytes, phase, bill>>

-----------------------------------------------------------------------------
(* Identity, merge and collapse.                                           *)

\* Changed by the ca-canary merge of 2026-11-29 (DR-139; decision 9): OwnPlace(o) replaces o.place \in OwnPlaces, and
\* controls "HeldAlwaysOrigin" and "HeldNeverOrigin" are added. It was:
\* \* Rule (ii), as decisions 1 and 2 narrow it: a caller-less region that its deployment opens at its top level or in
\* \* an own-origin fired body takes identity (i). Control "PerRegionCell" has no rule (ii). Control "CallerSharedId"
\* \* gives identity (i) to a region with a caller too. Control "ClientLaneWide" gives it to every caller-less region of
\* \* the client's lane.
\* TakesOriginId(o) ==
\*   CASE Defect = "PerRegionCell" -> FALSE
\*     [] Defect = "CallerSharedId" -> o.owner # "genesis" /\ o.place \in OwnPlaces
\*     [] Defect = "ClientLaneWide" ->
\*          /\ o.owner # "genesis"
\*          /\ o.caller = "none"
\*          /\ (o.place \in OwnPlaces \/ o.owner = "client")
\*     [] OTHER -> o.owner # "genesis" /\ o.caller = "none" /\ o.place \in OwnPlaces
\* Rule (ii), as decisions 1, 2 and 9 narrow it, with decision 9 for path 1 only (ruling 5): a caller-less region that
\* its deployment opens at its top level, in an own-origin fired body, or in a held reducer of path 1 whose held seal
\* recomputes under (i) with the running deploy id takes identity (i). A region of the opaque held place never takes it.
\* Control "PerRegionCell" has no rule (ii). Control "CallerSharedId" gives identity (i) to a region with a caller too.
\* Control "ClientLaneWide" gives it to every caller-less region of the client's lane. Control "HeldAlwaysOrigin" gives
\* it to every caller-less region of a held reducer of path 1, and control "HeldNeverOrigin" to none.
\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2; the ARB3 verdict of 2026-12-01, Q4 and Q5; the RT3
\* verdict of 2026-12-01, Q5 output (10)): the arms of the retired controls "CallerSharedId", "HeldAlwaysOrigin" and
\* "HeldNeverOrigin" are removed. No send records a caller, so the caller conjunct of rule (ii) (decision 1) acts only
\* under control "CallerRecorded". The arms were:
\*     [] Defect = "CallerSharedId" -> o.owner # "genesis" /\ OwnPlace(o)
\*     [] Defect = "HeldAlwaysOrigin" ->
\*          /\ o.owner # "genesis"
\*          /\ o.caller = "none"
\*          /\ (OwnPlace(o) \/ o.place = "held")
\*     [] Defect = "HeldNeverOrigin" ->
\*          /\ o.owner # "genesis"
\*          /\ o.caller = "none"
\*          /\ OwnPlace(o)
\*          /\ o.place # "held"
TakesOriginId(o) ==
  CASE Defect = "PerRegionCell" -> FALSE
    [] Defect = "ClientLaneWide" ->
         /\ o.owner # "genesis"
         /\ o.caller = "none"
         /\ (OwnPlace(o) \/ o.owner = "client")
    [] OTHER -> o.owner # "genesis" /\ o.caller = "none" /\ OwnPlace(o)

\* Changed by the ca-canary merge of 2026-11-29 (DR-139; decision 9): control "HeldAlwaysOrigin" takes the running
\* deploy id in every held reducer. It was:
\* \* The deploy id in identity (i): the deployment whose run opened the region. Control "ClientLaneWide" takes the
\* \* running deploy id in the bodies of the running deployment's run.
\* IdOrigin(o) == IF Defect = "ClientLaneWide" /\ o.place \in {"earlierBody", "held"} THEN "run" ELSE o.origin
\* Changed by the ca-canary merge of 2026-11-30 (DR-139; ruling 5): control "ClientLaneWide" takes the running deploy
\* id in the opaque held place too, because the held reducers that it covered before the split include paths 2 and 3.
\* It was:
\* \* The deploy id in identity (i): the deployment whose run opened the region. Control "ClientLaneWide" takes the
\* \* running deploy id in the bodies of the running deployment's run, and control "HeldAlwaysOrigin" in its held
\* \* reducers.
\* IdOrigin(o) ==
\*   IF \/ Defect = "ClientLaneWide" /\ o.place \in {"earlierBody", "held"}
\*      \/ Defect = "HeldAlwaysOrigin" /\ o.place = "held"
\*   THEN "run"
\*   ELSE o.origin
\* The deploy id in identity (i): the deployment whose run opened the region. Control "ClientLaneWide" takes the
\* running deploy id in the bodies of the running deployment's run (held reducers of every path included), and control
\* "HeldAlwaysOrigin" in its held reducers of path 1.
\* Changed by the ca-canary merge of 2026-11-30 (the same-signer verdict; F:305): control "InlineKeepsDatumOrigin"
\* takes the earlier origin of the datum of an inline occurrence. It was:
\* IdOrigin(o) ==
\*   IF \/ Defect = "ClientLaneWide" /\ o.place \in {"earlierBody", "held", "opaqueHeld"}
\*      \/ Defect = "HeldAlwaysOrigin" /\ o.place = "held"
\*   THEN "run"
\*   ELSE o.origin
\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2; the ARB3 verdict of 2026-12-01, Q4 and Q5): the held
\* places are removed, so control "ClientLaneWide" takes the running deploy id in the earlier-origin bodies of the run,
\* and the arm of the retired control "HeldAlwaysOrigin" is removed. It was:
\* IdOrigin(o) ==
\*   IF \/ Defect = "ClientLaneWide" /\ o.place \in {"earlierBody", "held", "opaqueHeld"}
\*      \/ Defect = "HeldAlwaysOrigin" /\ o.place = "held"
\*   THEN "run"
\*   ELSE IF Defect = "InlineKeepsDatumOrigin" /\ o.place = "inline"
\*        THEN "earlier"
\*        ELSE o.origin
IdOrigin(o) ==
  IF Defect = "ClientLaneWide" /\ o.place = "earlierBody"
  THEN "run"
  ELSE IF Defect = "InlineKeepsDatumOrigin" /\ o.place = "inline"
       THEN "earlier"
       ELSE o.origin

\* The identity of occurrence i: identity (i), or the entropy identity of the occurrence.
\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2): control "EncodingBlindId" leaves the encoding out of
\* identity (i), and with it the declared firing limit that the encoding stands for (origin_cost_region hashes both,
\* authority.rs), so two regions of one membrane with different encodings share one identity. It was:
\*   THEN [kind |-> "origin", owner |-> row[i].owner, origin |-> IdOrigin(row[i]), enc |-> row[i].enc, occ |-> 0]
Id(i) ==
  IF TakesOriginId(row[i])
  THEN [kind |-> "origin", owner |-> row[i].owner, origin |-> IdOrigin(row[i]),
        enc |-> IF Defect = "EncodingBlindId" THEN NoField ELSE row[i].enc, occ |-> 0]
  ELSE [kind |-> "entropy", owner |-> row[i].owner, origin |-> NoField, enc |-> NoField, occ |-> i]

\* The terms that RegionTerms::matches compares. The price and the firing limit are in the preimage of identity (i),
\* so the origin and the encoding of the identity fix them.
Terms(i) == [owner |-> row[i].owner, enc |-> row[i].enc, caller |-> row[i].caller]

\* canonical_regions: two regions with one identity and different terms are a RegionIdentityConflict.
Conflict == \E i, j \in DOMAIN row : Id(i) = Id(j) /\ Terms(i) # Terms(j)

\* Rule (iii): a region is own-origin when its identity recomputes under (i) with the running deploy id. Unit
\* regions never take identity (i), so the collapse skips them (decision 5).
OwnOrigin(i) == Id(i).kind = "origin" /\ Id(i).origin = "run"

\* The region of occurrence i after the merge by identity and the collapse (iii). Control "EncodingSplit" has no
\* collapse.
FinalKey(i) ==
  IF OwnOrigin(i) /\ Defect # "EncodingSplit"
  THEN [kind |-> "own", owner |-> row[i].owner, origin |-> "run", enc |-> NoField, occ |-> 0]
  ELSE Id(i)

Finals == {FinalKey(i) : i \in DOMAIN row}

Members(f) == {i \in DOMAIN row : FinalKey(i) = f}

\* A region is in C when one of its occurrences is in C: D is the set of the data-seal regions that are not in C.
SideOf(f) == IF \E i \in Members(f) : row[i].side = "C" THEN "C" ELSE "D"

UnitsOf(f) == IF f.owner = "genesis" THEN 0 ELSE 1

\* The lane of a region: the client's lane, the lane of another owner, or none for a Unit region.
LaneOf(f) ==
  CASE f.owner = "client" -> "client"
    [] f.owner = "genesis" -> "none"
    [] OTHER -> "owner"

\* Added by the ca-canary merge of 2026-11-30 (R-21): the price of a region. Its occurrences have one owner and one
\* origin, so Init gives them one price (the price is in the preimage of identity (i)).
PriceOf(f) == row[CHOOSE i \in Members(f) : TRUE].price

-----------------------------------------------------------------------------
(* Guard, mask and measures.                                               *)

Guard == \E f \in Finals : SideOf(f) = "C" /\ UnitsOf(f) > 0

\* The mask: a region of D pays only its cell. Control "EveryRegion" sets no mask. Control "NoGuard" sets it also when
\* the guard fails. Control "OwnerOnly" sets it only on the owner lanes.
Masked(f) ==
  CASE Defect = "EveryRegion" -> FALSE
    [] Defect = "NoGuard" -> SideOf(f) = "D"
    [] Defect = "OwnerOnly" -> Guard /\ SideOf(f) = "D" /\ LaneOf(f) = "owner"
    [] OTHER -> Guard /\ SideOf(f) = "D"

PaysCell(f) == UnitsOf(f) > 0

PaysBytes(f) == UnitsOf(f) > 0 /\ ~Masked(f)

\* The usage of region f over the filtered pairs (the paid usage), and over every pair (the priced usage).
PaidUsage(f) == (IF PaysCell(f) THEN Cell ELSE 0) + (IF PaysBytes(f) THEN bytes ELSE 0)

PricedUsage(f) == IF UnitsOf(f) > 0 THEN Cell + bytes ELSE 0

RECURSIVE SumPaid(_)
SumPaid(S) == IF S = {} THEN 0 ELSE LET f == CHOOSE x \in S : TRUE IN PaidUsage(f) + SumPaid(S \ {f})

RECURSIVE SumPriced(_)
SumPriced(S) == IF S = {} THEN 0 ELSE LET f == CHOOSE x \in S : TRUE IN PricedUsage(f) + SumPriced(S \ {f})

ClientRegions == {f \in Finals : LaneOf(f) = "client"}

OwnerRegions == {f \in Finals : LaneOf(f) = "owner"}

\* Added by the ca-canary merge of 2026-11-30 (R-21, the arbitration verdict of 2026-11-30, section 3): the owner
\* regions at price 0 and at a price of at least 1, and the regions of kappa (native_kappa): the client's regions and
\* the owner regions at price 0 (DR-135 item 13).
ZeroPriceOwnerRegions == {f \in OwnerRegions : PriceOf(f) = 0}

PricedOwnerRegions == {f \in OwnerRegions : PriceOf(f) > 0}

KappaRegions == ClientRegions \cup ZeroPriceOwnerRegions

\* Added by the ca-canary merge of 2026-11-30 (R-21): the owner usage of the fold of G-4 (OwnerTotals.usage), which
\* counts every owner region.
FoldOwnerUsage == SumPaid(OwnerRegions)

\* Control "PaidUsageRouting" sums the priced usage for the native total and the client part.
NativeUsage == IF Defect = "PaidUsageRouting" THEN SumPriced(Finals) ELSE SumPaid(Finals)

\* Changed by the ca-canary merge of 2026-11-30 (R-21): the client part is kappa: the client's regions and the owner
\* regions at price 0. It was:
\* ClientUsage == IF Defect = "PaidUsageRouting" THEN SumPriced(ClientRegions) ELSE SumPaid(ClientRegions)
ClientUsage == IF Defect = "PaidUsageRouting" THEN SumPriced(KappaRegions) ELSE SumPaid(KappaRegions)

\* Changed by the ca-canary merge of 2026-11-30 (R-21): the owner part is the owner regions at a price of at least 1,
\* each leaf counted (DR-141 item 1). Control "PriceZeroTwice" counts every owner region, as the fold of G-4 does. It
\* was:
\* OwnerUsage == SumPaid(OwnerRegions)
OwnerUsage == IF Defect = "PriceZeroTwice" THEN FoldOwnerUsage ELSE SumPaid(PricedOwnerRegions)

\* Added by the ca-canary merge of 2026-11-30 (R-21): the REV row of the client (by_wallet): the regions of the
\* client's lane. Control "PriceZeroToClientRow" adds the owner regions at price 0 (the expectation of the R-21 test
\* before the verdict).
ClientRow == IF Defect = "PriceZeroToClientRow" THEN SumPaid(KappaRegions) ELSE SumPaid(ClientRegions)

\* Changed by the ca-canary merge of 2026-11-30 (R-21): a final region also records its price and its paid usage, and
\* the attribution records the fold of G-4 and the REV row of the client. It was:
\* Attribution ==
\*   [status |-> IF Conflict THEN "failed" ELSE "billed",
\*    id |-> [i \in DOMAIN row |-> Id(i)],
\*    region |-> [i \in DOMAIN row |-> FinalKey(i)],
\*    guard |-> Guard,
\*    finals |-> {[key |-> f, side |-> SideOf(f), lane |-> LaneOf(f), units |-> UnitsOf(f), members |-> Members(f),
\*                 cell |-> PaysCell(f), bytes |-> PaysBytes(f)] : f \in Finals},
\*    native |-> NativeUsage,
\*    client |-> ClientUsage,
\*    owner |-> OwnerUsage]
Attribution ==
  [status |-> IF Conflict THEN "failed" ELSE "billed",
   id |-> [i \in DOMAIN row |-> Id(i)],
   region |-> [i \in DOMAIN row |-> FinalKey(i)],
   guard |-> Guard,
   finals |-> {[key |-> f, side |-> SideOf(f), lane |-> LaneOf(f), units |-> UnitsOf(f), members |-> Members(f),
                cell |-> PaysCell(f), bytes |-> PaysBytes(f), price |-> PriceOf(f), paid |-> PaidUsage(f)]
                 : f \in Finals},
   native |-> NativeUsage,
   client |-> ClientUsage,
   owner |-> OwnerUsage,
   fold |-> FoldOwnerUsage,
   clientRow |-> ClientRow]

-----------------------------------------------------------------------------
(* Specification.                                                          *)

\* Changed by the ca-canary merge of 2026-11-30 (R-21): the occurrences of one owner and one origin have one price,
\* because one deployment records one price for its regions. It was:
\* Init ==
\*   /\ \E n \in 2..MaxOccurrences : row \in [1..n -> Occurrences]
\*   /\ \E i \in DOMAIN row : row[i].side = "D"
Init ==
  /\ \E n \in 2..MaxOccurrences : row \in [1..n -> Occurrences]
  /\ \E i \in DOMAIN row : row[i].side = "D"
  /\ \A i, j \in DOMAIN row :
       (row[i].owner = row[j].owner /\ row[i].origin = row[j].origin) => row[i].price = row[j].price
  /\ bytes \in ByteSizes
  /\ phase = "open"
  /\ bill = [status |-> "none"]

\* comm_authority attributes the row: the identities, the merge, the collapse, the guard, the mask and the sums.
Attribute ==
  /\ phase = "open"
  /\ phase' = "attributed"
  /\ bill' = Attribution
  /\ UNCHANGED <<row, bytes>>

Next == Attribute

Spec == Init /\ [][Next]_vars

-----------------------------------------------------------------------------
(* Invariants.                                                             *)

TypeOK ==
  /\ DOMAIN row \in {1..n : n \in 2..MaxOccurrences}
  /\ \A i \in DOMAIN row : row[i] \in Occurrences
  /\ bytes \in ByteSizes
  /\ phase \in {"open", "attributed"}
  /\ phase = "attributed" => bill.status \in {"billed", "failed"}

Billed == phase = "attributed" /\ bill.status = "billed"

\* Changed by the ca-canary merge of 2026-11-29 (DR-139; decision 9): OwnPlace replaces the test of OwnPlaces, so the
\* claim covers a held reducer whose held seal recomputes under (i) with the running deploy id. It was:
\* \* Two occurrences that design C+ puts under one region: caller-less, opened at a top level or in an own-origin fired
\* \* body, with one owner and one origin, and, for an earlier origin, one encoding (residual (d) excludes the others).
\* Claimed(i, j) ==
\*   /\ row[i].caller = "none"
\*   /\ row[j].caller = "none"
\*   /\ row[i].place \in OwnPlaces
\*   /\ row[j].place \in OwnPlaces
\*   /\ row[i].owner = row[j].owner
\*   /\ row[i].owner # "genesis"
\*   /\ row[i].origin = row[j].origin
\*   /\ (row[i].origin = "run" \/ row[i].enc = row[j].enc)
\* Two occurrences that design C+ puts under one region: caller-less, opened at a top level, in an own-origin fired
\* body, or in a held reducer of path 1 whose held seal recomputes under (i) with the running deploy id, with one owner
\* and one origin, and, for an earlier origin, one encoding (residual (d) excludes the others, and residual (g') the
\* opaque held place).
\* Added by the ca-canary merge of 2026-11-30 (the same-signer verdict; F:305): OwnPlace covers the inline place, so the
\* claim covers an inline value, with the origin of the continuation.
\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2; the ARB3 verdict of 2026-12-01, Q4 and Q5; the RT3
\* verdict of 2026-12-01, Q5 output (10)): no send records a caller, so the claim covers every occurrence at an own
\* place, a send that recorded a caller before included: it lies in the region of its membrane. Control "CallerRecorded"
\* (the removed SendRecord::Caller arm, which kept the entropy identity) violates OneCellPerMembrane with it. The held
\* reducer of path 1 is gone with the held places. The conjuncts were:
\*   /\ row[i].caller = "none"
\*   /\ row[j].caller = "none"
Claimed(i, j) ==
  /\ OwnPlace(row[i])
  /\ OwnPlace(row[j])
  /\ row[i].owner = row[j].owner
  /\ row[i].owner # "genesis"
  /\ row[i].origin = row[j].origin
  /\ (row[i].origin = "run" \/ row[i].enc = row[j].enc)

\* The claimed occurrences of one membrane lie in one region, and a region pays one cell (F:204, F:265, F:529).
\* Controls "PerRegionCell", "EncodingSplit" and "HeldNeverOrigin" violate it.
\* Added by the ca-canary merge of 2026-11-30 (the same-signer verdict; F:305): control "InlineKeepsDatumOrigin"
\* violates it too.
\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2; the ARB3 verdict of 2026-12-01, Q5; the RT3 verdict of
\* 2026-12-01, Q5 output (10)): control "HeldNeverOrigin" is retired with the held places, and control "CallerRecorded"
\* violates it: a send of an own-origin fired body that records a caller keeps the entropy identity, so it and the own
\* code of its membrane keep two regions.
OneCellPerMembrane ==
  Billed => \A i, j \in DOMAIN row : Claimed(i, j) => bill.region[i] = bill.region[j]

\* The native total is the client part plus the owner part (v6/meter.rs, check_metered_usage). Control
\* "PaidUsageRouting" violates it.
\* Added by the ca-canary merge of 2026-11-30 (R-21): the client part is kappa and the owner part the owner regions at a
\* price of at least 1, each leaf counted. Control "PriceZeroTwice" violates it too, whenever an owner region at price 0
\* has units > 0.
MeteredIdentity == Billed => bill.native = bill.client + bill.owner

\* Added by the ca-canary merge of 2026-11-30 (R-21): the paid usage of a set of final-region records.
RECURSIVE SumRecordsPaid(_)
SumRecordsPaid(S) == IF S = {} THEN 0 ELSE LET g == CHOOSE x \in S : TRUE IN g.paid + SumRecordsPaid(S \ {g})

\* Added by the ca-canary merge of 2026-11-30 (R-21, the arbitration verdict of 2026-11-30, section 3): the REV row of
\* the client sums only the regions of the client's lane. An owner region at price 0 is in kappa, the caller's bound,
\* and in no REV row (F:265, F:524; "Who pays does not change", DR-135 item 13). Control "PriceZeroToClientRow"
\* violates it.
ClientRowExcludesOwners ==
  Billed => bill.clientRow = SumRecordsPaid({g \in bill.finals : g.lane = "client"})

\* Under the guard, when C is one region: each region with units > 0 pays one cell, and one region pays the byte
\* measures (F:265, F:288). Control "EveryRegion" violates it.
EachMeasurePaidOnce ==
  (Billed /\ bill.guard /\ Cardinality({f \in bill.finals : f.side = "C"}) = 1) =>
    /\ \A f \in bill.finals : f.units > 0 => f.cell
    /\ Cardinality({f \in bill.finals : f.bytes}) = 1

\* When some region has units > 0, some region pays the byte measures (F:267). Control "NoGuard" violates it.
BytesNeverVanish ==
  (Billed /\ \E f \in bill.finals : f.units > 0) => \E f \in bill.finals : f.bytes

\* Under the guard, each region of C with units > 0 pays its cell and the byte measures, and the side decides what a
\* region pays, not its lane (F:256, F:264). Control "OwnerOnly" violates it.
ContinuationPaysItsWork ==
  (Billed /\ bill.guard) =>
    /\ \A f \in bill.finals : (f.side = "C" /\ f.units > 0) => (f.cell /\ f.bytes)
    /\ \A f, g \in bill.finals :
         (f.side = g.side /\ f.units > 0 /\ g.units > 0) => (f.cell = g.cell /\ f.bytes = g.bytes)

\* No region joins occurrences of two origins (F:204, F:529). Controls "ClientLaneWide" and "HeldAlwaysOrigin" violate
\* it.
\* Added by the ca-canary merge of 2026-11-30 (the same-signer verdict; F:305): the origin of an inline occurrence is
\* the origin of the continuation, so an inline value joins the region of the own code of the running deployment.
\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2; the ARB3 verdict of 2026-12-01, Q5): control
\* "HeldAlwaysOrigin" is retired with the held places; control "ClientLaneWide" violates it.
MembraneIsOneOrigin ==
  Billed => \A i, j \in DOMAIN row : bill.region[i] = bill.region[j] => row[i].origin = row[j].origin

\* Two occurrences with one identity have equal terms (SA2). Control "CallerSharedId" violates it.
\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2; the RT3 verdict of 2026-12-01, Q5 output (10)): no
\* send records a caller, so control "CallerSharedId" does not act and is retired. Control "EncodingBlindId" violates
\* it: identity (i) without the encoding gives one identity to two regions of one membrane with different encodings,
\* and so different firing limits (a RegionIdentityConflict).
CanonicalIds ==
  phase = "attributed" => \A i, j \in DOMAIN row : bill.id[i] = bill.id[j] => Terms(i) = Terms(j)

=============================================================================
