----------------------------- MODULE HeldProvenance -----------------------------
(***************************************************************************)
(* G3 step S3b (DR-135), Rule H: a held process runs for the sender of     *)
(* its value (design g3-s3b-rule-h.md, section 13.2, parts H0 to H7).      *)
(* (Withdrawn by the ca-canary merge of 2026-12-01, lane K5, parts 1 and   *)
(* 2: see Received data and Bodies without a seal record. Rule H stays in  *)
(* the model as the negative controls "ruleH", "heldTerm", "systemCaller"  *)
(* and "resendCaller".)                                                    *)
(*                                                                         *)
(* A value that a COMM binds keeps the provenance of the datum that        *)
(* brought it (P1 rem:signed-subst: "There is no unwrapping"). When a body *)
(* runs that value as a process, the holder of the value pays, at the      *)
(* holder's own price. A literal of a body is the code of the body's       *)
(* context and never takes a holder.                                       *)
(*                                                                         *)
(* Received data (changed by the ca-canary merge of 2026-12-01, lane K5,   *)
(* part 1; F:305, F:256, F:264, F:524; the ARB3 verdict of 2026-12-01,     *)
(* Q1 and Q5; amended for RT3, Q7). F:305: "Data received at run time and  *)
(* substituted into a continuation runs under the continuation's           *)
(* membrane." So an owner body (context (a)) runs a received value in its  *)
(* own context: there is no held switch at either exit or in a match (H1,  *)
(* H3 and H4), and the owner pays at its region price. A nested receive    *)
(* that an owner body stores keeps the bare value, with no held term (H2), *)
(* and a later firing (context (e)) runs the value under the stored seal,  *)
(* which is the owner's (F:256, F:264). The expected payer of a run is the *)
(* payer of the running context (ExpectedPayer). The control "ruleH"       *)
(* restores the held switch of Rule H with its condition in the code       *)
(* before the change of lane F305, and the control "heldTerm" restores the *)
(* held term of H2 (in every body since part 2). The controls              *)
(* "checkAgainstWriter", "senderPrice", "sealAtSenderPrice" and            *)
(* "literalForSender" (part 2) mutate the new rule. Context (b), a client  *)
(* lane, has no body in this model.                                        *)
(*                                                                         *)
(* Bodies without a seal record (added by the ca-canary merge of           *)
(* 2026-12-01, lane K5, part 2; F:288, F:267, F:308, F:530 (D81); the      *)
(* ARB3 verdict of 2026-12-01, Q1 (c) and (d), Q3 changes 1, 2 and 4, Q4   *)
(* and Q5; the RT3 verdict of 2026-12-01, Q1 (3), Q4 and Q5; the           *)
(* coordinator's message of 2026-12-01). Contexts (c), a system body, and  *)
(* (d), residue mode, leave Rule H too. A system body is genesis code      *)
(* with no seal record, so it has no caller (H6 goes) and no authority     *)
(* (F:308: "Code without a seal record has no authority."): a seal         *)
(* component that names the wallet of a party is refused there, a bare     *)
(* stack (a stack outside every seal, `slot :: (N)`) has no payer and is   *)
(* refused, and a refused run charges no one. A seal that names an         *)
(* unforgeable name still passes (F:308: "the proof-of-stake contract      *)
(* acts through unforgeable names and handles it alone holds"). The work   *)
(* of a system body is charged to the deployment whose run fired it, at    *)
(* that deployment's price (F:267: "When a later deployment fires it, its  *)
(* surface and work are charged to that deployment's deployer"; D81: "A    *)
(* surface with no seal record is charged to the client whose run fired    *)
(* it."): each run of a value that draws on no wallet, and the stored      *)
(* bytes of each item that the body leaves. A value that a system body     *)
(* runs as a process (a held process) stays in residue mode (change 2),    *)
(* so it runs in the body context, and the receive that it leaves is a     *)
(* residue item (R, not P) that records no caller. A later firing of a     *)
(* residue item is again a system body, so its work is the later firer's,  *)
(* and the trap of RT3 (Q1 (3)), where D leaves code in a residue item     *)
(* that draws on the wallet of a later firer, is refused. No body records  *)
(* a caller on a datum that it sends (H5 goes), and no residue item        *)
(* records a caller. Stored bytes are metered already (F:288: "Whatever a  *)
(* run leaves in the tuplespace pays its storage as compute."): the model  *)
(* records who pays them, and adds no charge. (Corrected by the ca-canary  *)
(* merge of 2026-12-01, lane K5, part 3: this paragraph and the records    *)
(* of stored bytes of part 2, in Bytes, StoreNested and Resend, cited      *)
(* F:265, the rule of COMM cells.)                                         *)
(*                                                                         *)
(* The world. The parties W, C and D each own a contract body (an owner    *)
(* body) and can send data. One system body has no seal record and no      *)
(* caller. (Changed by the ca-canary merge of 2026-12-01, lane K5, part 2: *)
(* the stored system continuation that recorded the caller C, a residue    *)
(* of an earlier system run, is retired, because no residue item records   *)
(* a caller.) The initial data are a code datum of C, a code datum of D,   *)
(* a code-free datum of W, and a datum that an earlier forward of W left   *)
(* with mixed code of C and D (before part 2 it recorded the Unit sentinel *)
(* of H5; now it records no caller).                                       *)
(*                                                                         *)
(* A value is [author, code, traced]. The author is the party whose code   *)
(* it is. traced is a ghost: it is FALSE when a mixed forward lost the     *)
(* provenance (deviation D1), and then the runner pays by design. (Since   *)
(* part 2 no claim reads traced, and Resend keeps every value as it is.)   *)
(*                                                                         *)
(* Actions (one body step after each firing):                              *)
(*   Fire        H0: data fire a continuation in some deployment. Each     *)
(*               captured value takes the holder h(d) of its datum. A      *)
(*               system body has no caller (part 2; the removed H6, the    *)
(*               control "systemCaller", takes the single code holder as   *)
(*               its caller).                                              *)
(*   RunHeld     H1 and H4: the body runs a captured value as a process,   *)
(*               at the var exit or the method exit (the exit is added     *)
(*               by the ca-canary merge of 2026-11-30 for R-19). A run of  *)
(*               a stack signed only by a kind also records who pays the   *)
(*               stored bytes of its deposits (part 3, StackBytes).        *)
(*   StoreNested H2: the body stores a nested receive that uses a value,   *)
(*               with no held term (the removed H2, the control            *)
(*               "heldTerm", wraps the value in a held term when the       *)
(*               holder differs from the future context, always in a       *)
(*               system body). The step records who pays the stored bytes  *)
(*               (part 2).                                                 *)
(*   HeldLeaves  (added by part 2) a system body runs a value as a held    *)
(*               process, which leaves a receive of its own whose body     *)
(*               is the value (the leftover of RT3's trap): a residue      *)
(*               item, whose stored bytes the firer pays.                  *)
(*   Resend      H5: the body sends values in a new datum, with no caller  *)
(*               (part 2; the removed H5, the control "resendCaller",      *)
(*               records the holder, the Unit sentinel or nothing). The    *)
(*               step records who pays the stored bytes (part 2).          *)
(*   Match       H3: the body matches a captured value (its parts keep the *)
(*               holder) or a literal of its own (no holder) and runs the  *)
(*               part. A matched stack signed only by a kind records the   *)
(*               payer of its deposits, as RunHeld does (part 3).          *)
(* Since the ca-canary merge of 2026-12-01 (lane K5, parts 1 and 2), no    *)
(* body makes the held switch of H1, H3 and H4 or writes the held term of  *)
(* H2, except under the control "ruleH" (H1, H3 and H4) or "heldTerm"      *)
(* (H2) (see Received data).                                               *)
(* H7 (no binding) is outside the model: every run here has a binding.     *)
(*                                                                         *)
(* Signed values (added by the ca-canary merge of 2026-11-30 for R-19, the *)
(* arbitration verdict of 2026-11-30, section 2; F:306, F:307, F:524). A   *)
(* value also has a seal and a shape. The seal is a wallet (the key of a   *)
(* party, or HeldWallet, the wallet of an unforgeable name), a kind (a     *)
(* stack signed only by a kind, which names no wallet), or none. The shape *)
(* is "solely" when the value is one signed term and nothing else          *)
(* (solely_signed), else "mixed". A running context has a membrane and a   *)
(* region price. Its membrane is its signers (the owner's atoms in an      *)
(* owner body, the caller in a system body with a caller, and the running  *)
(* deployment's signers otherwise) and whatever it holds (a context that   *)
(* runs a seal naming an unforgeable name holds that name). Its region     *)
(* price is the recorded price of its owner, else the price of the running *)
(* deployment. (Changed by the ca-canary merge of 2026-12-01, lane K5,     *)
(* part 2; F:308.) A seal may also be a bare stack, which names no wallet  *)
(* and is refused where no seal record gives it a payer. A system body     *)
(* has no signers, so its membrane holds only HeldWallet.                  *)
(* Rule (a'): a value from a datum (path 1) that is solely one signed term *)
(* naming a wallet takes no held switch, at the var exit and at the method *)
(* exit. So it runs in the running context, its seal is checked against    *)
(* the running membrane (F:306), and its region takes the region price of  *)
(* that context (F:524). Every other value keeps the held switch of Rule   *)
(* H. (Since lane K5, no body makes a held switch, so rule (a') shapes     *)
(* only the control "ruleH".)                                              *)
(* The parties play the roles of the verdict's scenarios: W is Alice       *)
(* (price 1) and D is Mallory (price 3). The datum of D holds a term under *)
(* the seal of W (scenario D1, and scenario D6 at the price of D), a term  *)
(* under HeldWallet, a stack signed only by a kind, the seal of W inside   *)
(* a mixed term (scenario D5), and since part 2 a bare stack (RT3's trap,  *)
(* Q1 (3)). The datum of W holds a term under its own seal, which the      *)
(* body of another owner runs (scenario D4, and scenario D3 with W as the  *)
(* sender).                                                                *)
(* The data with signed values (SealData) join the data of Rule H          *)
(* (RuleHData) in HeldProvenance.cfg and in the controls (four steps).     *)
(* HeldProvenanceLarge.cfg runs its six steps over RuleHData only, as      *)
(* before. Over all the data, six steps meet every invariant too (lane K4, *)
(* 2026-11-30, before part 2: 16,655,251 distinct states in 249 s with 8   *)
(* workers, against 206,498 in 5 s for RuleHData; lane K5, 2026-12-01,     *)
(* on the model of part 2: 70,517,974 distinct states in 1,139 s with 8    *)
(* workers, all 13 invariants of HeldProvenance.cfg, against 1,170,747 in  *)
(* 81 s for RuleHData), so the gate keeps the smaller run.                 *)
(*                                                                         *)
(* Invariants:                                                             *)
(*   ChargedToHolder  (retired by the ca-canary merge of 2026-12-01, lane  *)
(*                    K5: F:305; the ARB3 verdict of 2026-12-01, Q5)       *)
(*                    every run of a received value charges its author,    *)
(*                    or the runner when a mixed forward lost the          *)
(*                    provenance (D1).                                     *)
(*   NoLaundering     every run of a literal charges the literal's author, *)
(*                    the owner of the body.                               *)
(*   HolderPrice      every charge uses the price of the context that      *)
(*                    pays: its region price, which is the price of its    *)
(*                    payer (F:524; the ca-canary merge of 2026-12-01,     *)
(*                    lane K5, re-reads "the price of the party that       *)
(*                    pays"). A refused bare stack charges no one, at      *)
(*                    price 0, and the records of stored bytes are         *)
(*                    claimed too (part 2).                                *)
(*   (R-19, added by the ca-canary merge of 2026-11-30: ChargedToHolder    *)
(*   and HolderPrice claim the runs of values without a wallet seal. The   *)
(*   three seal invariants claim a value from a datum that is solely one   *)
(*   signed term naming a wallet, run in an owner body. Widened by the     *)
(*   ca-canary merge of 2026-12-01, lane K5, part 2, the ARB3 verdict of   *)
(*   2026-12-01, Q4, and the coordinator's message of 2026-12-01 on D5:    *)
(*   they claim every run of a value with a wallet seal, of every shape    *)
(*   and every path, in every body.)                                       *)
(*   SealCheckedAgainstRunningMembrane                                     *)
(*                    the value is admitted exactly when its wallet is in  *)
(*                    the running membrane or is held (F:306).             *)
(*   NoLift           no run admits a seal whose wallet is neither a       *)
(*                    signer of the running context nor held (F:307).      *)
(*   SealPaysAtOwnerPrice                                                  *)
(*                    an admitted run charges the wallet of the seal at    *)
(*                    the recorded price of the running owner (F:524).     *)
(*   (F:305, added by the ca-canary merge of 2026-12-01, lane K5, part 1.  *)
(*   The three claim the runs of values without a wallet seal. A wallet    *)
(*   seal is admitted, and then SealPaysAtOwnerPrice may claim its charge, *)
(*   or refused, and then the run charges no one.)                         *)
(*   ReceivedRunsUnderContinuationMembrane                                 *)
(*                    every run of a received value in an owner body       *)
(*                    charges the payer of the running context, at the     *)
(*                    region price of that context (F:305, F:524); and     *)
(*                    the stored bytes of the deposits of a stack signed   *)
(*                    only by a kind that an owner body runs go under the  *)
(*                    owner's region, at the owner's price, whatever       *)
(*                    deployment fires the body (part 3; F:288; the ARB3   *)
(*                    verdict of 2026-12-01, Q4).                          *)
(*   StoredUseChargesStoredSeal                                            *)
(*                    a later firing of a nested receive that an owner     *)
(*                    body stored charges the run of the value that it     *)
(*                    captured to the owner of the stored seal, at that    *)
(*                    owner's recorded price (F:256, F:264).               *)
(*   SystemBodyChargedToHolder                                             *)
(*                    (retired by the ca-canary merge of 2026-12-01, lane  *)
(*                    K5, part 2: F:267, F:308; the ARB3 and RT3 verdicts  *)
(*                    of 2026-12-01) contexts (c) and (d), as              *)
(*                    ChargedToHolder claimed them: every run of a         *)
(*                    received value in a system body charges its author,  *)
(*                    or the runner when a mixed forward lost the          *)
(*                    provenance (D1).                                     *)
(*   (F:267 and F:308, added by the ca-canary merge of 2026-12-01, lane    *)
(*   K5, part 2.)                                                          *)
(*   NoAuthorityWithoutSealRecord                                          *)
(*                    in a system body, a seal that names the wallet of a  *)
(*                    party and a bare stack are refused and charge no     *)
(*                    one, at price 0, and a seal that names an            *)
(*                    unforgeable name is admitted (F:308).                *)
(*   SystemWorkChargedToFirer                                              *)
(*                    the work of a system body is charged to the          *)
(*                    deployment that fired it, at its price: each run of  *)
(*                    a value that draws on no wallet, and the stored      *)
(*                    bytes of each item that it leaves, which is residue  *)
(*                    and records no caller (F:267, D81). The stored bytes *)
(*                    of the deposits of a stack signed only by a kind     *)
(*                    that it runs are charged to the firer too, at its    *)
(*                    price; a deposit has the region of its payer, so it  *)
(*                    is not residue (part 3).                             *)
(*   TrapSealRefused, TrapStackRefused                                     *)
(*                    the parts of NoAuthorityWithoutSealRecord on the     *)
(*                    route of RT3's trap (Q1 (3)): a later firing of a    *)
(*                    residue item by a deployment that did not write      *)
(*                    the value admits no seal that names a party and no   *)
(*                    bare stack, so the code of D never draws on the      *)
(*                    firer Z.                                             *)
(*   NoCallerRecorded no item that a body leaves records a caller (H5 and  *)
(*                    the residue caller are off).                         *)
(*                                                                         *)
(* Mutation selects one negative control:                                  *)
(*   bodyOwnerPaysHeld      (retired by the ca-canary merge of 2026-12-01, *)
(*                          lane K5: F:305 makes it the positive rule; the *)
(*                          ARB3 verdict of 2026-12-01, Q5) an owner body  *)
(*                          runs a held value for itself                   *)
(*                          -> ChargedToHolder                             *)
(*   unwrappedStore         (retired by the ca-canary merge of 2026-12-01, *)
(*                          lane K5, part 2: it does not act, see below)   *)
(*                          H2 never wraps -> SystemBodyChargedToHolder    *)
(*   dropClientCaller       (retired as unwrappedStore is) a system body   *)
(*                          records no holder and no caller that is the    *)
(*                          running deployment at store time (the S3       *)
(*                          filter; the "map2 <-" exploit C8)              *)
(*                          -> SystemBodyChargedToHolder                   *)
(*   bodyCallerOnMixedDatum (retired as unwrappedStore is) a system body   *)
(*                          gives a code-carrying datum without one holder *)
(*                          its own caller (6c)                            *)
(*                          -> SystemBodyChargedToHolder                   *)
(*   signerOnMixedForward   (retired as unwrappedStore is) an owner body   *)
(*                          that forwards code from two senders records    *)
(*                          nothing and becomes their holder (T12)         *)
(*                          -> SystemBodyChargedToHolder                   *)
(*   literalHolder          (retired by the ca-canary merge of 2026-12-01, *)
(*                          lane K5: under F:305 an owner body makes no    *)
(*                          held switch, so the control does not act; the  *)
(*                          ARB3 verdict of 2026-12-01, Q5, and RT3, Q7) a *)
(*                          literal match target takes the holder of the   *)
(*                          firing datum -> NoLaundering                   *)
(*   contextPrice           (retired as unwrappedStore is) a held run is   *)
(*                          charged at the context price -> HolderPrice    *)
(*   (R-19, added by the ca-canary merge of 2026-11-30:)                   *)
(*   heldSwitchForSignedValues                                             *)
(*                          (retired as literalHolder is) the code before  *)
(*                          the code lane of R-19: a solely signed value   *)
(*                          with a wallet seal takes the held switch too,  *)
(*                          so its seal is checked against its holder      *)
(*                          (scenario D1 is refused, and scenario D4 is    *)
(*                          admitted)                                      *)
(*                          -> SealCheckedAgainstRunningMembrane, NoLift   *)
(*   heldReducerPrice       (retired as literalHolder is) (b') as posed:   *)
(*                          the switch stays, the seal is checked against  *)
(*                          the running membrane inside the held reducer,  *)
(*                          and the region takes the price of the held     *)
(*                          reducer (scenario D6) -> SealPaysAtOwnerPrice  *)
(*   varExitOnly            (retired as literalHolder is) (a') at the var  *)
(*                          exit only: the method exit keeps the switch    *)
(*                          -> SealCheckedAgainstRunningMembrane           *)
(*   (F:305, added by the ca-canary merge of 2026-12-01, lane K5, part 1:) *)
(*   ruleH                  the removed held switch (H1, H3 and H4): a     *)
(*                          received value with another holder runs for    *)
(*                          that holder (probe S2; in an owner body before *)
(*                          part 2, and in every body since)               *)
(*                          -> ReceivedRunsUnderContinuationMembrane, and  *)
(*                          SealCheckedAgainstRunningMembrane with         *)
(*                          scenario D5 (part 2)                           *)
(*   heldTerm               the removed held term (H2): a later firing     *)
(*                          runs the stored value for its holder (in an    *)
(*                          owner body before part 2, and in every body    *)
(*                          since) -> StoredUseChargesStoredSeal           *)
(*   (F:306 and F:524, added by the ca-canary merge of 2026-12-01, lane    *)
(*   K5, part 1, for RT3, Q7: these controls mutate the new rule)          *)
(*   checkAgainstWriter     the seal is checked against the deployment     *)
(*                          that wrote the value, not against the running  *)
(*                          membrane (scenario D1 is refused, and scenario *)
(*                          D4 is admitted)                                *)
(*                          -> SealCheckedAgainstRunningMembrane, NoLift   *)
(*   senderPrice            a received value without a wallet seal is      *)
(*                          charged at the price of its sender             *)
(*                          -> HolderPrice, and the price part of          *)
(*                          ReceivedRunsUnderContinuationMembrane          *)
(*   sealAtSenderPrice      an admitted seal is charged at the price of    *)
(*                          the sender of its value (scenario D6)          *)
(*                          -> SealPaysAtOwnerPrice                        *)
(*   (F:267 and F:308, added by the ca-canary merge of 2026-12-01, lane    *)
(*   K5, part 2: these controls mutate the new rule of a body without a    *)
(*   seal record, or restore the code before the change)                   *)
(*   runningDeploymentAuthority                                            *)
(*                          ARB3's changes 1 and 2 without change 4: a     *)
(*                          system body signs with the running             *)
(*                          deployment, and a bare stack draws on it       *)
(*                          -> NoAuthorityWithoutSealRecord; and RT3's     *)
(*                          trap: D leaves a seal that names W, or a bare  *)
(*                          stack, in a residue item, and W's later        *)
(*                          firing admits it -> TrapSealRefused,           *)
(*                          TrapStackRefused                               *)
(*   stacksUnchecked        the refusal for seals only: a bare stack in a  *)
(*                          system body draws on the running deployment    *)
(*                          -> NoAuthorityWithoutSealRecord                *)
(*   unforgeableRefused     3c5d4fe4c's order: a seal that names an        *)
(*                          unforgeable name is refused in a system body   *)
(*                          -> NoAuthorityWithoutSealRecord                *)
(*   heldOutsideResidue     the removed held_process_reducer: a held       *)
(*                          process leaves residue mode for the payer      *)
(*                          region of the caller or of the running         *)
(*                          deployment, so the receive that it leaves has  *)
(*                          a seal record, and a later firing runs it for  *)
(*                          that owner -> SystemWorkChargedToFirer         *)
(*   systemCaller           the removed H6: a system body takes the single *)
(*                          code holder as its caller, who pays its work   *)
(*                          -> SystemWorkChargedToFirer                    *)
(*   resendCaller           the removed H5: a body records the holder, the *)
(*                          Unit sentinel or nothing on a datum that it    *)
(*                          sends -> NoCallerRecorded                      *)
(*   literalForSender       the literal path of the new rule, mutated: a   *)
(*                          literal match target runs for the sender of    *)
(*                          the matched value -> NoLaundering              *)
(*   (F:288 and F:305, added by the ca-canary merge of 2026-12-01, lane    *)
(*   K5, part 3: today's code, which lane F305 changes after this model)   *)
(*   stackBytesFallback     the store meter of the mint or the payment of  *)
(*                          a stack signed only by a kind falls back to    *)
(*                          the region of the running deployment, so the   *)
(*                          deployment that fires an owner body pays the   *)
(*                          stored bytes of the deposits                   *)
(*                          -> ReceivedRunsUnderContinuationMembrane       *)
(* Since the ca-canary merge of 2026-12-01 (lane K5, part 1), an owner     *)
(* body makes no held switch, so the controls that vary that switch        *)
(* (literalHolder and the three controls of R-19) do not act: with each    *)
(* of them TLC finds no error (lane K5, 2026-12-01), and they are          *)
(* retired. Since part 2, no body makes a held switch or writes a held     *)
(* term, and a system body has no caller, so unwrappedStore,               *)
(* dropClientCaller, bodyCallerOnMixedDatum, signerOnMixedForward and      *)
(* contextPrice do not act either: with each of them TLC finds no error    *)
(* on all invariants, with the states of the rule (lane K5, 2026-12-01),   *)
(* and they are retired. Every invariant but TypeOK has a control that     *)
(* refutes it (NoLaundering since part 2, with literalForSender). The      *)
(* shortest counterexample of NoAuthorityWithoutSealRecord under           *)
(* runningDeploymentAuthority and under stacksUnchecked is a direct run    *)
(* of a system body in the firing deployment (2 steps). TrapSealRefused    *)
(* and TrapStackRefused claim only the route of RT3's trap, so their       *)
(* counterexamples under runningDeploymentAuthority are the trap (4        *)
(* steps). The shortest counterexample of                                  *)
(* ReceivedRunsUnderContinuationMembrane under stackBytesFallback is a     *)
(* firing of an owner body by another deployment, with the datum of D,     *)
(* and a run of the stack of D that a kind alone signs (2 steps; part      *)
(* 3).                                                                     *)
(*                                                                         *)
(* Outside the seal claims (R-19). These cases belonged to the open        *)
(* question of Rule H against F:305:                                       *)
(*   D5      a seal inside mixed held data keeps the held switch, so it is *)
(*           checked against its holder: the seal of the running owner is  *)
(*           refused, and the seal of the holder is admitted in the body   *)
(*           of another owner;                                             *)
(*   path 2  a held term whose body is a signed value runs in              *)
(*           held_reducer(holder) (eval_cost_signed_term);                 *)
(*   path 3  in a system body, a value without a switch runs in residue    *)
(*           mode for the caller (held_process_reducer);                   *)
(*   kind    a stack in held data that is signed only by a kind keeps the  *)
(*           held switch, so it runs for its holder.                       *)
(* (Changed by the ca-canary merge of 2026-12-01, lane K5, part 1.) In     *)
(* an owner body the model now follows F:305, so D5 and path 2 run in the  *)
(* body's context, and their seals are checked against its membrane. Part  *)
(* 1 left SealClaimed unchanged. A stack signed only by a kind names no    *)
(* wallet, so in an owner body the property                                *)
(* ReceivedRunsUnderContinuationMembrane claims it.                        *)
(* (Changed by the ca-canary merge of 2026-12-01, lane K5, part 2; the     *)
(* ARB3 verdict of 2026-12-01, Q4; the coordinator's message of            *)
(* 2026-12-01 on D5.) The seal invariants claim all four cases now         *)
(* (SealClaimed is widened to every shape, every path and every body). D5  *)
(* runs inline, so its seal is checked against the running membrane, and   *)
(* the control "ruleH" refutes SealCheckedAgainstRunningMembrane with it   *)
(* (HeldProvenanceRuleHMixedSealUnsafe.cfg). Path 2 has no held term to    *)
(* run in. Path 3 stays in residue mode, where a seal that names a party   *)
(* is refused (NoAuthorityWithoutSealRecord). A stack signed only by a     *)
(* kind names no wallet, so it runs for the context:                       *)
(* ReceivedRunsUnderContinuationMembrane claims it in an owner body, and   *)
(* SystemWorkChargedToFirer in a system body.                              *)
(* (Changed by the ca-canary merge of 2026-12-01, lane K5, part 3; F:288,  *)
(* F:305; the ARB3 verdict of 2026-12-01, Q4: "The stack runs for the      *)
(* owner, and its stored bytes go under the owner's region."; the          *)
(* coordinator's ruling of 2026-12-01.) Its mint or its payment writes     *)
(* deposits, and the step that runs it records who pays their stored       *)
(* bytes (StackBytes): the owner, under the region that the owner body     *)
(* opens, and the firer in a system body. The two properties claim that    *)
(* payer too, and the control "stackBytesFallback" (today's store meter)   *)
(* refutes the first. A payment of such a stack in a system body has no    *)
(* writer, so the code refuses it (stack_writer) and it leaves no          *)
(* deposit; there the model's run of the stack stands for the mint.        *)
(*                                                                         *)
(* Rust correspondence:                                                    *)
(* rholang/src/rust/interpreter/accounting/owner_funding.rs and reduce.rs. *)
(* Changed by the ca-canary merge of 2026-12-01 (lane F305, DR-146; "the   *)
(* change" below): changes 1, 2 and 4 of the ARB3 verdict are in the tree, *)
(* and no send records a caller (RT3, Q5 output (10)). Received data: the  *)
(* exits EVarBody and EMethodBody (reduce.rs:2755-2817) run the value in   *)
(* their own reducer (eval_with_authority), under the membrane of the body *)
(* that received it, so no value takes a held switch, and                  *)
(* eval_cost_signed_term (reduce.rs:3480-3604) checks a signed value as    *)
(* any signed term of its context. So rule (a') of R-19 (Switched,         *)
(* SignedNoSwitch, WalletSealed, KindSeal, NoSeal and Exits) has no code   *)
(* now; seal_names_a_wallet stays as a comment                             *)
(* (owner_funding.rs:3081-3100). Bodies without a seal record:             *)
(* body_context and fired_body_context (owner_funding.rs:2502-2622) give a *)
(* system body no owner and no caller, so the body and each process that   *)
(* it runs stay in residue mode (seal_owner, :2689-2736; residue_seal_of,  *)
(* :2932-2949). In residue mode with no owner, the arm of stack_writer     *)
(* with no region refuses a stack outside every seal                       *)
(* (reduce.rs:3708-3737), and check_region_signature gives the body no     *)
(* signers (reduce.rs:3739-3789), so held_or_signed                        *)
(* (reduce.rs:10949-10955) refuses a seal component that names a wallet    *)
(* and passes one that names an unforgeable name. A send takes the region  *)
(* that its context opens (eval_send, reduce.rs:2842-2999; opened_region,  *)
(* owner_funding.rs:2775-2837), and no datum or residue item records a     *)
(* caller.                                                                 *)
(*                                                                         *)
(* The controls that restore removed code model the code before the        *)
(* change, whose text is at 14b867d52 (the notes at the code sites give    *)
(* the restore commands): system_body_caller ("systemCaller";              *)
(* owner_funding.rs@14b867d52:1698-1727), held_process_reducer with        *)
(* residue_owner ("heldOutsideResidue"; reduce.rs@14b867d52:679-712,       *)
(* owner_funding.rs@14b867d52:2363-2371), held_send_record                 *)
(* ("resendCaller"; owner_funding.rs@14b867d52:2498-2535), held_switch     *)
(* with var_exit_holder and method_exit_holder ("ruleH";                   *)
(* owner_funding.rs@14b867d52:2373-2449) and wrap_held_uses ("heldTerm";   *)
(* owner_funding.rs@14b867d52:2472-2496). The control                      *)
(* "runningDeploymentAuthority" models the code without change 4, and      *)
(* "stacksUnchecked" the code without its part (ii): the It-was lines of   *)
(* check_region_signature (part (i)) and stack_writer (part (ii)) read the *)
(* signature of the running deployment in a system body                    *)
(* (context_signature, owner_funding.rs:3103-3122). The refusal of a seal  *)
(* that names an unforgeable name in a system body is the order of         *)
(* 3c5d4fe4c (region_signers before held_or_signed,                        *)
(* reduce.rs@3c5d4fe4c:1812-1828 and :1846-1892; "unforgeableRefused").    *)
(* The stored bytes of a stack signed only by a kind (part 3):             *)
(* eval_cost_signed_term passes the authority of the code that runs to     *)
(* mint_stacks and pay_stacks_from, whose store meters (SpaceStoreMeter,   *)
(* reduce.rs:4085-4090 and :3956-3961) register each deposit under         *)
(* store_meter_authority (reduce.rs:3745-3757) of it. In a fired owner     *)
(* body it adds to that authority, which has no region, the region that    *)
(* the body opens, as a send does (opened_region, owner_funding.rs:2781):  *)
(* the rule (StackBytesPayer). A system body has no owner, so              *)
(* register_introduction takes fallback_introduction_authority             *)
(* (accounting/mod.rs:766-770, :881-905): the running deployment. The      *)
(* control "stackBytesFallback" is the code before lane F305's fix ("It    *)
(* was:", reduce.rs:4079-4084 and :3950-3955).                             *)
(* Rocq companion: the held-provenance section of SystemResidueSeal.v, and *)
(* its section on a body without a seal record (part 2), with its part on  *)
(* the stored bytes of a stack signed only by a kind (part 3).             *)
(***************************************************************************)
EXTENDS Naturals, FiniteSets

CONSTANTS MaxSteps, Mutation

\* Changed by the ca-canary merge of 2026-11-30 (R-19, the arbitration verdict of 2026-11-30, section 2): the controls
\* "heldSwitchForSignedValues", "heldReducerPrice" and "varExitOnly" are added. It was:
\* ASSUME Mutation \in {"none", "bodyOwnerPaysHeld", "unwrappedStore",
\*                      "dropClientCaller", "bodyCallerOnMixedDatum",
\*                      "signerOnMixedForward", "literalHolder", "contextPrice"}
\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 1; F:305; the ARB3 verdict of 2026-12-01, Q5): the
\* controls "ruleH" and "heldTerm" are added, and the control "bodyOwnerPaysHeld" is retired, because F:305 makes it
\* the positive rule. For RT3, Q7, the controls "checkAgainstWriter", "senderPrice" and "sealAtSenderPrice" are added,
\* and the controls "literalHolder", "heldSwitchForSignedValues", "heldReducerPrice" and "varExitOnly" are retired,
\* because an owner body makes no held switch for them to vary, so they do not act. It was:
\* ASSUME Mutation \in {"none", "bodyOwnerPaysHeld", "unwrappedStore",
\*                      "dropClientCaller", "bodyCallerOnMixedDatum",
\*                      "signerOnMixedForward", "literalHolder", "contextPrice",
\*                      "heldSwitchForSignedValues", "heldReducerPrice", "varExitOnly"}
\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2; F:267, F:305, F:308; the ARB3 and RT3 verdicts of
\* 2026-12-01): the controls "runningDeploymentAuthority", "stacksUnchecked", "unforgeableRefused",
\* "heldOutsideResidue", "systemCaller", "resendCaller" and "literalForSender" are added. The controls
\* "unwrappedStore", "dropClientCaller", "bodyCallerOnMixedDatum", "signerOnMixedForward" and "contextPrice" are
\* retired: with the clauses (c) and (d) of Rule H retired, each finds no error on all invariants, with the states of
\* the rule (lane K5, 2026-12-01), so it does not act. It was:
\* ASSUME Mutation \in {"none", "unwrappedStore",
\*                      "dropClientCaller", "bodyCallerOnMixedDatum",
\*                      "signerOnMixedForward", "contextPrice",
\*                      "ruleH", "heldTerm", "checkAgainstWriter", "senderPrice", "sealAtSenderPrice"}
\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 3; F:288, F:305; the ARB3 verdict of 2026-12-01, Q4): the
\* control "stackBytesFallback" is added. It was:
\* ASSUME Mutation \in {"none", "ruleH", "heldTerm", "checkAgainstWriter", "senderPrice", "sealAtSenderPrice",
\*                      "runningDeploymentAuthority", "stacksUnchecked", "unforgeableRefused",
\*                      "heldOutsideResidue", "systemCaller", "resendCaller", "literalForSender"}
ASSUME Mutation \in {"none", "ruleH", "heldTerm", "checkAgainstWriter", "senderPrice", "sealAtSenderPrice",
                     "runningDeploymentAuthority", "stacksUnchecked", "unforgeableRefused",
                     "heldOutsideResidue", "systemCaller", "resendCaller", "literalForSender",
                     "stackBytesFallback"}

ASSUME MaxSteps \in 1..8

Parties == {"W", "C", "D"}

\* Each party pays at its own price.
Price == [p \in Parties |-> CASE p = "W" -> 1 [] p = "C" -> 2 [] OTHER -> 3]

NoOne == "noOne"
UnitSentinel == "unit"
Sys == "sys"

\* Added by the ca-canary merge of 2026-11-30 (R-19): the seals and the shapes of a value. A seal names a wallet (the
\* key of a party, or HeldWallet, the wallet of an unforgeable name), or a kind (KindSeal: a stack signed only by a
\* kind, which names no wallet), or nothing (NoSeal). A value is "solely" one signed term, or "mixed": a term that
\* holds a signed term beside other code, or code with no seal.
HeldWallet == "heldWallet"
Wallets == Parties \cup {HeldWallet}
KindSeal == "kind"
NoSeal == "none"

\* Added by the ca-canary merge of 2026-12-01 (lane K5, part 2; F:308; the RT3 verdict of 2026-12-01, Q1 (3) and Q4): a
\* stack outside every seal (a bare stack: `slot :: (N)` under no signed term). It names no wallet. Its writer is the
\* running context (stack_writer, the arm with no region, reduce.rs:3708-3737), so it draws on the owner of an owner
\* body (the coordinator's decision of 2026-12-01 on RT3's U3: an owner that runs received code lends its wallet, F:305,
\* F:306) and has no payer in a body without a seal record (F:308).
BareStack == "bareStack"

\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2; F:308): the bare stack is added. It was:
\* Seals == Wallets \cup {KindSeal, NoSeal}
Seals == Wallets \cup {KindSeal, NoSeal, BareStack}
Shapes == {"solely", "mixed"}

\* Added by the ca-canary merge of 2026-11-30 (R-19): the two exits that run a value as a process (reduce.rs, the
\* EVarBody and EMethodBody exits).
Exits == {"var", "method"}

\* Changed by the ca-canary merge of 2026-11-30 (R-19): a value also has a seal and a shape. A value of Value has no
\* seal. It was:
\* Value(author, code, traced) == [author |-> author, code |-> code, traced |-> traced]
Value(author, code, traced) ==
  [author |-> author, code |-> code, traced |-> traced, seal |-> NoSeal, shape |-> "mixed"]

\* Added by the ca-canary merge of 2026-11-30 (R-19): code that author wrote under seal, with the given shape.
SealedValue(author, seal, shape) ==
  [author |-> author, code |-> TRUE, traced |-> TRUE, seal |-> seal, shape |-> shape]

\* Added by the ca-canary merge of 2026-12-01 (lane K5, part 2; F:308; the RT3 verdict of 2026-12-01, Q1 (3)): a bare
\* stack that author wrote, as the leftover receive of RT3's trap holds it (`for (_ <- @"trap") { slot :: (N) }`).
StackValue(author) == SealedValue(author, BareStack, "solely")

Datum(vals, signer, caller) == [vals |-> vals, signer |-> signer, caller |-> caller]

\* A continuation: an owner body of a party, or a system body with a recorded
\* caller. A nested continuation also stores one value and its held term.
Cont(kind, party, persistent, stored, holder) ==
  [kind |-> kind, party |-> party, persistent |-> persistent,
   stored |-> stored, holder |-> holder]

NoValue == Value(Sys, FALSE, TRUE)

\* Added by the ca-canary merge of 2026-11-30 (R-19): the data of Rule H, which InitialData held before.
\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2; the coordinator's message of 2026-12-01 on H5; the
\* ARB3 verdict of 2026-12-01, output 7: "datums and residues carry no caller"): the forward of W that left the mixed
\* datum records no caller. It was:
\*     Datum({Value("C", TRUE, FALSE), Value("D", TRUE, FALSE)}, "W", UnitSentinel) }
RuleHData ==
  { Datum({Value("C", TRUE, TRUE)}, "C", NoOne),
    Datum({Value("D", TRUE, TRUE)}, "D", NoOne),
    Datum({Value("W", FALSE, TRUE)}, "W", NoOne),
    Datum({Value("C", TRUE, FALSE), Value("D", TRUE, FALSE)}, "W", NoOne) }

\* Added by the ca-canary merge of 2026-11-30 (R-19): two data with signed values. The datum of D (Mallory) holds a term
\* under the seal of W (Alice; scenarios D1 and D6), a term under HeldWallet, a stack signed only by a kind, and the
\* seal of W inside a mixed term (scenario D5). The datum of W holds a term under its own seal (scenarios D3 and D4 when
\* the body of another owner runs it).
\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2; F:308; the RT3 verdict of 2026-12-01, Q1 (3)): the
\* datum of D also holds a bare stack, so that D can leave a seal naming W and a stack in a system body (RT3's trap). It
\* was:
\*   { Datum({SealedValue("D", "W", "solely"), SealedValue("D", HeldWallet, "solely"),
\*            SealedValue("D", KindSeal, "solely"), SealedValue("D", "W", "mixed")}, "D", NoOne),
SealData ==
  { Datum({SealedValue("D", "W", "solely"), SealedValue("D", HeldWallet, "solely"),
           SealedValue("D", KindSeal, "solely"), SealedValue("D", "W", "mixed"), StackValue("D")}, "D", NoOne),
    Datum({SealedValue("W", "W", "solely")}, "W", NoOne) }

\* Changed by the ca-canary merge of 2026-11-30 (R-19): the data of Rule H and the data with signed values.
\* HeldProvenanceLarge.cfg replaces InitialData by RuleHData (the configuration gives the reason). It was:
\* InitialData ==
\*   { Datum({Value("C", TRUE, TRUE)}, "C", NoOne),
\*     Datum({Value("D", TRUE, TRUE)}, "D", NoOne),
\*     Datum({Value("W", FALSE, TRUE)}, "W", NoOne),
\*     Datum({Value("C", TRUE, FALSE), Value("D", TRUE, FALSE)}, "W", UnitSentinel) }
InitialData == RuleHData \cup SealData

\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2; F:267, F:308; the ARB3 and RT3 verdicts of 2026-12-01):
\* no residue carries a caller, so the stored system continuation that recorded the caller C is retired. The system
\* body is genesis code: it has no seal record and no caller. It was:
\*     \cup { Cont("system", NoOne, TRUE, NoValue, NoOne),
\*            Cont("system", "C", TRUE, NoValue, NoOne) }
InitialConts ==
  { Cont("owner", p, TRUE, NoValue, NoOne) : p \in Parties }
    \cup { Cont("system", NoOne, TRUE, NoValue, NoOne) }

VARIABLES pool, conts, frame, charges, steps

vars == <<pool, conts, frame, charges, steps>>

NoFrame == [active |-> FALSE, kind |-> "owner", party |-> NoOne, deploy |-> NoOne,
            items |-> {}]

-----------------------------------------------------------------------------
(* Holders and contexts.                                                   *)

\* h(d): the recorded caller, else the signer. The Unit sentinel gives no
\* holder, and a system signer with no caller gives no holder.
DatumHolder(d) ==
  IF d.caller \in Parties THEN d.caller
  ELSE IF d.caller = UnitSentinel THEN NoOne
  ELSE IF d.signer \in Parties THEN d.signer
  ELSE NoOne

CarriesCode(d) == \E v \in d.vals : v.code

\* H6: the caller of a system body is the single member of K, also on a
\* client lane. K holds the continuation's recorded caller and the holder of
\* each fired datum that carries code.
\* Since the ca-canary merge of 2026-12-01 (lane K5, part 2), only the control "systemCaller" (the H6 that lane F305
\* removed, DR-146: system_body_caller, owner_funding.rs@14b867d52:1698-1727) gives a system body this caller (see
\* Fire).
SystemCaller(k, ds) ==
  LET K == (({k.party} \cap Parties)
              \cup {DatumHolder(d) : d \in {e \in ds : CarriesCode(e)}}) \ {NoOne}
  IN IF Cardinality(K) = 1 THEN CHOOSE x \in K : TRUE ELSE NoOne

\* The signature and payer of a body context: the owner, else the caller of a
\* system body, else the running deployment.
ContextPayer(f) ==
  IF f.kind = "owner" THEN f.party
  ELSE IF f.party \in Parties THEN f.party
  ELSE f.deploy

\* The future context of a body stored now: the owner of an owner body, and
\* "system" for a system body (H2 wraps every held use of a system seal).
\* Since the ca-canary merge of 2026-12-01 (lane K5, part 2), only the control "heldTerm" (the removed H2) reads it.
FutureIsSystem(f) == f.kind = "system"

\* Added by the ca-canary merge of 2026-11-30 (R-19): the signers of a running context (context_signers): the owner's
\* atoms in an owner body, the caller in a system body with a caller, and the running deployment's signers otherwise.
\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2; F:308: "Code without a seal record has no authority";
\* the ARB3 verdict of 2026-12-01, change 4, as the RT3 verdict of 2026-12-01, Q4, restates it): a system body, which
\* runs in residue mode with no owner, has no signers, so a seal component that names the wallet of a party is refused
\* there (check_region_signature). Control "runningDeploymentAuthority" (ARB3's changes 1 and 2 without change 4:
\* context_signature falls back to the running deployment, owner_funding.rs:3103-3122) gives it the running deployment.
\* It was:
\* Signers(f) == {ContextPayer(f)}
Signers(f) ==
  IF f.kind = "system" /\ Mutation # "runningDeploymentAuthority" THEN {} ELSE {ContextPayer(f)}

\* The membrane of a running context: its signers and whatever it holds (F:306, F:307). A context that runs a seal
\* naming an unforgeable name holds that name, so the owner check admits HeldWallet in every context (reduce.rs,
\* held_or_signed).
\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2; F:308: "the proof-of-stake contract acts through
\* unforgeable names and handles it alone holds"): a seal naming an unforgeable name still passes in a system body.
\* Control "unforgeableRefused" refuses it there, as 3c5d4fe4c's order does (region_signers before held_or_signed,
\* reduce.rs@3c5d4fe4c:1812-1828, :1846-1892). It was:
\* Membrane(f) == Signers(f) \cup {HeldWallet}
Membrane(f) ==
  Signers(f) \cup (IF f.kind = "system" /\ Mutation = "unforgeableRefused" THEN {} ELSE {HeldWallet})

\* Added by the ca-canary merge of 2026-12-01 (lane K5, part 2; F:308; the RT3 verdict of 2026-12-01, Q4 (ii)): a
\* context has a payer for a bare stack (stack_writer's arm with no region) when it has a seal record: an owner body,
\* whose owner pays. In a system body the stack is refused ("a stack outside every seal has no payer"). Controls
\* "runningDeploymentAuthority" and "stacksUnchecked" (seals are refused, stacks are not) let the stack draw on the
\* running deployment there.
StackHasPayer(f) ==
  f.kind # "system" \/ Mutation \in {"runningDeploymentAuthority", "stacksUnchecked"}

\* Added by the ca-canary merge of 2026-12-01 (lane K5, part 2; F:267; the ARB3 verdict of 2026-12-01, change 2; the RT3
\* verdict of 2026-12-01, Q1 (3)): the context of a held process, a value that a system body runs as a process (at the
\* EVarBody and EMethodBody exits, reduce.rs:2755-2817, which ran it in held_process_reducer before the change of lane
\* F305, DR-146). After change 2 the process stays in residue mode, so it runs in the body context (eval_with_authority,
\* reduce.rs:2783 and :2815). Control "heldOutsideResidue" is the code before that change: the process left residue mode
\* with the owner residue_owner() (held_process_reducer, reduce.rs@14b867d52:679-712; residue_owner,
\* owner_funding.rs@14b867d52:2363-2371), which was the caller, or none for a client lane or no caller, and then the
\* process ran as the running deployment's own lane. The model writes that context as the owner body of ResidueOwner(f):
\* its payer and signer, with a seal record.
ResidueOwner(f) == IF f.party \in Parties THEN f.party ELSE f.deploy

HeldProcessContext(f) ==
  IF f.kind = "system" /\ Mutation = "heldOutsideResidue"
  THEN [f EXCEPT !.kind = "owner", !.party = ResidueOwner(f)]
  ELSE f

\* Added by the ca-canary merge of 2026-12-01 (lane K5, part 2; F:267): the firing deployment of a system body, which
\* the claims of F:267 read. An owner body records none, because no claim reads it there, so that the states of owner
\* bodies that differ only in the firing deployment stay one state.
FirerOf(f) == IF f.kind = "system" THEN f.deploy ELSE NoOne

\* The region price of a running context (region_price): the recorded price of its owner, else the price of the
\* running deployment. Each party has one price here.
RegionPrice(f) == Price[ContextPayer(f)]

\* The context of held_reducer(h): the owner h, or no owner when h is a client lane of the running binding, and then h
\* is the running deployment. Either way its signers are {h} and its region price is the price of h.
HeldContext(h, f) == [f EXCEPT !.kind = "owner", !.party = h]

-----------------------------------------------------------------------------
(* Charges.                                                                *)

\* The expected payer of a run (the ghost side of the invariants).
\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 1; F:305; the ARB3 verdict of 2026-12-01, Q5): received
\* data runs under the continuation's membrane, so the payer of the running context pays for it. It was:
\* ExpectedPayer(v, f) == IF v.traced THEN v.author ELSE ContextPayer(f)
ExpectedPayer(v, f) == ContextPayer(f)

\* Added by the ca-canary merge of 2026-12-01 (lane K5, part 1): the expected payer of a run in a system body, contexts
\* (c) and (d), under Rule H in part 1. It is the holder of the value: its author,
\* or the runner when a mixed forward lost the provenance (D1). It is ExpectedPayer as it was.
\* Retired (lane K5, part 2, 2026-12-01): a body without a seal record has no authority (F:308) and its work is charged
\* to the firing deployment (F:267); the ARB3 verdict of 2026-12-01 (Q3, changes 1, 2 and 4) and the RT3 verdict of
\* 2026-12-01 (Q1 (3), Q4). It was:
\* SystemBodyExpectedPayer(v, f) == IF v.traced THEN v.author ELSE ContextPayer(f)

\* Added by the ca-canary merge of 2026-11-30 (R-19): a value whose seal names a wallet.
WalletSealed(v) == v.seal \in Wallets

\* Added by the ca-canary merge of 2026-11-30 (R-19): an item of a body: a value and its holder, and for a value with a
\* wallet seal the path that brought it ("datum" for a value of a fired datum, path 1; "stored" for the stored value of
\* a nested continuation, path 2). Only the seal rule reads the path, so the items of the other values keep the states
\* of before.
\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 1): every item records its path ("datum", "stored", or
\* "literal" for a literal of the body), because the held term of path 2 (HeldTermRun) and the property
\* StoredUseChargesStoredSeal read it for a value without a wallet seal too. It was:
\* Item(v, holder, path) ==
\*   IF WalletSealed(v)
\*   THEN [val |-> v, holder |-> holder, path |-> path]
\*   ELSE [val |-> v, holder |-> holder]
Item(v, holder, path) == [val |-> v, holder |-> holder, path |-> path]

\* Rule (a'): a value from a datum (path 1) that is solely one signed term naming a wallet takes no held switch, at
\* either exit.
\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 1; F:305; the ARB3 verdict of 2026-12-01, Q5; RT3, Q7):
\* the controls of the held switch are retired. It was: "Control "heldSwitchForSignedValues" (today's code) and
\* control "heldReducerPrice" ((b') as posed) keep the switch for it, and control "varExitOnly" keeps it at the method
\* exit."
SignedNoSwitch(it, exit) ==
  /\ WalletSealed(it.val)
  /\ it.path = "datum"
  /\ it.val.shape = "solely"
  \* Retired (lane K5, 2026-12-01): F:305 leaves an owner body no held switch, so these controls do not act (ARB3
  \* verdict, Q5; RT3, Q7). It was:
  \* /\ Mutation \notin {"heldSwitchForSignedValues", "heldReducerPrice"}
  \* /\ ~(Mutation = "varExitOnly" /\ exit = "method")

\* Added by the ca-canary merge of 2026-12-01 (lane K5, part 1): H1 and H4 (held_switch, which lane F305 removed,
\* DR-146) with its condition before that change. A value with a holder that differs from the context runs in
\* held_reducer(holder), unless rule (a') applies. H3 runs a matched part at the var exit, so it takes the same switch.
TodaySwitch(it, f, exit) ==
  /\ it.holder \in Parties
  /\ it.holder # ContextPayer(f)
  /\ ~SignedNoSwitch(it, exit)

\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 1; F:305; the ARB3 verdict of 2026-12-01, Q5): an owner
\* body (context (a)) makes no held switch, because received data runs under the continuation's membrane. The control
\* "ruleH" restores the removed switch there. A system body (contexts (c) and (d)) kept that switch in part 1. The
\* control "bodyOwnerPaysHeld" is retired, because it is now the positive rule. It was:
\* \* H1 and H4 (held_switch): a value with a holder that differs from the context runs in held_reducer(holder), unless
\* \* rule (a') applies. Control "bodyOwnerPaysHeld" makes no switch in an owner body.
\* Switched(it, f, exit) ==
\*   /\ it.holder \in Parties
\*   /\ it.holder # ContextPayer(f)
\*   /\ ~(Mutation = "bodyOwnerPaysHeld" /\ f.kind = "owner")
\*   /\ ~SignedNoSwitch(it, exit)
\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2): the switch of a system body (contexts (c) and (d)) is
\* retired, so the switch acts under the control "ruleH" only, in every body. Control "literalForSender" also switches a
\* literal that takes the sender of the matched value as its holder (MatchLiteral). The clause was:
\*   /\ \/ f.kind = "system"
\*      \/ Mutation = "ruleH"
\* Retired (lane K5, part 2, 2026-12-01): a body without a seal record has no authority (F:308) and its work is charged
\* to the firing deployment (F:267); the ARB3 verdict of 2026-12-01 (Q3, changes 1, 2 and 4) and the RT3 verdict of
\* 2026-12-01 (Q1 (3), Q4).
Switched(it, f, exit) ==
  /\ TodaySwitch(it, f, exit)
  /\ \/ Mutation = "ruleH"
     \/ Mutation = "literalForSender" /\ it.path = "literal"

\* Added by the ca-canary merge of 2026-12-01 (lane K5, part 1): path 2 (eval_cost_signed_term). A later firing runs a
\* held term in held_reducer(holder) when the holder differs from the context. Only H2 writes a held term (StoreNested):
\* a system body as before, and an owner body only under the control "heldTerm".
\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2): no body writes a held term, so a held term runs only
\* under the control "heldTerm" (ARB3's change 3, as RT3, Q4, restates it, deletes the held-term branch).
HeldTermRun(it, f) ==
  /\ it.path = "stored"
  /\ it.holder \in Parties
  /\ it.holder # ContextPayer(f)

\* Added by the ca-canary merge of 2026-12-01 (lane K5, part 1): a run in held_reducer(holder), after a held switch or
\* for a held term. In a system body it is the held switch of before, because a stored value never takes rule (a').
\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2): a held run happens only under the controls "ruleH",
\* "heldTerm" and "literalForSender", in every body.
HeldRun(it, f, exit) == Switched(it, f, exit) \/ HeldTermRun(it, f)

\* The context that runs the value: held_reducer(holder) after a switch, else the body context.
\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 1): held_reducer(holder) for a held run (HeldRun).
\* It was:
\* RunContext(it, f, exit) == IF Switched(it, f, exit) THEN HeldContext(it.holder, f) ELSE f
\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2): without a held run, a value runs in the context of a
\* held process (HeldProcessContext), which is the body context except under the control "heldOutsideResidue". It was:
\* RunContext(it, f, exit) == IF HeldRun(it, f, exit) THEN HeldContext(it.holder, f) ELSE f
RunContext(it, f, exit) == IF HeldRun(it, f, exit) THEN HeldContext(it.holder, f) ELSE HeldProcessContext(f)

\* The context whose membrane checks a wallet seal (check_region_signature): the context that runs the value.
\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 1; F:305, F:306; the ARB3 verdict of 2026-12-01, Q5;
\* RT3, Q7): control "checkAgainstWriter" checks the seal against the deployment that wrote the value, its author, and
\* not against the running membrane. Control "heldReducerPrice" is retired: F:305 leaves an owner body no held switch,
\* so it does not act. It was:
\* \* The context whose membrane checks a wallet seal (check_region_signature): the context that runs the value. Control
\* \* "heldReducerPrice" checks the membrane of the body context inside the held reducer.
\* CheckContext(it, f, exit) == IF Mutation = "heldReducerPrice" THEN f ELSE RunContext(it, f, exit)
CheckContext(it, f, exit) ==
  IF Mutation = "checkAgainstWriter" THEN HeldContext(it.val.author, f) ELSE RunContext(it, f, exit)

\* A wallet seal is admitted when its wallet is in the membrane of the checking context. A value without a wallet seal
\* has no seal to check.
\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2; F:308): a bare stack is admitted when the context that
\* runs it has a payer for it (StackHasPayer). Every other value without a wallet seal is admitted. It was:
\* Admitted(it, f, exit) == WalletSealed(it.val) => it.val.seal \in Membrane(CheckContext(it, f, exit))
Admitted(it, f, exit) ==
  /\ WalletSealed(it.val) => it.val.seal \in Membrane(CheckContext(it, f, exit))
  /\ it.val.seal = BareStack => StackHasPayer(RunContext(it, f, exit))

\* Changed by the ca-canary merge of 2026-11-30 (R-19): the payer, the price and the charge take the item and the exit.
\* A value without a wallet seal is charged as before: Switched and RunContext give the same payer and price as the
\* conditions below. An admitted wallet seal charges its wallet at the region price of the context that runs it, and
\* a refused one charges no one (NoOne at price 0). A charge of a value without a wallet seal records what it recorded
\* before, and the seal and the shape of the value, so the behaviors of Rule H keep their states. A charge of a value
\* with a wallet seal records what the seal invariants read: the seal, the shape, the path, the body and the exit of the
\* run, the signers, the membrane and the region price of the running context, whether the seal is admitted, and the
\* payer and the price. It was:
\* \* H1 and H4: a value with a holder that differs from the context runs in
\* \* held_reducer(holder), at the holder's price. Otherwise the context pays.
\* ActualPayer(holder, f) ==
\*   IF holder \in Parties /\ holder # ContextPayer(f)
\*   THEN IF Mutation = "bodyOwnerPaysHeld" /\ f.kind = "owner"
\*        THEN ContextPayer(f)
\*        ELSE holder
\*   ELSE ContextPayer(f)
\*
\* ActualPrice(holder, f) ==
\*   IF holder \in Parties /\ holder # ContextPayer(f)
\*      /\ ~(Mutation = "bodyOwnerPaysHeld" /\ f.kind = "owner")
\*   THEN IF Mutation = "contextPrice" THEN Price[ContextPayer(f)] ELSE Price[holder]
\*   ELSE Price[ContextPayer(f)]
\*
\* Charge(kind, v, holder, f) ==
\*   [kind |-> kind, author |-> v.author, traced |-> v.traced,
\*    expected |-> ExpectedPayer(v, f),
\*    payer |-> ActualPayer(holder, f), price |-> ActualPrice(holder, f)]
\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2; F:308): a refused bare stack charges no one. It was:
\*   ELSE ContextPayer(RunContext(it, f, exit))
ActualPayer(it, f, exit) ==
  IF WalletSealed(it.val)
  THEN IF Admitted(it, f, exit) THEN it.val.seal ELSE NoOne
  ELSE IF Admitted(it, f, exit) THEN ContextPayer(RunContext(it, f, exit)) ELSE NoOne

\* Added by the ca-canary merge of 2026-12-01 (lane K5, part 1; RT3, Q7): the sender of a received value, which the
\* controls "senderPrice" and "sealAtSenderPrice" read: the holder of its datum (the deployment whose datum brought
\* it), else its author, else the payer of the running context.
SenderOf(it, f) ==
  IF it.holder \in Parties THEN it.holder
  ELSE IF it.val.author \in Parties THEN it.val.author
  ELSE ContextPayer(f)

\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 1; F:524; RT3, Q7): control "contextPrice" prices every
\* held run (HeldRun) at the context price, control "sealAtSenderPrice" charges an admitted seal at the price of the
\* sender of its value, and control "senderPrice" charges a received value without a wallet seal at the price of its
\* sender. It was:
\*   THEN IF Admitted(it, f, exit) THEN RegionPrice(RunContext(it, f, exit)) ELSE 0
\*   ELSE IF Switched(it, f, exit) /\ Mutation = "contextPrice"
\*        THEN Price[ContextPayer(f)]
\*        ELSE RegionPrice(RunContext(it, f, exit))
\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2; F:308): a refused bare stack is charged at price 0, as
\* a refused seal is: the line "ELSE IF ~Admitted(it, f, exit) THEN 0" is added. The rest is unchanged.
ActualPrice(it, f, exit) ==
  IF WalletSealed(it.val)
  THEN IF Admitted(it, f, exit)
       THEN IF Mutation = "sealAtSenderPrice" THEN Price[SenderOf(it, f)] ELSE RegionPrice(RunContext(it, f, exit))
       ELSE 0
  ELSE IF ~Admitted(it, f, exit) THEN 0
  \* Retired (lane K5, part 2, 2026-12-01): control "contextPrice" does not act (TLC finds no error on all invariants,
  \* with the states of the rule): it priced a held run of a system body, and no held run is left there. It was:
  \* ELSE IF HeldRun(it, f, exit) /\ Mutation = "contextPrice"
  \*      THEN Price[ContextPayer(f)]
  \*      ELSE IF Mutation = "senderPrice" /\ it.path # "literal"
  \*           THEN Price[SenderOf(it, f)]
  \*           ELSE RegionPrice(RunContext(it, f, exit))
  ELSE IF Mutation = "senderPrice" /\ it.path # "literal"
       THEN Price[SenderOf(it, f)]
       ELSE RegionPrice(RunContext(it, f, exit))

\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 1): a charge of a value without a wallet seal also
\* records the path of the value, the body that runs it, the owner of that body (NoOne in a system body), the region
\* price of the running context, and the expected payer of a system body (SystemBodyExpectedPayer, contexts (c) and
\* (d)). ExpectedPayer is now the payer of the running context. It was:
\*   ELSE [kind |-> kind, author |-> it.val.author, traced |-> it.val.traced,
\*         seal |-> it.val.seal, shape |-> it.val.shape,
\*         expected |-> ExpectedPayer(it.val, f),
\*         payer |-> ActualPayer(it, f, exit), price |-> ActualPrice(it, f, exit)]
\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2; F:267, F:308): a charge records the firing deployment
\* of a system body (FirerOf), a charge of a value with a wallet seal records the author of the value (the route of
\* RT3's trap reads it), a charge of a value without a wallet seal records whether it is admitted (a bare stack may be
\* refused), and the expected payer of a system body (SystemBodyExpectedPayer) is retired. It was:
\* Charge(kind, it, f, exit) ==
\*   IF WalletSealed(it.val)
\*   THEN [kind |-> kind, seal |-> it.val.seal, shape |-> it.val.shape, path |-> it.path, body |-> f.kind, exit |-> exit,
\*         signers |-> Signers(f), membrane |-> Membrane(f), ownerPrice |-> RegionPrice(f),
\*         admitted |-> Admitted(it, f, exit),
\*         payer |-> ActualPayer(it, f, exit), price |-> ActualPrice(it, f, exit)]
\*   ELSE [kind |-> kind, author |-> it.val.author, traced |-> it.val.traced,
\*         seal |-> it.val.seal, shape |-> it.val.shape, path |-> it.path, body |-> f.kind,
\*         owner |-> IF f.kind = "owner" THEN f.party ELSE NoOne,
\*         expected |-> ExpectedPayer(it.val, f), systemExpected |-> SystemBodyExpectedPayer(it.val, f),
\*         regionPrice |-> RegionPrice(f),
\*         payer |-> ActualPayer(it, f, exit), price |-> ActualPrice(it, f, exit)]
Charge(kind, it, f, exit) ==
  IF WalletSealed(it.val)
  THEN [kind |-> kind, seal |-> it.val.seal, shape |-> it.val.shape, path |-> it.path, body |-> f.kind, exit |-> exit,
        author |-> it.val.author, firer |-> FirerOf(f),
        signers |-> Signers(f), membrane |-> Membrane(f), ownerPrice |-> RegionPrice(f),
        admitted |-> Admitted(it, f, exit),
        payer |-> ActualPayer(it, f, exit), price |-> ActualPrice(it, f, exit)]
  ELSE [kind |-> kind, author |-> it.val.author, traced |-> it.val.traced,
        seal |-> it.val.seal, shape |-> it.val.shape, path |-> it.path, body |-> f.kind,
        owner |-> IF f.kind = "owner" THEN f.party ELSE NoOne, firer |-> FirerOf(f),
        expected |-> ExpectedPayer(it.val, f),
        regionPrice |-> RegionPrice(f), admitted |-> Admitted(it, f, exit),
        payer |-> ActualPayer(it, f, exit), price |-> ActualPrice(it, f, exit)]

\* Added by the ca-canary merge of 2026-12-01 (lane K5, part 2; F:288, F:267): the record of the stored bytes of an item
\* that a body leaves: a nested receive that it stores (StoreNested, HeldLeaves) or a datum that it sends (Resend).
\* Stored bytes are metered (F:288): the record names who pays the bytes that the meter already charges, so it adds no
\* charge. ctx is the context whose code leaves the item, and its payer pays at its price (context_signature: the
\* owner, else a recorded caller, else the running deployment). The record also says whether the item is residue (a
\* system continuation, or a datum of the system signer: no seal record of its own) and which caller it records.
\* (Corrected by the ca-canary merge of 2026-12-01, lane K5, part 3: the two citations of F:288 read F:265.)
Bytes(ctx, f, item, residue, caller) ==
  [kind |-> "bytes", item |-> item, seal |-> NoSeal, body |-> f.kind, firer |-> FirerOf(f),
   residue |-> residue, caller |-> caller,
   payer |-> ContextPayer(ctx), price |-> Price[ContextPayer(ctx)]]

\* Added by the ca-canary merge of 2026-12-01 (lane K5, part 3; F:288: "Whatever a run leaves in the tuplespace pays its
\* storage as compute."; F:305; the ARB3 verdict of 2026-12-01, Q4: "The stack runs for the owner, and its stored bytes
\* go under the owner's region."; the coordinator's ruling of 2026-12-01): the payer of the stored bytes of the deposits
\* that the mint or the payment of a stack signed only by a kind writes. The mint (mint_stacks) and the payment
\* (pay_stacks_from) build their store meter with the same authority, store_meter_authority (reduce.rs:3745-3757) of
\* that of the code that runs (reduce.rs:4085-4090 and :3956-3961), so one payer stands for the deposits of either. In
\* an owner body the bytes go under the region that the body opens, as the bytes of a send do (opened_region): the
\* owner's, at the owner's price. A system body has no owner, so they go under the region of the running deployment, the
\* firer, at its price. Control "stackBytesFallback" is the code before lane F305's fix ("It was:", reduce.rs:4079-4084
\* and :3950-3955): register_introduction falls back to the region of the running deployment, at its price, when the
\* authority has no region (accounting/mod.rs:766-770 and :881-905), in an owner body too.
StackBytesPayer(f) ==
  IF f.kind = "owner" /\ Mutation # "stackBytesFallback" THEN f.party ELSE f.deploy

\* Added by the ca-canary merge of 2026-12-01 (lane K5, part 3; F:288): the record of the stored bytes of the deposits
\* of a stack signed only by a kind that a body runs (item "deposit"). It records the owner of the body (NoOne in a
\* system body), which the claim of an owner body reads, and the payer at its price (StackBytesPayer). A deposit has the
\* region of its payer, not the residue seal, so it is not residue, and it records no caller.
StackBytes(f) ==
  [kind |-> "bytes", item |-> "deposit", seal |-> NoSeal, body |-> f.kind,
   owner |-> IF f.kind = "owner" THEN f.party ELSE NoOne, firer |-> FirerOf(f),
   residue |-> FALSE, caller |-> NoOne,
   payer |-> StackBytesPayer(f), price |-> Price[StackBytesPayer(f)]]

\* Added by the ca-canary merge of 2026-12-01 (lane K5, part 3; F:288, F:305): the records of a run of the value of item
\* it: its charge, and for a stack signed only by a kind the record of the stored bytes of its deposits (StackBytes).
\* The model admits every run of such a stack (Admitted), so every run of one records its deposits.
RunRecords(it, f, exit) ==
  {Charge("held", it, f, exit)} \cup (IF it.val.seal = KindSeal THEN {StackBytes(f)} ELSE {})

-----------------------------------------------------------------------------
(* The behavior.                                                           *)

Init ==
  /\ pool = InitialData
  /\ conts = InitialConts
  /\ frame = NoFrame
  /\ charges = {}
  /\ steps = 0

\* H0 and H6: one or two data fire the continuation k in deployment dep.
\* Each captured value takes the holder of its datum. A nested continuation
\* adds its stored value with the holder of its held term.
\* Changed by the ca-canary merge of 2026-11-30 (R-19): the items are made by Item, which records the path of a value
\* with a wallet seal: "datum" for a value of a fired datum (path 1) and "stored" for the stored value of a nested
\* continuation (path 2, a held term when it has a holder). It was:
\*   /\ LET captured ==
\*            UNION {{[val |-> v, holder |-> DatumHolder(d)] : v \in d.vals} : d \in ds}
\*          storedItem == IF k.stored.code
\*                        THEN {[val |-> k.stored, holder |-> k.holder]}
\*                        ELSE {}
Fire(ds, k, dep) ==
  /\ ~frame.active
  /\ steps < MaxSteps
  /\ pool' = pool \ ds
  /\ conts' = IF k.persistent THEN conts ELSE conts \ {k}
  /\ LET captured ==
           UNION {{Item(v, DatumHolder(d), "datum") : v \in d.vals} : d \in ds}
         storedItem == IF k.stored.code
                       THEN {Item(k.stored, k.holder, "stored")}
                       ELSE {}
         \* Retired (lane K5, part 2, 2026-12-01): a body without a seal record has no authority (F:308) and its work is
         \* charged to the firing deployment (F:267); the ARB3 verdict of 2026-12-01 (Q3, changes 1, 2 and 4) and the
         \* RT3 verdict of 2026-12-01 (Q1 (3), Q4). A system body records no caller (H6); control "systemCaller"
         \* restores the removed caller. It was:
         \* party == IF k.kind = "owner" THEN k.party ELSE SystemCaller(k, ds)
         party == IF k.kind = "owner" THEN k.party
                  ELSE IF Mutation = "systemCaller" THEN SystemCaller(k, ds)
                  ELSE NoOne
     IN frame' = [active |-> TRUE, kind |-> k.kind, party |-> party,
                  deploy |-> dep, items |-> captured \cup storedItem]
  /\ steps' = steps + 1
  /\ UNCHANGED charges

\* The body step ends the firing.
EndBody == frame' = NoFrame /\ steps' = steps + 1

\* H1 and H4: run a captured value as a process.
\* Changed by the ca-canary merge of 2026-11-30 (R-19): the run takes the exit that runs the value. It was:
\* RunHeld(it) ==
\*   /\ frame.active
\*   /\ it \in frame.items
\*   /\ it.val.code
\*   /\ charges' = charges \cup {Charge("held", it.val, it.holder, frame)}
\*   /\ EndBody
\*   /\ UNCHANGED <<pool, conts>>
\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 3; F:288, F:305; the ARB3 verdict of 2026-12-01, Q4): a
\* run of a stack signed only by a kind also records the payer of the stored bytes of its deposits (RunRecords). It was:
\*   /\ charges' = charges \cup {Charge("held", it, frame, exit)}
RunHeld(it, exit) ==
  /\ frame.active
  /\ it \in frame.items
  /\ it.val.code
  /\ charges' = charges \cup RunRecords(it, frame, exit)
  /\ EndBody
  /\ UNCHANGED <<pool, conts>>

\* H2: store a nested receive whose body uses the value of item it. The value is stored bare, with no held term. Under
\* the control "heldTerm" (the removed H2) it is wrapped in a held term when it is code with a holder, and the future is
\* a system seal or the holder differs from the future signature.
\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2): no body writes a held term, and the control
\* "dropClientCaller" is retired (see the body). The comment was:
\* \* H2: store a nested receive whose body uses the value of item it. The
\* \* value is wrapped in a held term when it is code with a holder, and the
\* \* future is a system seal or the holder differs from the future signature.
\* \* Control "dropClientCaller": a system body records no holder and no caller
\* \* that is the running deployment, as S3's client filter did. A client that
\* \* calls a system body such as Either's "map2 <-" then loses its code's
\* \* provenance, and the party that later feeds the stored chain pays (C8).
\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 1; F:305, F:256, F:264; the ARB3 verdict of 2026-12-01,
\* Q1 (e) and Q5): an owner body stores the bare value, so a later firing (context (e)) runs it under the stored seal,
\* which is the owner's. Control "heldTerm" restores the removed held term there. A system body wrapped as before in
\* part 1 (contexts (c) and (d)). It was:
\*          wrap == /\ it.val.code
\*                  /\ it.holder \in Parties
\*                  /\ (FutureIsSystem(frame) \/ it.holder # frame.party)
\*                  /\ Mutation # "unwrappedStore"
\*                  /\ ~dropped(it.holder)
\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2; F:288, F:267): a system body wraps no held use (the
\* wrap of contexts (c) and (d) is retired), so only the control "heldTerm" writes a held term. A system body stores a
\* residue item: a system continuation that records the caller of the body, and a system body has none (Fire), so the
\* item records no caller. The step records who pays the stored bytes of the item (Bytes). It was:
\*                  /\ (frame.kind = "system" \/ Mutation = "heldTerm")
\*     ...
\*      IN conts' = conts \cup
\*                    {Cont(frame.kind, party, FALSE, it.val,
\*                          IF wrap THEN it.holder ELSE NoOne)}
\*   /\ EndBody
\*   /\ UNCHANGED <<pool, charges>>
\* Retired (lane K5, part 2, 2026-12-01): a body without a seal record has no authority (F:308) and its work is charged
\* to the firing deployment (F:267); the ARB3 verdict of 2026-12-01 (Q3, changes 1, 2 and 4) and the RT3 verdict of
\* 2026-12-01 (Q1 (3), Q4). The clause "frame.kind = "system"" of the wrap.
StoreNested(it) ==
  /\ frame.active
  /\ it \in frame.items
  \* Retired (lane K5, part 2, 2026-12-01): controls "dropClientCaller" and "unwrappedStore" do not act (TLC finds no
  \* error on all invariants, with the states of the rule): no body wraps a held use for them to drop or unwrap, and a
  \* system body records no caller. The definitions were:
  \* /\ LET dropped(x) == /\ Mutation = "dropClientCaller"
  \*                      /\ frame.kind = "system"
  \*                      /\ x = frame.deploy
  \*        wrap == /\ it.val.code
  \*                /\ it.holder \in Parties
  \*                /\ (FutureIsSystem(frame) \/ it.holder # frame.party)
  \*                /\ Mutation # "unwrappedStore"
  \*                /\ ~dropped(it.holder)
  \*                /\ Mutation = "heldTerm"
  \*        caller == IF frame.kind = "system" /\ ~dropped(frame.party)
  \*                  THEN frame.party ELSE NoOne
  /\ LET wrap == /\ it.val.code
                 /\ it.holder \in Parties
                 /\ (FutureIsSystem(frame) \/ it.holder # frame.party)
                 /\ Mutation = "heldTerm"
         caller == IF frame.kind = "system" THEN frame.party ELSE NoOne
         party == IF frame.kind = "owner" THEN frame.party ELSE caller
     IN /\ conts' = conts \cup
                      {Cont(frame.kind, party, FALSE, it.val,
                            IF wrap THEN it.holder ELSE NoOne)}
        /\ charges' = charges \cup {Bytes(frame, frame, "continuation", frame.kind = "system", caller)}
  /\ EndBody
  /\ UNCHANGED pool

\* Added by the ca-canary merge of 2026-12-01 (lane K5, part 2; F:267, F:308; the ARB3 verdict of 2026-12-01, change 2
\* and output 7: "items that a held process leaves in a system body are R, not P"; the RT3 verdict of 2026-12-01, Q1
\* (3)): a system body runs a captured value as a process (a held process), and the process leaves a receive of its own
\* whose body is the value (the leftover of RT3's trap: `for (_ <- @"trap") { ... }`). The process runs in residue mode
\* (HeldProcessContext), so the receive is a residue item: a system continuation with the caller of the body, which is
\* none, and its later firing is a system body (dispatch.rs: system_body = is_system_seal). Control "heldOutsideResidue"
\* (the removed held_process_reducer) stores it under the payer region P of ResidueOwner, a continuation with a seal
\* record, so a later firing runs it for that owner, with that owner's authority (DR-101 item 5).
HeldLeaves(it) ==
  /\ frame.active
  /\ frame.kind = "system"
  /\ it \in frame.items
  /\ it.val.code
  /\ LET ctx == HeldProcessContext(frame)
         residue == ctx.kind = "system"
         caller == IF residue THEN frame.party ELSE NoOne
         k == IF residue
              THEN Cont("system", caller, FALSE, it.val, NoOne)
              ELSE Cont("owner", ctx.party, FALSE, it.val, NoOne)
     IN /\ conts' = conts \cup {k}
        /\ charges' = charges \cup {Bytes(ctx, frame, "continuation", residue, caller)}
  /\ EndBody
  /\ UNCHANGED pool

\* H5: send the values of the items S in a new datum, which records no caller and keeps every value as it is. Under the
\* control "resendCaller" (the removed H5) each code item with a holder gives that holder, a code item without one makes
\* the datum mixed, and code-free items are neutral.
\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2; the coordinator's message of 2026-12-01 on H5; the
\* ARB3 verdict of 2026-12-01, change 1 and output 7): no datum records a caller, and the ghost is retired (see the
\* body). The comment was:
\* \* H5: send the values of the items S in a new datum. Each code item with a
\* \* holder gives that holder, and a code item without one makes the datum
\* \* mixed. Code-free items are neutral.
\* \* The ghost follows the correct rule, whatever the Mutation:
\* \*   - a recorded holder keeps every value as it is;
\* \*   - a mixed datum that the rule leaves without a holder (the Unit
\* \*     sentinel of an owner body, or no caller in a system body) loses the
\* \*     provenance of its code, so the runner pays (D1);
\* \*   - an owner body that records nothing becomes the holder of its datum
\* \*     (the signer). Code that had no holder is then the forwarder's
\* \*     responsibility (D13).
Resend(S) ==
  /\ frame.active
  /\ S # {}
  /\ S \subseteq frame.items
  /\ Cardinality(S) <= 2
  /\ LET codeItems == {it \in S : it.val.code}
         holders == {it.holder : it \in codeItems} \ {NoOne}
         mixed == (\E it \in codeItems : it.holder = NoOne) \/ Cardinality(holders) >= 2
         agreed == IF Cardinality(holders) = 1 THEN CHOOSE x \in holders : TRUE ELSE NoOne
         foreignCode == \E it \in codeItems : it.holder \in Parties /\ it.holder # frame.party
         \* The caller that the rule records, without a mutation.
         ruleCaller ==
           IF frame.kind = "owner"
           THEN IF ~mixed /\ agreed \in Parties /\ agreed # frame.party THEN agreed
                ELSE IF mixed /\ foreignCode THEN UnitSentinel
                ELSE NoOne
           ELSE IF codeItems = {} THEN frame.party
                ELSE IF ~mixed THEN agreed
                ELSE NoOne
         \* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2; the coordinator's message of 2026-12-01 on
         \* H5; the ARB3 verdict of 2026-12-01, change 1 and output 7): no body records a caller on a datum that it
         \* sends, so the datum records none. Control "resendCaller" records ruleCaller, the removed H5. It was:
         \* caller ==
         \*   IF Mutation = "signerOnMixedForward" /\ frame.kind = "owner"
         \*      /\ ruleCaller = UnitSentinel
         \*   THEN NoOne
         \*   ELSE IF Mutation = "bodyCallerOnMixedDatum" /\ frame.kind = "system"
         \*           /\ codeItems # {} /\ mixed
         \*   THEN frame.party
         \*   ELSE ruleCaller
         \* Retired (lane K5, part 2, 2026-12-01): controls "signerOnMixedForward" and "bodyCallerOnMixedDatum" do not
         \* act (TLC finds no error on all invariants, with the states of the rule): no datum records a caller, and a
         \* system body has none to give. The definition was:
         \* caller ==
         \*   IF Mutation = "resendCaller" THEN ruleCaller
         \*   ELSE IF Mutation = "signerOnMixedForward" /\ frame.kind = "owner"
         \*           /\ ruleCaller = UnitSentinel
         \*   THEN NoOne
         \*   ELSE IF Mutation = "bodyCallerOnMixedDatum" /\ frame.kind = "system"
         \*           /\ codeItems # {} /\ mixed
         \*   THEN frame.party
         \*   ELSE NoOne
         caller == IF Mutation = "resendCaller" THEN ruleCaller ELSE NoOne
         \* Retired (lane K5, part 2, 2026-12-01): a body without a seal record has no authority (F:308) and its work
         \* is charged to the firing deployment (F:267); the ARB3 verdict of 2026-12-01 (Q3, changes 1, 2 and 4) and
         \* the RT3 verdict of 2026-12-01 (Q1 (3), Q4). The ghost followed the expected payer of Rule H (D1, D13),
         \* which no claim reads now, so a datum keeps its values as they are. It was:
         \* lost == codeItems # {} /\ ruleCaller \in {UnitSentinel, NoOne}
         \*           /\ (frame.kind = "system" \/ ruleCaller = UnitSentinel)
         \* takenOver == frame.kind = "owner" /\ ruleCaller = NoOne
         \* \* Changed by the ca-canary merge of 2026-11-30 (R-19): the ghost keeps the seal and the shape of the value.
         \* \* For a value without a seal it gives the values of before. It was:
         \* \* Ghost(it) ==
         \* \*   IF ~it.val.code THEN it.val
         \* \*   ELSE IF lost THEN Value(it.val.author, TRUE, FALSE)
         \* \*   ELSE IF takenOver /\ it.holder = NoOne THEN Value(frame.party, TRUE, TRUE)
         \* \*   ELSE it.val
         \* Ghost(it) ==
         \*   IF ~it.val.code THEN it.val
         \*   ELSE IF lost THEN [it.val EXCEPT !.traced = FALSE]
         \*   ELSE IF takenOver /\ it.holder = NoOne THEN [it.val EXCEPT !.author = frame.party, !.traced = TRUE]
         \*   ELSE it.val
         \* vals == {Ghost(it) : it \in S}
         vals == {it.val : it \in S}
         signer == IF frame.kind = "owner" THEN frame.party ELSE Sys
     \* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2; F:288, F:267): the step records who pays the
     \* stored bytes of the datum (Bytes). A datum of a system body is residue (the system signer). It was:
     \* IN pool' = pool \cup {Datum(vals, signer, caller)}
     \*   /\ EndBody
     \*   /\ UNCHANGED <<conts, charges>>
     IN /\ pool' = pool \cup {Datum(vals, signer, caller)}
        /\ charges' = charges \cup {Bytes(frame, frame, "datum", frame.kind = "system", caller)}
  /\ EndBody
  /\ UNCHANGED conts

\* H3: match a captured value. Its parts keep the holder of the value, and
\* the matched part runs.
\* Changed by the ca-canary merge of 2026-11-30 (R-19): the matched part is bound to a variable and runs at the var
\* exit. It was:
\*   /\ charges' = charges \cup {Charge("held", it.val, it.holder, frame)}
\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 3; F:288, F:305; the ARB3 verdict of 2026-12-01, Q4): a
\* matched stack signed only by a kind also records the payer of the stored bytes of its deposits (RunRecords). It was:
\*   /\ charges' = charges \cup {Charge("held", it, frame, "var")}
MatchHeld(it) ==
  /\ frame.active
  /\ it \in frame.items
  /\ it.val.code
  /\ charges' = charges \cup RunRecords(it, frame, "var")
  /\ EndBody
  /\ UNCHANGED <<pool, conts>>

\* H3: match a literal of an owner body. The literal is the owner's code and
\* has no holder, so the matched part runs for the owner.
\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 1; F:305; the ARB3 verdict of 2026-12-01, Q5; RT3, Q7):
\* control "literalHolder" is retired (see the body). It was: "Control "literalHolder" gives the literal the holder of
\* the captured value it."
\* Changed by the ca-canary merge of 2026-11-30 (R-19): the charge takes the literal as an item. It was:
\*      IN charges' = charges \cup {Charge("literal", literal, holder, frame)}
MatchLiteral(it) ==
  /\ frame.active
  /\ frame.kind = "owner"
  /\ it \in frame.items
  \* Retired (lane K5, 2026-12-01): F:305 leaves an owner body no held switch, so control "literalHolder" does not act
  \* (ARB3 verdict, Q5; RT3, Q7). The literal has no holder. It was:
  \* /\ LET literal == Value(frame.party, TRUE, TRUE)
  \*        holder == IF Mutation = "literalHolder" THEN it.holder ELSE NoOne
  \*    IN charges' = charges \cup
  \*                    {Charge("literal", Item(literal, holder, "literal"), frame, "var")}
  \* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2; the coordinator's message of 2026-12-01 on
  \* NoLaundering): control "literalForSender" mutates the literal path of the new rule. The literal takes the sender
  \* of the matched value as its holder, and Switched runs it for that holder, so the sender pays for the owner's code.
  \* It was:
  \* /\ LET literal == Value(frame.party, TRUE, TRUE)
  \*    IN charges' = charges \cup
  \*                    {Charge("literal", Item(literal, NoOne, "literal"), frame, "var")}
  /\ LET literal == Value(frame.party, TRUE, TRUE)
         holder == IF Mutation = "literalForSender" THEN SenderOf(it, frame) ELSE NoOne
     IN charges' = charges \cup
                     {Charge("literal", Item(literal, holder, "literal"), frame, "var")}
  /\ EndBody
  /\ UNCHANGED <<pool, conts>>

\* Changed by the ca-canary merge of 2026-11-30 (R-19): RunHeld takes an exit. It was:
\*   \/ \E it \in frame.items : RunHeld(it)
\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2): HeldLeaves is added.
Next ==
  \/ \E ds \in SUBSET pool, k \in conts, dep \in Parties :
       /\ ds # {}
       /\ Cardinality(ds) <= 2
       /\ Fire(ds, k, dep)
  \/ \E it \in frame.items, exit \in Exits : RunHeld(it, exit)
  \/ \E it \in frame.items : StoreNested(it)
  \/ \E it \in frame.items : HeldLeaves(it)
  \/ \E S \in SUBSET frame.items : Resend(S)
  \/ \E it \in frame.items : MatchHeld(it)
  \/ \E it \in frame.items : MatchLiteral(it)

Spec == Init /\ [][Next]_vars

-----------------------------------------------------------------------------
(* Invariants.                                                             *)

\* Changed by the ca-canary merge of 2026-11-30 (R-19): a charge also records the seal and the shape of its value. A
\* charge of a value without a wallet seal keeps the types of before. A charge of a value with a wallet seal records
\* the path, the body and the exit of the run and whether the seal is admitted, and charges the wallet of an admitted
\* seal, or no one (NoOne at price 0) for a refused seal. It was:
\* TypeOK ==
\*   /\ steps \in 0..MaxSteps
\*   /\ frame.active \in BOOLEAN
\*   /\ \A c \in charges :
\*        /\ c.kind \in {"held", "literal"}
\*        /\ c.payer \in Parties
\*        /\ c.price \in {Price[p] : p \in Parties}
\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 1): a charge of a value without a wallet seal also
\* records the path, the body, the owner of the body, the two expected payers and the region price of the running
\* context. It was:
\*          ELSE /\ c.payer \in Parties
\*               /\ c.price \in {Price[p] : p \in Parties}
\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2): a charge records the firing deployment of a system
\* body, a charge of a value without a wallet seal records whether it is admitted, and a refused bare stack charges no
\* one at price 0. The expected payer of a system body (systemExpected) is retired, and the records of stored bytes
\* (kind "bytes") are added. It was:
\* TypeOK ==
\*   /\ steps \in 0..MaxSteps
\*   /\ frame.active \in BOOLEAN
\*   /\ \A c \in charges :
\*        /\ c.kind \in {"held", "literal"}
\*        /\ c.seal \in Seals
\*        /\ c.shape \in Shapes
\*        /\ IF c.seal \in Wallets
\*           THEN /\ c.path \in {"datum", "stored"}
\*                /\ c.body \in {"owner", "system"}
\*                /\ c.exit \in Exits
\*                /\ c.admitted \in BOOLEAN
\*                /\ c.payer \in Wallets \cup {NoOne}
\*                /\ c.price \in {0} \cup {Price[p] : p \in Parties}
\*           ELSE /\ c.path \in {"datum", "stored", "literal"}
\*                /\ c.body \in {"owner", "system"}
\*                /\ c.owner \in Parties \cup {NoOne}
\*                /\ c.expected \in Parties
\*                /\ c.systemExpected \in Parties
\*                /\ c.regionPrice \in {Price[p] : p \in Parties}
\*                /\ c.payer \in Parties
\*                /\ c.price \in {Price[p] : p \in Parties}
\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 3; F:288): the record of the stored bytes of the deposits
\* of a stack signed only by a kind (item "deposit", StackBytes) is added, with the owner of its body. The line was:
\*       THEN /\ c.item \in {"continuation", "datum"}
TypeOK ==
  /\ steps \in 0..MaxSteps
  /\ frame.active \in BOOLEAN
  /\ \A c \in charges :
       IF c.kind = "bytes"
       THEN /\ c.item \in {"continuation", "datum", "deposit"}
            /\ c.item = "deposit" => c.owner \in Parties \cup {NoOne}
            /\ c.seal = NoSeal
            /\ c.body \in {"owner", "system"}
            /\ c.firer \in Parties \cup {NoOne}
            /\ c.residue \in BOOLEAN
            /\ c.caller \in Parties \cup {NoOne, UnitSentinel}
            /\ c.payer \in Parties
            /\ c.price \in {Price[p] : p \in Parties}
       ELSE /\ c.kind \in {"held", "literal"}
            /\ c.seal \in Seals
            /\ c.shape \in Shapes
            /\ c.firer \in Parties \cup {NoOne}
            /\ IF c.seal \in Wallets
               THEN /\ c.path \in {"datum", "stored"}
                    /\ c.body \in {"owner", "system"}
                    /\ c.exit \in Exits
                    /\ c.author \in Parties
                    /\ c.admitted \in BOOLEAN
                    /\ c.payer \in Wallets \cup {NoOne}
                    /\ c.price \in {0} \cup {Price[p] : p \in Parties}
               ELSE /\ c.path \in {"datum", "stored", "literal"}
                    /\ c.body \in {"owner", "system"}
                    /\ c.owner \in Parties \cup {NoOne}
                    /\ c.expected \in Parties
                    /\ c.regionPrice \in {Price[p] : p \in Parties}
                    /\ c.admitted \in BOOLEAN
                    /\ IF c.seal = BareStack
                       THEN /\ c.payer \in Parties \cup {NoOne}
                            /\ c.price \in {0} \cup {Price[p] : p \in Parties}
                       ELSE /\ c.admitted
                            /\ c.payer \in Parties
                            /\ c.price \in {Price[p] : p \in Parties}

\* Every run of a received value charges its author, or the runner when a
\* mixed forward lost the provenance (D1).
\* Changed by the ca-canary merge of 2026-11-30 (R-19): the invariant claims the runs of values without a wallet seal.
\* It was:
\* ChargedToHolder ==
\*   \A c \in charges : c.kind = "held" => c.payer = c.expected
\* Retired (lane K5, 2026-12-01): F:305 runs received data under the continuation's membrane (ARB3 verdict, Q5). It was:
\* ChargedToHolder ==
\*   \A c \in charges : c.kind = "held" /\ c.seal \notin Wallets => c.payer = c.expected

\* Added by the ca-canary merge of 2026-12-01 (lane K5, part 1; F:305, F:524; the ARB3 verdict of 2026-12-01, Q1 and
\* Q5): received data runs under the continuation's membrane. Every run of a received value without a wallet seal in an
\* owner body (context (a), and context (e) for a nested receive that the owner stored) charges the payer of the running
\* context (ExpectedPayer: the owner), at the region price of that context. A value with a wallet seal is admitted, and
\* then SealPaysAtOwnerPrice claims a solely signed one of path 1, or refused, and then the run charges no one. Control
\* "ruleH" (the removed held switch) violates it with the trace of probe S2, and control "senderPrice" violates its
\* price part.
\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 3; F:288, F:305; the ARB3 verdict of 2026-12-01, Q4: "The
\* stack runs for the owner, and its stored bytes go under the owner's region."): the stored bytes of the deposits of a
\* stack signed only by a kind that an owner body runs (StackBytes) go under the owner's region, at the owner's price,
\* whatever deployment fires the body. Control "stackBytesFallback" (today's code: the region of the running deployment)
\* violates that conjunct. It was:
\* ReceivedRunsUnderContinuationMembrane ==
\*   \A c \in charges :
\*     c.kind = "held" /\ c.seal \notin Wallets /\ c.body = "owner"
\*       => c.payer = c.expected /\ c.price = c.regionPrice
ReceivedRunsUnderContinuationMembrane ==
  \A c \in charges :
    /\ c.kind = "held" /\ c.seal \notin Wallets /\ c.body = "owner"
         => c.payer = c.expected /\ c.price = c.regionPrice
    /\ c.kind = "bytes" /\ c.item = "deposit" /\ c.body = "owner"
         => c.payer = c.owner /\ c.price = Price[c.owner]

\* Added by the ca-canary merge of 2026-12-01 (lane K5, part 1; F:256, F:264; the ARB3 verdict of 2026-12-01, Q1 (e) and
\* Q5): a later firing of a nested receive that an owner body stored runs under the stored seal, which is the owner's
\* (StoreNested keeps the owner as the party of the continuation, and Fire makes that party the owner of the body). So
\* the run of the value that the receive captured charges the owner of the stored seal, at that owner's recorded price,
\* and not the deployment whose send fired it, nor the sender of the value. Control "heldTerm" (the removed held term)
\* violates it.
StoredUseChargesStoredSeal ==
  \A c \in charges :
    c.kind = "held" /\ c.seal \notin Wallets /\ c.body = "owner" /\ c.path = "stored"
      => c.payer = c.owner /\ c.price = Price[c.owner]

\* Added by the ca-canary merge of 2026-12-01 (lane K5, part 1): contexts (c), a system body, and (d), residue mode, as
\* ChargedToHolder claimed them, under Rule H in part 1: every run of a received
\* value without a wallet seal in a system body charges its holder, that is, its author, or the runner when a mixed
\* forward lost the provenance (D1). Controls "unwrappedStore", "dropClientCaller", "bodyCallerOnMixedDatum" and
\* "signerOnMixedForward" violate it.
\* Retired (lane K5, part 2, 2026-12-01): a body without a seal record has no authority (F:308) and its work is charged
\* to the firing deployment (F:267); the ARB3 verdict of 2026-12-01 (Q3, changes 1, 2 and 4) and the RT3 verdict of
\* 2026-12-01 (Q1 (3), Q4). SystemWorkChargedToFirer claims these runs now. It was:
\* SystemBodyChargedToHolder ==
\*   \A c \in charges :
\*     c.kind = "held" /\ c.seal \notin Wallets /\ c.body = "system" => c.payer = c.systemExpected

\* Every run of a literal charges the owner of the body that wrote it.
\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2; the coordinator's message of 2026-12-01 on
\* NoLaundering): control "literalForSender" mutates the literal path of the new rule (a literal match target runs for
\* the sender of the matched value, as a held switch would run it) and violates it.
NoLaundering ==
  \A c \in charges : c.kind = "literal" => c.payer = c.author

\* Every charge uses the price of the context that pays: the region price of that context, which is the price of its
\* payer (F:524). Control "senderPrice" violates it in an owner body.
\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2): control "contextPrice" is retired (it does not act
\* when no held run is left in a system body). It was: "Control "contextPrice" violates it in a system body, and control
\* "senderPrice" in an owner body."
\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 1; the ARB3 verdict of 2026-12-01, Q5; RT3, Q7): the
\* reading. Under F:305 the context that pays for a received value in an owner body is the running context. It was:
\* "Every charge uses the price of the party that pays."
\* Changed by the ca-canary merge of 2026-11-30 (R-19): the invariant claims the charges of values without a wallet
\* seal. It was:
\* HolderPrice ==
\*   \A c \in charges : c.price = Price[c.payer]
\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2; F:308): a refused bare stack charges no one, at price 0
\* (a charge of any other value without a wallet seal has a party as its payer, by TypeOK, so the claim on it is
\* unchanged). The claim also covers the records of stored bytes. It was:
\* HolderPrice ==
\*   \A c \in charges : c.seal \notin Wallets => c.price = Price[c.payer]
HolderPrice ==
  \A c \in charges : c.seal \notin Wallets => c.price = (IF c.payer \in Parties THEN Price[c.payer] ELSE 0)

\* Added by the ca-canary merge of 2026-11-30 (R-19, the arbitration verdict of 2026-11-30, section 2): the runs that
\* the three seal invariants claim: a value from a datum (path 1) that is solely one signed term naming a wallet, run in
\* an owner body. A seal inside mixed held data (scenario D5), a stored held term (path 2), a value that a system body
\* runs for its caller in residue mode (path 3) and a stack signed only by a kind are outside the claims (the header
\* lists them).
\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2; the ARB3 verdict of 2026-12-01, Q4: "SealClaimed ...
\* widens to every shape, every path and every kind of body"; the coordinator's message of 2026-12-01 on D5): the claims
\* cover every run of a value with a wallet seal: a seal inside a mixed term (scenario D5, which runs inline,
\* a_seal_in_mixed_received_data_is_admitted_in_the_owner_body, body_owner.rs:2657-2701), a stored value (path 2, which
\* no held term holds now) and a system body (whose membrane holds only HeldWallet, F:308). The control "ruleH" (the
\* removed held switch) violates SealCheckedAgainstRunningMembrane with scenario D5
\* (HeldProvenanceRuleHMixedSealUnsafe.cfg). It was:
\* SealClaimed(c) ==
\*   /\ c.kind = "held"
\*   /\ c.seal \in Wallets
\*   /\ c.shape = "solely"
\*   /\ c.path = "datum"
\*   /\ c.body = "owner"
SealClaimed(c) ==
  /\ c.kind = "held"
  /\ c.seal \in Wallets

\* F:306: a solely signed value with a wallet seal is admitted exactly when that wallet is in the running membrane or is
\* held. Control "checkAgainstWriter" violates it (scenario D1 is refused).
\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 1; F:305; the ARB3 verdict of 2026-12-01, Q5; RT3, Q7):
\* the controls of the held switch are retired, and control "checkAgainstWriter" mutates the new rule. It was: "Control
\* "heldSwitchForSignedValues" violates it (scenario D1 is refused), and so does control "varExitOnly"."
SealCheckedAgainstRunningMembrane ==
  \A c \in charges : SealClaimed(c) => (c.admitted <=> c.seal \in c.membrane)

\* F:307: no run admits a seal whose wallet is neither a signer of the running context nor held. Control
\* "checkAgainstWriter" violates it (scenario D4 is admitted).
\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 1; F:305; the ARB3 verdict of 2026-12-01, Q5; RT3, Q7):
\* the control of the held switch is retired, and control "checkAgainstWriter" mutates the new rule. It was: "Control
\* "heldSwitchForSignedValues" violates it (scenario D4 is admitted)."
NoLift ==
  \A c \in charges : SealClaimed(c) /\ c.admitted => c.seal \in c.signers \cup {HeldWallet}

\* F:524: an admitted sealed run charges the wallet of the seal at the recorded price of the running owner. Control
\* "sealAtSenderPrice" violates it (scenario D6: the price of the sender).
\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 1; F:305; the ARB3 verdict of 2026-12-01, Q5; RT3, Q7):
\* the control of the held switch is retired, and control "sealAtSenderPrice" mutates the new rule. It was: "Control
\* "heldReducerPrice" violates it (scenario D6: the price of the held reducer)."
SealPaysAtOwnerPrice ==
  \A c \in charges : SealClaimed(c) /\ c.admitted => c.payer = c.seal /\ c.price = c.ownerPrice

\* Added by the ca-canary merge of 2026-12-01 (lane K5, part 2; F:308: "Code without a seal record has no authority.
\* Genesis code does not draw on its caller's wallet; the proof-of-stake contract acts through unforgeable names and
\* handles it alone holds."; the ARB3 verdict of 2026-12-01, change 4, as the RT3 verdict of 2026-12-01, Q4, restates
\* it). In a body without a seal record (a system body; its held processes run in residue mode with no owner too), a
\* seal component that names the wallet of a party is refused, a bare stack is refused, and a refused run charges no
\* one, at price 0. A seal naming an unforgeable name (HeldWallet) still passes. Controls "runningDeploymentAuthority"
\* (a system body signs with the running deployment; the trap of RT3, Q1 (3): a seal in a residue item, fired by a
\* third deployment Z, draws on Z) and "stacksUnchecked" (seals are refused, but a bare stack draws on the firer)
\* violate it, and so does control "unforgeableRefused" (3c5d4fe4c's order). The shortest counterexample of the first
\* two is a direct run of a system body (2 steps); the trap is a counterexample of 4 steps.
NoAuthorityWithoutSealRecord ==
  \A c \in charges :
    c.kind = "held" /\ c.body = "system" =>
      /\ c.seal \in Parties \cup {BareStack} => ~c.admitted /\ c.payer = NoOne /\ c.price = 0
      /\ c.seal = HeldWallet => c.admitted

\* Added by the ca-canary merge of 2026-12-01 (lane K5, part 2; the RT3 verdict of 2026-12-01, Q1 (3); the coordinator's
\* message of 2026-12-01 on the trap trace): the trap of RT3. A trap run is a later firing of a residue item (the stored
\* value of a system continuation, path "stored") by a deployment that did not write the value: D leaves code in a
\* residue item (HeldLeaves), and a later deployment Z fires it. TrapSealRefused says that such a run admits no seal
\* that names a party, and TrapStackRefused that it admits no bare stack, so the code of D never draws on Z. Both are
\* parts of NoAuthorityWithoutSealRecord, so the rule meets them. Control "runningDeploymentAuthority" violates both,
\* each with the trap as its shortest counterexample (4 steps), while its counterexample of NoAuthorityWithoutSealRecord
\* is a direct run (2 steps).
TrapRun(c) ==
  /\ c.kind = "held"
  /\ c.body = "system"
  /\ c.path = "stored"
  /\ c.author # c.firer

TrapSealRefused == \A c \in charges : TrapRun(c) /\ c.seal \in Parties => ~c.admitted

TrapStackRefused == \A c \in charges : TrapRun(c) /\ c.seal = BareStack => ~c.admitted

\* Added by the ca-canary merge of 2026-12-01 (lane K5, part 2; F:267: "When a later deployment fires it, its surface
\* and work are charged to that deployment's deployer"; F:530 (D81): "A surface with no seal record is charged to the
\* client whose run fired it."; the ARB3 verdict of 2026-12-01, changes 1 and 2, its table of contexts (c) and (d), and
\* output 7; the RT3 verdict of 2026-12-01, Q3). The work of a system body, with every held process that it runs, is
\* charged to the firing deployment at its price: each run of a value that draws on no wallet (a value with a wallet
\* seal or a bare stack is refused there, or admitted for an unforgeable name, NoAuthorityWithoutSealRecord). The stored
\* bytes of each item that a system body leaves (a nested receive that it or its held process stores, a datum that it
\* sends) are charged to the firing deployment at its price, the item is residue (R, not P), and it records no caller.
\* The later firing of a residue item is again a system body, so its work is the later firer's. Controls "systemCaller"
\* (the removed H6: the caller pays) and "heldOutsideResidue" (the removed held_process_reducer: the item that a held
\* process leaves is P of the running deployment, so a later firing charges that deployment) violate it.
\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 3; F:267, F:288; the coordinator's ruling of 2026-12-01:
\* "A system body has no owner and keeps the fallback to the firer"): the stored bytes of the deposits of a stack signed
\* only by a kind that a system body runs (StackBytes) are charged to the firer, at its price. A deposit has the region
\* of its payer, not the residue seal, so the residue part of the claim reads the other items only. The bytes conjunct
\* was:
\*     /\ c.kind = "bytes" /\ c.body = "system"
\*          => c.payer = c.firer /\ c.price = Price[c.firer] /\ c.residue /\ c.caller = NoOne
SystemWorkChargedToFirer ==
  \A c \in charges :
    /\ c.kind = "held" /\ c.body = "system" /\ c.seal \notin Wallets \cup {BareStack}
         => c.payer = c.firer /\ c.price = Price[c.firer]
    /\ c.kind = "bytes" /\ c.body = "system" /\ c.item # "deposit"
         => c.payer = c.firer /\ c.price = Price[c.firer] /\ c.residue /\ c.caller = NoOne
    /\ c.kind = "bytes" /\ c.body = "system" /\ c.item = "deposit"
         => c.payer = c.firer /\ c.price = Price[c.firer]

\* Added by the ca-canary merge of 2026-12-01 (lane K5, part 2; the coordinator's message of 2026-12-01 on H5: "In the
\* model, no body records a caller on a datum that it re-sends, and no residue carries a caller."; the ARB3 verdict of
\* 2026-12-01, change 1 and output 7). No item that a body leaves records a caller: H5 (Resend) and the residue caller
\* of a system body (StoreNested, HeldLeaves) are off. Control "resendCaller" (the removed H5) violates it.
NoCallerRecorded ==
  \A c \in charges : c.kind = "bytes" => c.caller = NoOne

=============================================================================
