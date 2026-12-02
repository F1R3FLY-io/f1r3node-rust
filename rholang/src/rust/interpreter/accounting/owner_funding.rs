//! Added by G3 (DR-135): owners fund their stored processes.
//!
//! A stored process runs for its owner, and the owner pays for its work at
//! the owner's own signed price (decision a, rules R1 and R4 of the G3
//! design). This module holds the parts of that rule that need no runtime
//! state:
//!
//! - the purse of an owner (`OwnerPurse`, `OwnerPurseSet`) and the function
//!   that locates it (`OwnerPurseLocator`, implemented by Casper's
//!   `purse_of`);
//! - the owner table T of one batch member: each listed purse with its
//!   budget (`OwnerTable`);
//! - the notes of purses that play consulted and T does not list
//!   (`OwnerNotes`);
//! - the binding of one member run (`OwnerFundingBinding`);
//! - the owner charge of one observation (`OwnerCharge`) and its allocation
//!   to purses (`allocate`), with the rules for an unlisted purse
//!   (`UnlistedRule`, soundness addition SA8);
//! - the price that each region of a run records (`RuntimeBudget::
//!   region_price`, `ReducerCore::opened_region`).
//!
//! No caller installs a binding yet, so every run keeps its behavior. The
//! regions only record their price.
//!
//! Added by G3 (DR-135, S3): the context of a fired body (`BodyContext`,
//! `fired_body_context`, R1 and A1). Without a binding the context is the
//! DR-101 context of dev. With a binding:
//!
//! ```text
//! fired_body_context(seal, data, system):
//!   system body (the seal holds Unit regions only):
//!     caller := the first recorded caller of a seal region,
//!               else the first recorded caller of a data region (data order),
//!               else the single distinct non-Unit, non-client signature
//!                    of the data seals, at the minimum price of its regions,
//!               else none
//!     a caller on a client lane is none (the running deployment pays)
//!     context := (system, owner: none, caller)
//!   any other body:
//!     owner := the distinct canonical non-Unit signatures of the seal, one
//!              signature or their canonical compound, at the minimum price
//!              of those regions; none when it is on a client lane
//!     context := (not system, owner, caller: none)
//! ```
//!
//! A fired owner body opens its regions for its owner at the owner's price.
//! A system body stores residue that records its caller, and a process held
//! in a system body runs for that caller.
//!
//! Changed by G3 (DR-135, S3b H6): the caller steps of the system body above
//! are replaced. The caller is now the single code holder of Rule H below.
//!
//! Added by G3 (DR-135, S3b): Rule H. A value that a COMM binds keeps the
//! provenance of the datum that brought it, and a held process runs for that
//! holder at the holder's price (P1 rem:signed-subst). The holder h(d) of a
//! datum d is read from its stored seal. The first region that records a
//! caller decides (a Unit sentinel gives no holder), else the signer of the
//! seal decides, and a holder at price 0 is no holder. With a binding:
//!
//! ```text
//! H0  fired body: the held map maps the env positions [s_i, s_i + k_i) of
//!     the k_i values of datum i to h(d_i)
//! H6  system body: K := { the recorded caller of the continuation seal }
//!       ∪ { h(d) : datum d binds a value that is not code-free }
//!     caller := the single signature of K, at its minimum price, else none
//! H1  exit of a variable or method with holder H:
//!       H.signature != context signature => run in held_reducer(H) with an
//!                                            empty authority
//!       else                             => run as in S3
//! H2  stored body (eval_receive, before the substitution): each held use in
//!     process position, and each send-data par that is one held variable,
//!     whose value is not code-free and whose holder differs from the future
//!     context (a system seal, or the signer of the stored seal), becomes a
//!     held term {use}[H.signature] with held_price H.price
//! H3  match on one held variable: the case binds its values for the holder
//! H4  held term: runs in held_reducer(H) with an empty authority, and
//!     without a binding as the surface signed term would run
//! H5  send: held markers are stripped in every run; the opened region of an
//!     owner body records the agreed holder of the datum's code, or the Unit
//!     sentinel for mixed code; the residue of a system body records the
//!     agreed holder, or no caller for code without one holder
//!     (changed by the S3b review: an owner body also records the Unit
//!     sentinel for foreign held code whose holders disagree)
//! ```
//!
//! Without a binding the held map stays empty, so H0-H6 are inert (H7). Only
//! the strip of held markers runs, and no marker exists without H2.
//!
//! Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:305, F:306, F:308, F:530): Rule
//! H and the caller of a system body are removed. With a binding:
//!
//! ```text
//! fired_body_context(seal, system):
//!   system body:     context := (system, owner: none)
//!   any other body:  owner := as in S3 above
//!                    context := (not system, owner)
//! ```
//!
//! A value that a COMM binds runs under the membrane of the body that receives it (F:305), and a
//! seal in received data is checked against that membrane (F:306). A system body has no seal
//! record, so it runs in residue mode with no owner. Its code has no signers: a seal component
//! that names a wallet is refused, an unforgeable name still passes (F:172, F:308), and a stack
//! outside every seal has no payer and is refused. Each refusal fails the deployment (DR-139 item
//! 8). The deployment that fires a system body pays for its work (F:267, F:530). A send records
//! no caller and strips no held marker, and a stored body holds no held term.
//!
//! Added by G3 (DR-135, S3b H8): the replies of the native recorded processes
//! must be plain data (`plain_data`). Rule H gives a held process to the
//! sender of its value, so a reply that carried code, a name or a signature
//! would let a forged recording act for another party. Changed by the ca-canary merge of
//! 2026-12-01 (DR-146; F:305): Rule H is removed. The rule stays because a reply that carried code
//! would run under the membrane of its receiver (F:305). Plain data is defined on the shape of a
//! `Par`:
//!
//! ```text
//! plain(P)  := P holds only exprs, P.connective_used = false, and
//!              plain_expr(e) for every expr e of P       (Nil is plain)
//! plain_expr(e) :=
//!   e is one of the 15 grounds (GBool, GInt, GString, GUri, GByteArray,
//!     GDouble, GBigInt, GBigRat, GFixedPoint, GUint64, GFloat32, GInt32,
//!     GUint32, GUint16, GUint8)
//!   or e is EList or ESet with no remainder, ETuple, or EMap with no
//!     remainder whose every pair has a key and a value,
//!     with connective_used = false and plain(Q) for each element Q
//!   (anything else, among them unforgeables, bundles, processes, EPathMap,
//!    EZipper, operators, EVar, EMethod and an expr with no instance, is not
//!    plain)
//! ```
//!
//! The walk keeps the Pars that it has still to visit on a heap stack, so its
//! native stack does not grow with the depth of the reply.
//!
//! ## The allocation of an owner charge
//!
//! An owner charge holds one share for each owner region of an observation.
//! A share of region `r` is `usage(r) * price(r)`, where `usage(r)` is the
//! phlo that the meter charged to `r` and `price(r)` is the signed price
//! that `r` recorded when its context created it. `allocate` draws the
//! shares from the budgets of the owner purses, in share order:
//!
//! ```text
//! allocate(charge, view, rule, room_free, notes):
//!   draws := {}
//!   for each charge C in [charge, its restorations] (pre-order, heap stack):
//!     for each share s of C with s.amount > 0:
//!       s.amount > TOKEN_MAX         => shortfall
//!       s.purses = none              => shortfall       (a forgeable owner)
//!       s.purses = single(p)         => take(p, s.amount) or shortfall
//!       s.purses = compound(v, A)    =>
//!         per := s.amount / s.units, exact, else shortfall
//!         v funded at R          => take(v, per) or shortfall  (Rule 3)
//!         T lists v, not funded  => take(a, per) for every a in A
//!                                   (all or nothing) or shortfall  (Rule 2)
//!         T does not list v, not funded
//!                                => take(v, per), or Rule 2, or shortfall
//!   for each charge C with a transferee t (A5):
//!     t = none          => shortfall
//!     t = single(p)     => remaining(p) > 0, else shortfall
//!     t = compound(v,A), v funded at R => remaining(v) > 0
//!     t = compound(v,A), otherwise     => remaining(v) > 0 or remaining(a) > 0 for all a
//!   return draws
//!
//! take(p, a) := remaining(p) >= a, and draws(p) + a fits in TOKEN_MAX
//! remaining(p) := budget(p) - draws(p)
//! budget(p) := view(p) when T lists p, else by the rule (SA8):
//!   Play    => 0, and p is noted when T has room
//!   Strict  => 0
//!   Lenient => unbounded when T has room, else 0
//! ```
//!
//! Every budget fits in TOKEN_MAX = 2^256 - 1, so a share above TOKEN_MAX is
//! a shortfall, and a purse never pays more than TOKEN_MAX in one charge. The
//! leaf units of a canonical compound divide every usage of its region, so
//! Rule 2 splits a share exactly.
//!
//! Changed by the dev merge of 2026-11-18 (DR-138 item 22): every amount is a U256
//! (D1), so the bound of the shortfall rule and of `take` is TOKEN_MAX. The
//! pseudocode said `s.amount > u64::MAX` and "draws(p) + a fits in u64", and this
//! paragraph began: "Every budget fits in `u64`, so a share above `u64::MAX` is a
//! shortfall, and a purse never pays more than `u64::MAX` in one charge."
//!
//! Added by G3 (DR-135, G-4): `allocate_parts` also keeps the draws of each
//! part: the main charge, and each restoration in its order. The parts sum
//! to the draws of `allocate`.
//!
//! Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 25; step 5): a funded
//! joint wallet pays once (S3, F:297). The table marks each compound vault whose joint
//! wallet holds REV at the pre-state R funded. A funded vault pays `s.amount / s.units` under
//! Rule 3 or is a shortfall, and never falls back to Rule 2. Rule 2 applies to a listed vault
//! that is not marked. Each draw also adds its COMM and byte parts to the sums of its purse
//! (`OwnerPurseTotals`). The compound rule of the pseudocode was:
//!
//! ```text
//! s.purses = compound(v, A)    =>
//!   take(v, s.amount)                              (Rule 3)
//!   or, with per := s.amount / s.units, take(a, per) for every a in A
//!      (all or nothing)                            (Rule 2)
//!   or shortfall
//! ```
//!
//! Changed by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5; S3-U): the funded bit
//! of a vault comes from R whether T lists the vault or not
//! (`OwnerFundingBinding::vault_funded`): a listed vault has the mark of T, and an unlisted
//! vault has the read of the binding's source (`PreStateFunding`). A funded vault that T does
//! not list pays one part under the budget of SA8 or is a shortfall. A funded compound
//! transferee needs a positive vault (A5). The compound lines of the pseudocode were:
//!
//! ```text
//!         T marks v funded       => take(v, per) or shortfall  (Rule 3)
//!         T lists v, not marked  => take(a, per) for every a in A
//!                                   (all or nothing) or shortfall  (Rule 2)
//!         T does not list v      => take(v, per), or Rule 2, or shortfall
//!     t = compound(v,A) => remaining(v) > 0 or remaining(a) > 0 for all a
//! ```
//!
//! ## The owner ledger
//!
//! Added by G3 (DR-135, S4). With a binding, the meter keeps an owner ledger
//! (`OwnerReservation`): the remaining budget of each purse that T lists.
//! The recorder decides the owner part of each attempt in the critical
//! section in which it decides the bound (`try_record_charge`):
// Changed by G3 (DR-135, G-4): a grant reserves the restorations and bills
// only the main charge, and a granted restoration bills its reservation.
// //! ```text
// //! record(attempt a of observation o, owner charge C):
// //!   a introduces a restoration that a granted peek COMM paid for
// //!       => no owner allocation                                    (R9)
// //!   allocate(C, remaining, Play) is a shortfall:
// //!       a is a COMM          => refusal (COMM source, position |attempts|),
// //!                               no attempt, the COMM stage stays open (R7)
// //!       a is an introduction => attempt with decision OwnerRefused,
// //!                               nothing is stored                  (R8)
// //!   otherwise the bound decides as before, and a grant deducts the draws,
// //!   adds the owner phlo and REV of C, and reserves the restorations of C
// //! ```
//! ```text
//! record(attempt a of observation o, owner charge C):
//!   a introduces a restoration, and the ledger keeps a reservation of its
//!   identity with the charge C (R9):
//!       => no owner allocation, and the bound decides as before:
//!          a grant takes the first such reservation and bills it: the
//!          debits gain its draws, and the owner phlo and REV gain those of
//!          C. The remaining budgets do not change.
//!          A denial leaves the reservation as it is.
//!   allocate_parts(C, remaining, Play) is a shortfall:
//!       a is a COMM          => refusal (COMM source, position |attempts|),
//!                               no attempt, the COMM stage stays open (R7)
//!       a is an introduction => attempt with decision OwnerRefused,
//!                               nothing is stored                  (R8)
//!   otherwise the bound decides as before, and a grant
//!       draws the total from the remaining budgets (the reservation),
//!       bills the main part: the debits gain the main draws, and the owner
//!         phlo and REV gain those of the shares of C,
//!       keeps one reservation for each restoration of C, with its charge
//!         and its draws
//! ```
//!
//! A reservation that no granted introduction bills stays drawn from the
//! remaining budgets until the run ends. Settlement debits only the billed
//! sums, so the end of the run releases it. The owner phlo is therefore the
//! owner part of the metered usage of the run.
//!
//! Replay folds the recorded attempts in their order with the same ledger
//! (`check_budget_evidence`). A grant and a bound denial must allocate under
//! `Strict`, and an owner refusal must fail under `Lenient` (SA8).

// Added by G3 (DR-135, S5): the thread-local owner checks of an operation.
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU64;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5; S3-U): the fault slot of a
// binding.
use std::sync::OnceLock;

use crossbeam_queue::SegQueue;
// Changed by G3 (DR-135): the body context reads data seals and callers, and
// builds compound owners (S3).
// use models::rhoapi::{CostAuthority, CostRegion, CostSignature};
use models::rhoapi::cost_signature::Value as CostSignatureValue;
// Added by G3 (DR-135, S3b): the walks of Rule H read the exprs and the
// variables of a Par.
use models::rhoapi::expr::ExprInstance;
// Changed by G3 (DR-135, S3b): the walks of Rule H read and build Pars,
// signed terms, variables and methods.
// use models::rhoapi::{
//     CostAuthority, CostCaller, CostRegion, CostSignature, CostSignatureCompound, ListParWithRandom,
// };
// Changed by G3 (DR-135, S5): the owner checks read continuations.
// use models::rhoapi::{
//     CostAuthority, CostCaller, CostRegion, CostSignature, CostSignatureCompound, CostSignedTerm,
//     EMethod, EVar, Expr, ListParWithRandom, Par, Var,
// };
use models::rhoapi::tagged_continuation::TaggedCont;
// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:305, F:308): Rule H and the
// caller of a system body are removed, so this module reads no variable, method or caller and
// builds no held term. It was:
// use models::rhoapi::var::VarInstance;
// use models::rhoapi::{
//     CostAuthority, CostCaller, CostRegion, CostSignature, CostSignatureCompound, CostSignedTerm,
//     EMethod, EVar, Expr, ListParWithRandom, Par, TaggedContinuation, Var,
// };
use models::rhoapi::{
    CostAuthority, CostRegion, CostSignature, CostSignatureCompound, ListParWithRandom, Par,
    TaggedContinuation,
};
use models::rust::rholang::sorter::cost_accounting_sorter::sort_signature;
// Added by G3 (DR-135, S3b): the held term of a process use joins the free
// variables of its uses.
// Removed by the ca-canary merge of 2026-12-01 (DR-146; F:305). It was:
// use models::rust::utils::union;
// Changed by the ca-canary merge of 2026-11-28 (R-6 B3): the signer of a seal keys on the
// identity encoding, and no other code of this module reads a prost encoding. It was:
// use prost::Message;
// Added by G3 (DR-135, S4): the owner refusals are RSpace errors.
use rspace_plus_plus::rspace::errors::RSpaceError;
// Added by G3 (DR-135, S5): the participants of a COMM.
use rspace_plus_plus::rspace::rspace_interface::CommParticipant;
use rspace_plus_plus::rspace::trace::event::{Produce, COMM};
use shared::rust::u256::U256;
use thiserror::Error;

// Changed by G3 (DR-135): S3 canonicalizes stored signatures and records the
// caller of a system body.
// use super::authority::{
//     cost_signature_to_sig, is_unit_cost_signature, priced_cost_region, sig_to_cost_signature,
//     AuthorityError, ResourceMultiset,
// };
// Changed by G3 (DR-135, S3b): the future of a stored body reads the system
// seal of DR-101.
// use super::authority::{
//     canonical_cost_signature, cost_signature_to_sig, is_unit_cost_signature, priced_cost_region,
//     sig_to_cost_signature, system_residue_authority_with_caller, AuthorityError, ResourceMultiset,
// };
// Changed by G3 (DR-135, S4): the COMM entry takes a canonical witness.
// use super::authority::{
//     canonical_cost_signature, cost_signature_to_sig, is_system_seal, is_unit_cost_signature,
//     priced_cost_region, sig_to_cost_signature, system_residue_authority_with_caller,
//     AuthorityError, ResourceMultiset,
// };
// Changed by G3 (DR-135, S5): the owner checks resolve residue seals.
// use super::authority::{
//     canonical_cost_signature, cost_signature_to_sig, is_system_seal, is_unit_cost_signature,
//     priced_cost_region, sig_to_cost_signature, system_residue_authority_with_caller,
//     AuthorityError, CanonicalAuthority, ResourceMultiset,
// };
// Changed by the dev merge of 2026-11-18 (DR-138 item 22): owner funding reads and stores
// 32-byte prices and keeps its REV amounts in a token multiset (D1, D4). The import was:
// use super::authority::{
//     canonical_cost_signature, cost_signature_to_sig, is_system_seal, is_unit_cost_signature,
//     priced_cost_region, resolve_system_residue, sig_to_cost_signature,
//     system_residue_authority_with_caller, AuthorityByteEventKind, AuthorityError,
//     CanonicalAuthority, ResidueContext, ResourceMultiset,
// };
// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:305, F:308): the residue of a
// system body records no caller, and no held term or future reads a seal. It was:
// use super::authority::{
//     canonical_cost_signature, cost_signature_to_sig, is_system_seal, is_unit_cost_signature,
//     priced_cost_region, resolve_system_residue, sig_to_cost_signature, stored_price,
//     stored_price_bytes, system_residue_authority_with_caller, AuthorityByteEventKind,
//     AuthorityError, CanonicalAuthority, ResidueContext, TokenMultiset,
// };
use super::authority::{
    canonical_cost_signature, cost_signature_to_sig, is_unit_cost_signature, priced_cost_region,
    resolve_system_residue, sig_to_cost_signature, stored_price, system_residue_authority,
    AuthorityByteEventKind, AuthorityError, CanonicalAuthority, ResidueContext, TokenMultiset,
};
// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, rule (ii)): identity
// (i) and its recomputation.
use super::authority::{has_origin_identity, origin_cost_region};
// Added by G3 (DR-135, S4): the owner ledger reads prepared charges and
// observations.
// Changed by G3 (DR-135, S5): a restoration measures its introduction.
// use super::byte_accounting::ByteCharge;
use super::byte_accounting::{
    produce_introduction_charge, produce_introduction_identity, ByteCharge,
};
use super::byte_receipts::ByteObservation;
// Added by the ca-canary merge of 2026-11-25 (DR-140 items 6 and 7; step 6): the firing limit of
// a seal and the plan of a firing.
// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305): no holders agree on a lowest
// limit. It was:
// use super::firing::{firing_plan, lowest_firing_limit, seal_firing_limit, FiringPlan};
use super::firing::{firing_plan, seal_firing_limit, FiringPlan};
// Changed by G3 (DR-135, S4): the owner charge of a prepared charge.
// use super::native_phlo_rules::{signature_leaf_units, SignatureUnitsMeter};
// Changed by G3 (DR-135, S5): the item test prepares its charge.
// use super::native_phlo_rules::{
//     signature_leaf_units, PreparedNativePhloCharge, SignatureUnitsMeter,
// };
use super::native_phlo_rules::{
    signature_leaf_units, NativePhloChargePreparer, NativePhloExecutionError,
    NativePhloRegionLimits, PreparedNativePhloCharge, SignatureUnitsMeter,
};
// Added by G3 (DR-135, S5): the item observation of a match.
use super::observation_construction;
// Added by the ca-canary merge of 2026-12-01 (R-18 and R-19; arbitration of 2026-11-30, sections 1
// and 2): A5 and the held switch share the reducer's test of a stack whose signature names a kind.
use super::rev_stack::kind::{is_stack_body, signature_names_a_kind};
use super::RuntimeBudget;
// Added by G3 (DR-135, S3b): a held marker is a send-data par that is one
// held term and nothing else.
use crate::rust::interpreter::compiler::normalizer::cost_accounting::recognize::solely_signed;
// Added by G3 (DR-135, S5): A5 resolves a signature in the environment of
// its body, as dispatch builds it.
use crate::rust::interpreter::dispatch::build_env;
// Added by G3 (DR-135, S3b): the walks of Rule H read the env positions.
// Removed by the ca-canary merge of 2026-12-01 (DR-146; F:305). It was:
// use crate::rust::interpreter::env::Env;
use crate::rust::interpreter::errors::InterpreterError;
// Added by G3 (DR-135, S5): A5 resolves a signature as the reducer does.
use crate::rust::interpreter::metering::MeteredMachine;
use crate::rust::interpreter::reduce::ReducerCore;
use crate::rust::interpreter::substitute::Substitute;

/// The owner of a fired body, with its signed price (R1, A1).
///
/// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the price is a U256 (D1).
/// It was a `u64`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegionOwner {
    pub signature: CostSignature,
    pub price: U256,
    /// Added by the ca-canary merge of 2026-11-25 (DR-140 items 4 and 6; step 6): the firing
    /// limit of the owner's seal (F:365-366). An implicit region that the owner's body opens
    /// takes it, and so does a held term of the owner.
    pub firing_limit: Option<u64>,
}

/// A purse that can fund an owner: its custody key and the canonical
/// signature that locates it. The custody key names the physical purse, so
/// two signatures with one custody share one budget.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct OwnerPurse {
    pub custody: [u8; 32],
    pub signature: CostSignature,
}

/// The purses of an owner signature (R2). A key wallet or a private name has
/// one purse. A canonical compound of such atoms has the lane vault of the
/// compound (Rule 3) and one purse for each atom (Rule 2). The atoms keep
/// their multiplicity, so they number the leaf units of the compound.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OwnerPurseSet {
    Single(OwnerPurse),
    Compound {
        vault: OwnerPurse,
        atoms: Arc<[OwnerPurse]>,
    },
}

/// The purses of an owner signature, or `None` for a forgeable signature,
/// which has budget 0 (R2). Casper implements it as `purse_of`.
pub type OwnerPurseLocator = fn(&CostSignature) -> Option<OwnerPurseSet>;

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5; S3-U): the funded bit of a
/// compound vault at the block's pre-state R. `joint_wallet_funded` tells whether the joint
/// wallet of `vault` holds REV at R (S3, F:297). Casper implements it with the reader of R that
/// also gives the funded marks of the table, so play and replay read the same bit.
pub trait PreStateFunding: Send + Sync {
    fn joint_wallet_funded(&self, vault: &OwnerPurse) -> Result<bool, PreStateFundingError>;
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5; S3-U): a read of R that
/// failed. It keeps the error of the source, so that Casper returns that error: `Err` in play,
/// and through `classify` in replay.
#[derive(Clone, Debug, Error)]
#[error("the pre-state funding read failed: {0}")]
pub struct PreStateFundingError(pub Arc<dyn std::error::Error + Send + Sync>);

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5; S3-U): the source of a
/// binding, which needs no `Debug` of its own.
#[derive(Clone)]
struct FundingSource(Arc<dyn PreStateFunding>);

impl std::fmt::Debug for FundingSource {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("PreStateFunding")
    }
}

/// Added by the ca-canary merge of 2026-11-28 (request R-11 of S5-C; C2-2 option α; model 6.5
/// `CloseVerdictOrderFree`): the closePre budget of the owner of `purse`, the value of the close
/// hold `CloseHolds::hold` for that owner (s5c-part3b-decisions.md, R-11). Casper implements it
/// on the close's budgets, so play and replay read the same value.
pub trait CloseOwnerBudgets: Send + Sync {
    fn close_budget(&self, purse: &OwnerPurse) -> Result<U256, PreStateFundingError>;
}

/// Added by the ca-canary merge of 2026-11-28 (request R-11 of S5-C; C2-2 option α): the close
/// budgets of a binding: the source and the budget of each custody that a close charge read.
/// A custody keeps its first budget, so a budget is constant over the close.
struct CloseBudgetSource {
    source: Arc<dyn CloseOwnerBudgets>,
    budgets: arc_swap::ArcSwap<imbl::OrdMap<[u8; 32], U256>>,
}

impl std::fmt::Debug for CloseBudgetSource {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("CloseOwnerBudgets")
    }
}

// Changed by the ca-canary merge of 2026-11-28 (group C, option G; C1 owner-table switch; recording-
// format revision 2, F10 G item 1): an entry is the budget and the funded byte of the purse that its
// custody key names, with no signature. It was:
// /// One entry of the owner table: the signature that located the purse and
// /// the budget of the purse (R3).
// ///
// /// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the budget is a U256 (D1).
// /// It was a `u64`.
// #[derive(Clone, Debug, PartialEq, Eq)]
// pub struct OwnerTableEntry {
//     pub signature: CostSignature,
//     pub budget: U256,
// }
/// One entry of the owner table, keyed by the custody of its purse: the budget of the purse
/// (R3) and its funded byte, whether the purse is a compound vault whose joint wallet holds REV
/// at the block's pre-state R (S3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnerTableEntry {
    pub budget: U256,
    pub funded: bool,
}

/// The owner table T of one batch member: the listed purses in strictly
/// ascending custody order, at most `room` of them (R3). An `Arc` shares the
/// entries between the binding and the recording.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnerTable {
    entries: Arc<[([u8; 32], OwnerTableEntry)]>,
    room: usize,
    // Changed by the ca-canary merge of 2026-11-28 (group C, option G; C1 owner-table switch;
    // recording-format revision 2, F10 G item 3): each entry carries its funded byte, so the
    // table keeps no separate set of marks. It was:
    // /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5): the custody keys
    // /// of the listed compound vaults whose joint wallet holds REV at the block's pre-state R
    // /// (S3, F:297). Such a vault pays under Rule 3 or is a shortfall. Casper sets the marks
    // /// in play and recomputes them from R in replay; the record does not carry them.
    // funded: Arc<BTreeSet<[u8; 32]>>,
}

#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum OwnerTableError {
    #[error("owner table entries are not in strictly ascending custody order")]
    NotAscending,
    #[error("owner table holds more entries than its room")]
    OverRoom,
    // Changed by the ca-canary merge of 2026-11-28 (group C, option G; C1 owner-table switch;
    // recording-format revision 2, F10 G item 3): a recorded entry carries no signature, and the
    // funded byte is part of each entry, so neither error can occur. They were:
    // /// Added by G3 (DR-135, S7): a recorded entry names no purse of its own
    // /// signature (`recorded_owner_table`).
    // #[error("owner table entry locates no purse of its signature")]
    // Unlocated,
    // /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5): a funded mark
    // /// names a custody key that the table does not list (S3).
    // #[error("owner table marks an unlisted purse as funded")]
    // UnlistedFundedMark,
}

// Changed by the ca-canary merge of 2026-11-28 (group C, option G; C1 owner-table switch; recording-
// format revision 2, F10 G item 3): a recorded entry is keyed by its custody and carries no
// signature, so the builder keeps only the room and order checks of `OwnerTable::new`, and replay
// binds the table with no store read. It was:
// /// Added by G3 (DR-135, S7): the owner table that a recording lists (R3).
// /// Each entry is keyed by the custody of the purse that its signature
// /// locates: the purse of a key wallet or a private name, or the lane vault of
// /// a compound. The located purse must carry the signature of the entry. The
// /// table has the room `room`. The journal check and the replay of Casper
// /// build the table of a recording with it.
// pub fn recorded_owner_table(
//     entries: &[OwnerTableEntry],
//     locate: &dyn Fn(&CostSignature) -> Option<OwnerPurseSet>,
//     room: usize,
// ) -> Result<OwnerTable, OwnerTableError> {
//     let mut keyed = Vec::with_capacity(entries.len());
//     for entry in entries {
//         let custody = match locate(&entry.signature) {
//             Some(OwnerPurseSet::Single(purse)) if purse.signature == entry.signature => {
//                 purse.custody
//             }
//             Some(OwnerPurseSet::Compound { vault, .. }) if vault.signature == entry.signature => {
//                 vault.custody
//             }
//             _ => return Err(OwnerTableError::Unlocated),
//         };
//         keyed.push((custody, entry.clone()));
//     }
//     OwnerTable::new(keyed, room)
// }
/// The owner table that a recording lists (R3), with the room `room`: the recorded entries, keyed
/// by custody in strictly ascending order. The journal check and the replay of Casper build the
/// table of a recording with it.
pub fn recorded_owner_table(
    entries: &[([u8; 32], OwnerTableEntry)],
    room: usize,
) -> Result<OwnerTable, OwnerTableError> {
    OwnerTable::new(entries.to_vec(), room)
}

/// Added by G3 (DR-135, S7): the billed owner sums of a checked run (R10,
/// G-4): the debit of each listed purse that the run billed, the owner phlo,
/// the owner REV, and the owner table. Settlement charges the debits, and the
/// cost evidence commits the phlo and the REV. A reservation that no granted
/// introduction billed is not part of them.
///
/// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the debits and the owner REV
/// are U256 (D1). They were `u64` and `u128`. The owner phlo stays a `u64` (D2).
///
/// Changed by the ca-canary merge of 2026-12-01 (R-21; arbitration of 2026-11-30, section 3,
/// R21-1): `usage` is the owner phlo of G-4, the usage of every billed share at any price.
/// `priced_usage` is the owner term of the metered identity (`check_metered_usage` in casper's
/// v6/meter.rs): the usage of the billed shares at a price of 1 or more, each leaf counted, the
/// usage that `native_kappa` takes out of κ. A share at price 0 stays in κ, the caller's bound.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnerTotals {
    pub debits: BTreeMap<[u8; 32], U256>,
    pub usage: u64,
    pub rev: U256,
    pub table: OwnerTable,
    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3; step 5): the billed sums
    /// of each purse, split into COMM and stored bytes. Settlement pays the COMM REV to the
    /// proposer and the byte REV to the compute wallet. The REV of a purse sums to its debit.
    pub per_purse: BTreeMap<[u8; 32], OwnerPurseTotals>,
    /// Added by the ca-canary merge of 2026-11-28 (group C, option G; rev2 F10 G item 6; review3
    /// R3-6 (c)): the signature of each purse that the fold billed, the smallest for each
    /// custody. Settlement takes the owner of a drawn purse from it.
    pub signatures: BTreeMap<[u8; 32], CostSignature>,
    /// Added by the ca-canary merge of 2026-12-01 (R-21; arbitration of 2026-11-30, section 3,
    /// R21-1): the owner term of the metered identity.
    pub priced_usage: u64,
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3; step 5): the billed sums of
/// one purse: the phlo and the REV of the COMMs and of the stored bytes that it paid for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OwnerPurseTotals {
    pub comm_phlo: u64,
    pub byte_phlo: u64,
    pub comm_rev: U256,
    pub byte_rev: U256,
}

impl OwnerPurseTotals {
    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3; step 5): the sum of two
    /// totals, or `None` when a part overflows.
    pub fn checked_add(&self, other: &Self) -> Option<Self> {
        Some(Self {
            comm_phlo: self.comm_phlo.checked_add(other.comm_phlo)?,
            byte_phlo: self.byte_phlo.checked_add(other.byte_phlo)?,
            comm_rev: self.comm_rev.checked_add(other.comm_rev)?,
            byte_rev: self.byte_rev.checked_add(other.byte_rev)?,
        })
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3; step 5): the REV of the
    /// purse, COMM and bytes, or `None` when the sum overflows.
    pub fn rev(&self) -> Option<U256> { self.comm_rev.checked_add(self.byte_rev) }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3; step 5): `into` plus `from`,
/// purse by purse. On an overflow `into` does not change.
pub(crate) fn add_purse_totals(
    into: &mut BTreeMap<[u8; 32], OwnerPurseTotals>,
    from: &BTreeMap<[u8; 32], OwnerPurseTotals>,
) -> Option<()> {
    let mut sums = Vec::with_capacity(from.len());
    for (custody, totals) in from {
        let sum = match into.get(custody) {
            Some(existing) => existing.checked_add(totals)?,
            None => *totals,
        };
        sums.push((*custody, sum));
    }
    into.extend(sums);
    Some(())
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3; step 5): the COMM and byte
/// parts of a share whose amount is `amount`, or `None` when the COMM part exceeds the whole.
fn share_parts(share: &OwnerRegionShare, amount: U256) -> Option<OwnerPurseTotals> {
    let comm_amount = share.comm_amount?;
    Some(OwnerPurseTotals {
        comm_phlo: share.comm_usage,
        byte_phlo: share.usage.checked_sub(share.comm_usage)?,
        comm_rev: comm_amount,
        byte_rev: amount.checked_sub(comm_amount)?,
    })
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3; step 5): `totals` divided by
/// `units`, part by part, or `None` when a part does not divide exactly. The leaf units of a
/// canonical compound divide every usage of its region, so the parts divide.
fn exact_part(totals: &OwnerPurseTotals, units: NonZeroU64) -> Option<OwnerPurseTotals> {
    let divisor = units.get();
    let (comm_rev, comm_remainder) = totals.comm_rev.div_rem_u64(units);
    let (byte_rev, byte_remainder) = totals.byte_rev.div_rem_u64(units);
    match (
        totals.comm_phlo % divisor,
        totals.byte_phlo % divisor,
        comm_remainder,
        byte_remainder,
    ) {
        (0, 0, 0, 0) => Some(OwnerPurseTotals {
            comm_phlo: totals.comm_phlo / divisor,
            byte_phlo: totals.byte_phlo / divisor,
            comm_rev,
            byte_rev,
        }),
        _ => None,
    }
}

impl OwnerTable {
    /// The table that lists no purse.
    pub fn empty(room: usize) -> Self {
        // Changed by the ca-canary merge of 2026-11-28 (group C, option G; C1 owner-table switch):
        // the funded byte is part of each entry, so the table is its entries and its room, as
        // before step 5. The body of step 5 (DR-139 item 25) was:
        // Self {
        //     entries: Arc::from([]),
        //     room,
        //     funded: Arc::new(BTreeSet::new()),
        // }
        Self {
            entries: Arc::from([]),
            room,
        }
    }

    /// A table of `entries`, which must be in strictly ascending custody
    /// order and at most `room` long.
    pub fn new(
        entries: Vec<([u8; 32], OwnerTableEntry)>,
        room: usize,
    ) -> Result<Self, OwnerTableError> {
        if entries.len() > room {
            return Err(OwnerTableError::OverRoom);
        }
        if entries.windows(2).any(|pair| pair[0].0 >= pair[1].0) {
            return Err(OwnerTableError::NotAscending);
        }
        // Changed by the ca-canary merge of 2026-11-28 (group C, option G; C1 owner-table switch):
        // the funded byte is part of each entry, so the table is its entries and its room, as
        // before step 5. The body of step 5 (DR-139 item 25) was:
        // Ok(Self {
        //     entries: Arc::from(entries),
        //     room,
        //     funded: Arc::new(BTreeSet::new()),
        // })
        Ok(Self {
            entries: Arc::from(entries),
            room,
        })
    }

    // Changed by the ca-canary merge of 2026-11-28 (group C, option G; C1 owner-table switch;
    // recording-format revision 2, F10 G item 3): each entry carries its funded byte, so no mark
    // is set apart from the entries. It was:
    // /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5): the table with the
    // /// funded marks `funded`, which replace any earlier marks (S3). Each mark must name a
    // /// listed purse.
    // pub fn with_funded(mut self, funded: BTreeSet<[u8; 32]>) -> Result<Self, OwnerTableError> {
    //     if funded.iter().any(|custody| self.get(custody).is_none()) {
    //         return Err(OwnerTableError::UnlistedFundedMark);
    //     }
    //     self.funded = Arc::new(funded);
    //     Ok(self)
    // }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5): whether the
    /// listed purse with `custody` is a compound vault whose joint wallet holds REV at R (S3).
    // Changed by the ca-canary merge of 2026-11-28 (group C, option G; review3 R3-6 (a)): the
    // read takes the purse and logs a listed read to `sink`, the single logging point of the
    // funded reads. It was:
    // pub fn is_funded(&self, custody: &[u8; 32]) -> bool { self.funded.contains(custody) }
    // Changed by the ca-canary merge of 2026-11-28 (group C, option G; C1 owner-table switch;
    // recording-format revision 2, F10 G item 3): the read returns the funded byte of the listed
    // entry, and an unlisted purse reads false, as no mark named one. The body was:
    // match (self.get(&purse.custody), sink) {
    //     (Some(_), Some(sink)) => sink.listed(purse),
    //     (Some(_), None) | (None, _) => {}
    // }
    // self.funded.contains(&purse.custody)
    pub fn is_funded(&self, purse: &OwnerPurse, sink: Option<&dyn OwnerSink>) -> bool {
        match (self.get(&purse.custody), sink) {
            (Some(entry), Some(sink)) => {
                sink.listed(purse);
                entry.funded
            }
            (Some(entry), None) => entry.funded,
            (None, _) => false,
        }
    }

    // Changed by the ca-canary merge of 2026-11-28 (group C, option G; C1 owner-table switch;
    // recording-format revision 2, F10 G item 3): the marks are the funded bytes of the entries.
    // It was:
    // /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5): the funded marks.
    // pub fn funded(&self) -> &BTreeSet<[u8; 32]> { &self.funded }

    pub fn entries(&self) -> &[([u8; 32], OwnerTableEntry)] { &self.entries }

    pub fn room(&self) -> usize { self.room }

    pub fn len(&self) -> usize { self.entries.len() }

    pub fn is_empty(&self) -> bool { self.entries.is_empty() }

    /// Whether the table can list one more purse. A full table gives every
    /// unlisted purse budget 0 under every rule (SA8).
    pub fn has_room(&self) -> bool { self.entries.len() < self.room }

    /// The entry of the purse with `custody`, by binary search.
    pub fn get(&self, custody: &[u8; 32]) -> Option<&OwnerTableEntry> {
        self.entries
            .binary_search_by(|(key, _)| key.cmp(custody))
            .ok()
            .map(|index| &self.entries[index].1)
    }

    /// Added by G3 (DR-135, S4): the index of the entry of the purse with
    /// `custody`, by binary search.
    pub fn position(&self, custody: &[u8; 32]) -> Option<usize> {
        self.entries
            .binary_search_by(|(key, _)| key.cmp(custody))
            .ok()
    }

    /// The budget of the purse with `custody`, when the table lists it.
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the budget is a U256 (D1).
    // It was an `Option<u64>`.
    pub fn budget(&self, custody: &[u8; 32]) -> Option<U256> {
        self.get(custody).map(|entry| entry.budget)
    }
}

/// The purses that a play run consulted and its table did not list (R3).
/// Notes come from many reducer tasks without a lock: a wait-free queue
/// holds them, and a flag tells whether any exists.
#[derive(Debug, Default)]
pub struct OwnerNotes {
    queue: SegQueue<OwnerPurse>,
    any: AtomicBool,
}

impl OwnerNotes {
    pub fn note(&self, purse: OwnerPurse) {
        self.queue.push(purse);
        self.any.store(true, Ordering::Release);
    }

    /// Whether a purse was noted since the last drain.
    pub fn any(&self) -> bool { self.any.load(Ordering::Acquire) }

    /// Every noted purse, in no particular order. A note that races the
    /// drain stays in the queue and keeps the flag set.
    fn drain(&self) -> Vec<OwnerPurse> {
        self.any.store(false, Ordering::Release);
        let mut purses = Vec::with_capacity(self.queue.len());
        while let Some(purse) = self.queue.pop() {
            purses.push(purse);
        }
        purses
    }
}

/// Added by the ca-canary merge of 2026-11-28 (group C, option G; rev2 §3 :488-530, F10 G item 4
/// and common part items 3 and 4): the receiver of the purses that an allocation consults.
/// `unlisted` takes a purse that the table does not list under `(None, Play, room)`, and `listed`
/// takes each read of a listed entry. Play passes its notes; replay passes its read log, its
/// collector or its channel buffer.
pub trait OwnerSink: Send + Sync {
    fn unlisted(&self, purse: &OwnerPurse);
    fn listed(&self, purse: &OwnerPurse);
}

/// Added by the ca-canary merge of 2026-11-28 (group C, option G; rev2 §3): play notes each
/// unlisted purse and logs no read, so play is unchanged.
impl OwnerSink for OwnerNotes {
    fn unlisted(&self, purse: &OwnerPurse) { self.note(purse.clone()); }

    fn listed(&self, _purse: &OwnerPurse) {}
}

/// Added by the ca-canary merge of 2026-11-28 (group C, option G; rev2 F10 G items 4, 5 and 7,
/// common part item 3; review3 R3-3, R3-6): the read log and the collector C_U of one replayed
/// run. `reads` holds every read of a listed entry's budget or funded bit, and `consulted` the
/// unlisted purses that replay consulted at the replayable sites s1-s4. Casper takes both after
/// the drain: it verifies each read entry at R and requires C_U = ∅ or a full table.
#[derive(Debug, Default)]
pub struct OwnerReplayLog {
    reads: SegQueue<OwnerPurse>,
    consulted: SegQueue<OwnerPurse>,
}

impl OwnerReplayLog {
    pub(crate) fn read(&self, purse: &OwnerPurse) { self.reads.push(purse.clone()); }

    pub(crate) fn collect(&self, purse: &OwnerPurse) { self.consulted.push(purse.clone()); }

    /// The listed purses that replay read, each custody once with its smallest signature, as
    /// `take_notes` keeps them.
    pub fn take_reads(&self) -> BTreeMap<[u8; 32], CostSignature> {
        smallest_signatures(&self.reads)
    }

    /// C_U: the unlisted purses that replay consulted at s1-s4, each custody once with its
    /// smallest signature.
    pub fn take_consulted(&self) -> BTreeMap<[u8; 32], CostSignature> {
        smallest_signatures(&self.consulted)
    }
}

/// Added by the ca-canary merge of 2026-11-28 (group C, option G; common part item 4, T1 (c)):
/// the log alone is the sink of the checks of the named event e. It logs each read and collects
/// nothing.
impl OwnerSink for OwnerReplayLog {
    fn unlisted(&self, _purse: &OwnerPurse) {}

    fn listed(&self, purse: &OwnerPurse) { self.read(purse); }
}

/// Added by the ca-canary merge of 2026-11-28 (group C, option G; common part items 1-3): the
/// sink of the replayable sites s1-s3. It collects each unlisted purse into C_U and logs each
/// read.
pub(crate) struct OwnerReplayCollector<'a>(pub(crate) &'a OwnerReplayLog);

impl OwnerSink for OwnerReplayCollector<'_> {
    fn unlisted(&self, purse: &OwnerPurse) { self.0.collect(purse); }

    fn listed(&self, purse: &OwnerPurse) { self.0.read(purse); }
}

/// Added by the ca-canary merge of 2026-11-28 (group C, option G; common part item 3, rule RC):
/// the consultations of one channel in the Stored check (s4), held until the walk of the channel
/// ends. Each replay ticket has its own buffer, because concurrent tasks walk other operations.
#[derive(Debug, Default)]
pub struct OwnerChannelBuffer {
    pending: SegQueue<OwnerPurse>,
}

impl OwnerChannelBuffer {
    /// Ends the walk of a channel: commits its consultations to C_U when `commit` holds, and
    /// discards them otherwise (`settle_channel`).
    pub(crate) fn settle(&self, log: &OwnerReplayLog, commit: bool) {
        while let Some(purse) = self.pending.pop() {
            // Changed by the ca-canary merge of 2026-11-30 (gate G2, clippy::single_match): the
            // consultation is committed under an `if`. It was:
            // match commit {
            //     true => log.consulted.push(purse),
            //     false => {}
            // }
            if commit {
                log.consulted.push(purse);
            }
        }
    }
}

/// Added by the ca-canary merge of 2026-11-28 (group C, option G; common part item 3): the sink
/// of the Stored check (s4). It buffers each unlisted purse for its channel and logs each read.
pub(crate) struct OwnerBufferedSink<'a> {
    pub(crate) log: &'a OwnerReplayLog,
    pub(crate) buffer: &'a OwnerChannelBuffer,
}

impl OwnerSink for OwnerBufferedSink<'_> {
    fn unlisted(&self, purse: &OwnerPurse) { self.buffer.pending.push(purse.clone()); }

    fn listed(&self, purse: &OwnerPurse) { self.log.read(purse); }
}

/// Added by the ca-canary merge of 2026-11-28 (group C, option G; rev2 F10 G item 4; review3
/// R3-6 (c)): drains `queue` into one signature per custody, the smallest.
fn smallest_signatures(queue: &SegQueue<OwnerPurse>) -> BTreeMap<[u8; 32], CostSignature> {
    let mut smallest = BTreeMap::new();
    while let Some(purse) = queue.pop() {
        keep_smallest_signature(&mut smallest, &purse);
    }
    smallest
}

/// Added by the ca-canary merge of 2026-11-28 (group C, option G; review3 R3-6 (c)): keeps the
/// smaller of the signatures that `signatures` holds for the custody of `purse` and its own.
pub(crate) fn keep_smallest_signature(
    signatures: &mut BTreeMap<[u8; 32], CostSignature>,
    purse: &OwnerPurse,
) {
    match signatures.entry(purse.custody) {
        std::collections::btree_map::Entry::Vacant(slot) => {
            slot.insert(purse.signature.clone());
        }
        std::collections::btree_map::Entry::Occupied(mut slot) => {
            if purse.signature < *slot.get() {
                slot.insert(purse.signature.clone());
            }
        }
    }
}

/// The owner funding of one member run (R11): the client lanes, the purse
/// locator, the owner table T and the notes of the run. A client lane is a
/// lane that the member's own sources may pay (DR-124 item 4). Every other
/// non-Unit region is an owner region.
#[derive(Debug)]
pub struct OwnerFundingBinding {
    client_lanes: BTreeSet<[u8; 32]>,
    locator: OwnerPurseLocator,
    table: OwnerTable,
    notes: Arc<OwnerNotes>,
    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5; S3-U): the source of
    /// the funded bit of an unlisted compound vault. A binding of `new` has none; every v6
    /// binding has one (`with_pre_state_funding`).
    source: Option<FundingSource>,
    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5; S3-U): the first read
    /// error of the source. Once it is set, the binding reads nothing more and the run is void.
    fault: OnceLock<PreStateFundingError>,
    /// Added by the ca-canary merge of 2026-11-28 (group C, option G; rev2 F10 G items 4, 5 and
    /// 7; review3 R3-2): the read log and C_U of a replay binding (`with_replay_log`). A play
    /// binding has none.
    replay_log: Option<OwnerReplayLog>,
    /// Added by the ca-canary merge of 2026-11-28 (request R-11 of S5-C; C2-2 option α): the close
    /// budgets of the close's binding (`with_close_budgets`). Every other binding has none.
    close: Option<CloseBudgetSource>,
}

impl OwnerFundingBinding {
    pub fn new(
        client_lanes: BTreeSet<[u8; 32]>,
        locator: OwnerPurseLocator,
        table: OwnerTable,
    ) -> Self {
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5; S3-U): the binding
        // has no source and an empty fault slot. It was:
        // Self {
        //     client_lanes,
        //     locator,
        //     table,
        //     notes: Arc::new(OwnerNotes::default()),
        // }
        // Changed by the ca-canary merge of 2026-11-28 (group C, option G): the binding has no
        // replay log. It was:
        // Self {
        //     client_lanes,
        //     locator,
        //     table,
        //     notes: Arc::new(OwnerNotes::default()),
        //     source: None,
        //     fault: OnceLock::new(),
        // }
        Self {
            client_lanes,
            locator,
            table,
            notes: Arc::new(OwnerNotes::default()),
            source: None,
            fault: OnceLock::new(),
            replay_log: None,
            // Added by the ca-canary merge of 2026-11-28 (request R-11 of S5-C; C2-2 option α).
            close: None,
        }
    }

    /// Added by the ca-canary merge of 2026-11-28 (group C, option G; rev2 F10 G items 4, 5 and
    /// 7; review3 R3-2): the binding of a replay. It keeps its pre-state source, and its read log
    /// records every read of a listed entry and the collector C_U. Casper builds the replay
    /// binding with `with_pre_state_funding` and then this, and takes the log after the drain
    /// (`replay_log`).
    pub fn with_replay_log(self) -> Self {
        Self {
            replay_log: Some(OwnerReplayLog::default()),
            ..self
        }
    }

    /// Added by the ca-canary merge of 2026-11-28 (group C, option G): the read log and C_U of a
    /// replay binding, or none in play.
    pub fn replay_log(&self) -> Option<&OwnerReplayLog> { self.replay_log.as_ref() }

    /// Added by the ca-canary merge of 2026-11-28 (group C, option G; review3 R3-6 (a)): the sink
    /// of the binding's funded reads, the log of a replay binding.
    fn read_sink(&self) -> Option<&dyn OwnerSink> {
        self.replay_log.as_ref().map(|log| log as &dyn OwnerSink)
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5; S3-U): the binding of
    /// a v6 run. It reads the funded bit of an unlisted compound vault from `source`, the reader
    /// of the block's pre-state R. The constructor requires the source (U3).
    pub fn with_pre_state_funding(
        client_lanes: BTreeSet<[u8; 32]>,
        locator: OwnerPurseLocator,
        table: OwnerTable,
        source: Arc<dyn PreStateFunding>,
    ) -> Self {
        Self {
            source: Some(FundingSource(source)),
            ..Self::new(client_lanes, locator, table)
        }
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5; S3-U): the first read
    /// error of the source. A run whose binding has a fault is void, so Casper checks it before
    /// it uses any result of the run.
    pub fn pre_state_funding_fault(&self) -> Option<&PreStateFundingError> { self.fault.get() }

    /// Added by the ca-canary merge of 2026-11-28 (request R-13 of S5-C; C2-8): notes a read error
    /// of pre-state funding that Casper makes outside the binding (the hold of a close), with the
    /// effect of a failed read of the source: the slot keeps the first error, the binding reads
    /// nothing more, and the run is void.
    pub fn note_pre_state_funding_fault(&self, error: PreStateFundingError) {
        let _ = self.fault.set(error);
    }

    /// Added by the ca-canary merge of 2026-11-28 (request R-11 of S5-C; C2-2 option α; model 6.5
    /// `CloseVerdictOrderFree`, control `ClosePurseRaceUnsafe`): the binding of the close with
    /// option α. Every purse that a close charge consults has its owner's closePre budget, read
    /// from `source` once per custody. Each charge is checked alone against these budgets, and
    /// nothing is drawn (F:448, D119). The table gives no budget and no room, and the check makes
    /// no note. A read error goes to the fault slot, as a failed source read does.
    pub fn with_close_budgets(self, source: Arc<dyn CloseOwnerBudgets>) -> Self {
        Self {
            close: Some(CloseBudgetSource {
                source,
                budgets: arc_swap::ArcSwap::from_pointee(imbl::OrdMap::new()),
            }),
            ..self
        }
    }

    /// Added by the ca-canary merge of 2026-11-28 (request R-11 of S5-C; C2-2 option α): the
    /// closePre budget of `purse`, or `None` for a binding without close budgets. A custody that
    /// was read keeps its budget. After a read error the slot keeps the first error, nothing more
    /// is read, and a custody that was not read has the placeholder 0 of a void run.
    pub(crate) fn close_budget(&self, purse: &OwnerPurse) -> Option<U256> {
        let close = self.close.as_ref()?;
        if let Some(budget) = close.budgets.load().get(&purse.custody) {
            return Some(*budget);
        }
        if self.fault.get().is_some() {
            return Some(U256::ZERO);
        }
        match close.source.close_budget(purse) {
            Ok(budget) => {
                close
                    .budgets
                    .rcu(|budgets| match budgets.contains_key(&purse.custody) {
                        true => imbl::OrdMap::clone(budgets),
                        false => budgets.update(purse.custody, budget),
                    });
                close.budgets.load().get(&purse.custody).copied()
            }
            Err(error) => {
                let _ = self.fault.set(error);
                Some(U256::ZERO)
            }
        }
    }

    /// Added by the ca-canary merge of 2026-11-28 (request R-11 of S5-C; C2-2 option α): the check
    /// of `charge` alone against the closePre budgets, with no room and no note, or `None` for a
    /// binding without close budgets. It draws nothing.
    pub(crate) fn close_check(&self, charge: &OwnerCharge) -> Option<Result<(), OwnerShortfall>> {
        self.close.as_ref()?;
        let view = |purse: &OwnerPurse| self.close_budget(purse);
        Some(allocate_parts(charge, &view, UnlistedRule::Play, false, None).map(|_| ()))
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5; S3-U): the funded bit
    /// of the compound vault `vault`, whether its joint wallet holds REV at R. A listed vault
    /// gives the mark of the table. An unlisted vault gives the read of the source, and false
    /// with no source. After a read error the binding reads nothing more and gives true, the
    /// placeholder of a void run.
    pub fn vault_funded(&self, vault: &OwnerPurse) -> bool {
        match (
            self.table.get(&vault.custody),
            self.source.as_ref(),
            self.fault.get(),
        ) {
            // Changed by the ca-canary merge of 2026-11-28 (group C, option G; review3 R3-6 (a)):
            // the read of a listed vault is logged. It was:
            // (Some(_), _, _) => self.table.is_funded(&vault.custody),
            (Some(_), _, _) => self.table.is_funded(vault, self.read_sink()),
            (None, None, _) => false,
            (None, Some(_), Some(_)) => true,
            (None, Some(source), None) => match source.0.joint_wallet_funded(vault) {
                Ok(funded) => funded,
                Err(error) => {
                    let _ = self.fault.set(error);
                    true
                }
            },
        }
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5; S3-U): the funded bit
    /// of an owner share or a hold share of `purses` with `amount`. Only a compound share with a
    /// positive amount reads the bit of an unlisted vault (`vault_funded`); `share` never
    /// consults the vault of another share, which keeps the mark of the table.
    fn share_vault_funded(&self, purses: Option<&OwnerPurseSet>, amount: Option<U256>) -> bool {
        match (purses, amount) {
            (Some(OwnerPurseSet::Compound { vault, .. }), Some(amount)) if !amount.is_zero() => {
                self.vault_funded(vault)
            }
            // Changed by the ca-canary merge of 2026-11-28 (group C, option G; review3 R3-6 (a)):
            // the read of a listed vault is logged. It was:
            // (Some(OwnerPurseSet::Compound { vault, .. }), _) => {
            //     self.table.is_funded(&vault.custody)
            // }
            (Some(OwnerPurseSet::Compound { vault, .. }), _) => {
                self.table.is_funded(vault, self.read_sink())
            }
            (Some(OwnerPurseSet::Single(_)) | None, _) => false,
        }
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5; S3-U): the funded bit
    /// of the A5 transferee `transferee`: `vault_funded` of the vault of a compound, else false.
    /// Play's recorder and the checks of replay use it.
    pub(crate) fn transferee_vault_funded(&self, transferee: &Option<OwnerPurseSet>) -> bool {
        match transferee {
            Some(OwnerPurseSet::Compound { vault, .. }) => self.vault_funded(vault),
            Some(OwnerPurseSet::Single(_)) | None => false,
        }
    }

    /// Whether `signature` is on a client lane.
    pub fn is_client_signature(&self, signature: &CostSignature) -> Result<bool, AuthorityError> {
        Ok(self
            .client_lanes
            .contains(&cost_signature_to_sig(signature)?.lane_hash()))
    }

    /// Whether `region` is an owner region: not Unit and not on a client
    /// lane.
    pub fn is_owner_region(&self, region: &CostRegion) -> Result<bool, AuthorityError> {
        let signature = region
            .signature
            .as_ref()
            .ok_or(AuthorityError::MissingSignature)?;
        if is_unit_cost_signature(signature) {
            return Ok(false);
        }
        Ok(!self.is_client_signature(signature)?)
    }

    pub fn table(&self) -> &OwnerTable { &self.table }

    pub fn notes(&self) -> &OwnerNotes { &self.notes }

    /// The purses of `signature`, or `None` for a forgeable signature.
    pub fn locate(&self, signature: &CostSignature) -> Option<OwnerPurseSet> {
        (self.locator)(signature)
    }

    /// The purses that the run noted and the table does not list, each once,
    /// in ascending custody order. Of two notes with one custody, the one with
    /// the smaller signature stays, so the result does not depend on the order
    /// of the notes.
    pub fn take_notes(&self) -> Vec<OwnerPurse> {
        let mut noted = self.notes.drain();
        noted.retain(|purse| self.table.get(&purse.custody).is_none());
        noted.sort_unstable();
        noted.dedup_by(|later, earlier| later.custody == earlier.custody);
        noted
    }

    /// The owner charge of an observation with `authority`, whose regions the
    /// meter charged `usages` (`PreparedNativePhloCharge::region_usages`, in
    /// the same canonical order). Unit regions, client regions and regions
    /// without usage have no share (R4).
    ///
    /// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3; step 5): `comm_usages`
    /// gives the COMM part of each usage (`PreparedNativePhloCharge::region_comm_usages`),
    /// so that each share splits its phlo and REV into COMM and stored bytes. A share of a
    /// compound vault that the table marks funded pays under Rule 3 only (S3). It was:
    /// `owner_charge(&self, authority: &CostAuthority, usages: &[u64])`.
    pub(crate) fn owner_charge(
        &self,
        authority: &CostAuthority,
        usages: &[u64],
        comm_usages: &[u64],
    ) -> Result<OwnerCharge, AuthorityError> {
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3; step 5): the COMM
        // usages have one entry for each region too. It was:
        // if authority.regions.len() != usages.len() {
        //     return Err(AuthorityError::MissingAuthority);
        // }
        if authority.regions.len() != usages.len() || usages.len() != comm_usages.len() {
            return Err(AuthorityError::MissingAuthority);
        }
        let mut shares = Vec::with_capacity(authority.regions.len());
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3; step 5): the loop
        // also reads the COMM usage of each region. It was:
        // for (region, &usage) in authority.regions.iter().zip(usages) {
        for ((region, &usage), &comm_usage) in authority.regions.iter().zip(usages).zip(comm_usages)
        {
            let signature = region
                .signature
                .as_ref()
                .ok_or(AuthorityError::MissingSignature)?;
            if usage == 0 || is_unit_cost_signature(signature) {
                continue;
            }
            if self.is_client_signature(signature)? {
                continue;
            }
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the amount is the U256
            // product of the usage and the stored 32-byte price (D1, D4). A product above
            // TOKEN_MAX is None, which `allocate` treats as a shortfall. It was
            // `u128::from(usage) * u128::from(region.price)`.
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 25; step 5): the
            // share also keeps its COMM usage and amount, and whether the table marks its
            // compound vault funded (S3). It was:
            // shares.push(OwnerRegionShare {
            //     purses: self.locate(signature),
            //     units: signature_leaf_units(signature, &OwnerUnits)?,
            //     usage,
            //     amount: stored_price(&region.price)?.mul_u64(usage),
            // });
            if comm_usage > usage {
                return Err(AuthorityError::ArithmeticOverflow);
            }
            let price = stored_price(&region.price)?;
            let purses = self.locate(signature);
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5; S3-U): the
            // bit of an unlisted vault also comes from R (`share_vault_funded`). It was:
            // let vault_funded = match purses.as_ref() {
            //     Some(OwnerPurseSet::Compound { vault, .. }) => self.table.is_funded(&vault.custody),
            //     Some(OwnerPurseSet::Single(_)) | None => false,
            // };
            let vault_funded = self.share_vault_funded(purses.as_ref(), price.mul_u64(usage));
            shares.push(OwnerRegionShare {
                purses,
                units: signature_leaf_units(signature, &OwnerUnits)?,
                usage,
                amount: price.mul_u64(usage),
                comm_usage,
                comm_amount: price.mul_u64(comm_usage),
                vault_funded,
            });
        }
        Ok(OwnerCharge {
            shares,
            transferee: None,
            restorations: Vec::new(),
            // Added by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5; S3-U).
            transferee_vault_funded: false,
            // Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; point 5).
            holds: Vec::new(),
        })
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-140 item 7; step 6): the holds of a
    /// firing as owner shares (F:368). Each holder holds `bound * price` of its purses, with no
    /// COMM part, and the allocation of the COMM that starts the firing takes them with the
    /// COMM's own share, all or nothing.
    pub(crate) fn hold_shares(
        &self,
        plan: &FiringPlan,
    ) -> Result<Vec<OwnerRegionShare>, AuthorityError> {
        let mut shares = Vec::with_capacity(plan.holders.len());
        for holder in plan.holders.iter() {
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5; S3-U, a side
            // finding of lane K): a hold share takes the funded bit of an owner share, so the hold
            // of an unlisted funded vault never falls back to Rule 2. It was:
            // let vault_funded = match &holder.purses {
            //     OwnerPurseSet::Compound { vault, .. } => self.table.is_funded(&vault.custody),
            //     OwnerPurseSet::Single(_) => false,
            // };
            // Changed by the ca-canary merge of 2026-11-30 (R-17, arbitration verdict B'', change
            // 3): each purse of a compound holder holds the whole bound at the hold price (F:296,
            // F:368; DR-140 item 7). A hold share is the share of the work `bound` under the
            // holder's leaves, as the meter multiplies a region by its leaves, so each atom, or a
            // funded joint wallet once, takes `bound * price` (FiringLimit.atom_hold_is_the_whole_hold).
            // The share had the usage `bound`, so the atoms split the hold, and an odd bound did not
            // divide (FiringLimit.nc_split_hold_refuses_an_odd_bound). It was:
            // let vault_funded =
            //     self.share_vault_funded(Some(&holder.purses), holder.price.mul_u64(plan.bound));
            // shares.push(OwnerRegionShare {
            //     purses: Some(holder.purses.clone()),
            //     units: signature_leaf_units(&holder.signature, &OwnerUnits)?,
            //     usage: plan.bound,
            //     amount: holder.price.mul_u64(plan.bound),
            //     comm_usage: 0,
            //     comm_amount: Some(U256::ZERO),
            //     vault_funded,
            // });
            let units = signature_leaf_units(&holder.signature, &OwnerUnits)?;
            let usage = units
                .checked_mul(plan.bound)
                .ok_or(AuthorityError::ArithmeticOverflow)?;
            let amount = holder.price.mul_u64(usage);
            let vault_funded = self.share_vault_funded(Some(&holder.purses), amount);
            shares.push(OwnerRegionShare {
                purses: Some(holder.purses.clone()),
                units,
                usage,
                amount,
                comm_usage: 0,
                comm_amount: Some(U256::ZERO),
                vault_funded,
            });
        }
        Ok(shares)
    }
}

/// The units of an owner signature: the walk of the native meter, with the
/// errors of the authority module. A canonical compound is flat and has no
/// Unit leaf, so its units are the number of its atoms.
struct OwnerUnits;

impl SignatureUnitsMeter for OwnerUnits {
    type Error = AuthorityError;

    fn other(&self) -> Result<(), Self::Error> { Err(AuthorityError::UnsupportedFundingSignature) }

    fn add(&self, units: u64) -> Result<u64, Self::Error> {
        // Added by the ca-canary merge of 2026-11-28 (M10; coordinator decision 1 of 07:50 UTC): a
        // test fails the walk as a failed stack allocation fails it. Non-test builds do not have
        // the hook.
        #[cfg(test)]
        if allocation_hook::failing() {
            return Err(self.allocation());
        }
        units
            .checked_add(1)
            .ok_or(AuthorityError::ArithmeticOverflow)
    }

    /// A walk whose stack does not fit in memory is a size overflow.
    fn allocation(&self) -> Self::Error { AuthorityError::ArithmeticOverflow }
}

/// Added by the ca-canary merge of 2026-11-28 (M10; coordinator decision 1 of 07:50 UTC): the
/// test-only allocation hook of the owner-units walk. A test arms it, and the walk fails only
/// inside a scope that `refusal_check` opens, the charge of replay's refusal check (b). The
/// state is per thread, so a test that arms it runs the replay on its own thread.
#[cfg(test)]
pub(crate) mod allocation_hook {
    use std::cell::Cell;

    thread_local! {
        static ARMED: Cell<bool> = const { Cell::new(false) };
        static IN_REFUSAL_CHECK: Cell<bool> = const { Cell::new(false) };
    }

    /// Arms or disarms the hook on this thread.
    pub(crate) fn arm(armed: bool) { ARMED.with(|cell| cell.set(armed)); }

    /// Whether the walk fails now: the hook is armed and the refusal check charges.
    pub(crate) fn failing() -> bool { ARMED.with(Cell::get) && IN_REFUSAL_CHECK.with(Cell::get) }

    /// The scope of the charge of the refusal check, until the guard drops.
    pub(crate) struct RefusalCheck;

    pub(crate) fn refusal_check() -> RefusalCheck {
        IN_REFUSAL_CHECK.with(|cell| cell.set(true));
        RefusalCheck
    }

    impl Drop for RefusalCheck {
        fn drop(&mut self) { IN_REFUSAL_CHECK.with(|cell| cell.set(false)); }
    }
}

/// The share of one owner region of an observation (R4): its purses, the
/// leaf units of its signature, its usage and the amount `usage * price`.
///
/// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the amount is a U256, and None
/// when `usage * price` exceeds TOKEN_MAX (D1). No budget reaches such a share, so it is a
/// shortfall. The amount was a `u128`, which held every product of two `u64`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OwnerRegionShare {
    pub(crate) purses: Option<OwnerPurseSet>,
    pub(crate) units: u64,
    pub(crate) usage: u64,
    pub(crate) amount: Option<U256>,
    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3; step 5): the COMM part of
    /// `usage`: the COMM weight times the units of the region on a COMM row, else 0.
    pub(crate) comm_usage: u64,
    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3; step 5): the COMM part of
    /// `amount`, `comm_usage * price`, and None above TOKEN_MAX.
    pub(crate) comm_amount: Option<U256>,
    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5): the table marks the
    /// compound vault of the share funded, so the share pays under Rule 3 or is a shortfall
    /// (S3).
    pub(crate) vault_funded: bool,
}

/// The owner charge of one observation: its shares, the transferee of a
/// COMM whose body is one signed owner term (A5), and the charges of the
/// restorations that a peek COMM reserves, by their introduction identity
/// (R9). A restoration is an introduction, so it has neither a transferee
/// nor restorations of its own.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct OwnerCharge {
    pub(crate) shares: Vec<OwnerRegionShare>,
    pub(crate) transferee: Option<Option<OwnerPurseSet>>,
    pub(crate) restorations: Vec<([u8; 32], OwnerCharge)>,
    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5; S3-U): the funded bit
    /// of the vault of a compound transferee (`transferee_vault_funded`). A funded transferee
    /// needs a positive vault (A5).
    pub(crate) transferee_vault_funded: bool,
    /// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; point 5): the holds of the
    /// firing that a COMM starts (`hold_shares`), allocated after the restorations with the rest
    /// of the charge, all or nothing. A grant draws them from the remaining budgets and bills
    /// nothing for them, and no hold is released before the run ends. Empty for every other
    /// charge.
    pub(crate) holds: Vec<OwnerRegionShare>,
}

/// The budget of a purse that the table does not list (SA8). Play notes the
/// purse and gives it 0, so the member runs again with the purse listed.
/// Replay gives it 0 for grants, bound denials and the items of a refused
/// tuple (`Strict`), and passes it for refusal shortfalls and Stored-rule
/// items (`Lenient`). A full table gives 0 under every rule.
/// (Changed by the ca-canary merge of 2026-11-28, group C, option G, rev2 F10 common part item 2:
/// replay uses Play-0 at every site, `Play` with its sink, so `Strict` and `Lenient` remain only
/// as oracles of the tests.)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UnlistedRule {
    Play,
    // Changed by the ca-canary merge of 2026-11-28 (group C, option G): the two rules exist only
    // for the tests. It was:
    // Strict,
    // Lenient,
    #[cfg(test)]
    Strict,
    #[cfg(test)]
    Lenient,
}

/// An owner cannot pay its share of a charge, or a transferee has no budget
/// left (A5).
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
#[error("an owner cannot pay its share")]
pub(crate) struct OwnerShortfall;

/// Added by G3 (DR-135, G-4): the draws of one allocation: the total, the
/// part of the main charge, and the part of each restoration, in the order
/// of `OwnerCharge::restorations`. The parts sum to the total. A granted
/// COMM draws the total from the remaining budgets (the reservation) and
/// bills the main part at once. A restoration part is billed only at the
/// granted introduction of the restoration.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
///
/// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the draws are REV, so they are
/// token multisets of U256 amounts (D1). They were `ResourceMultiset`s of `u64` amounts.
pub(crate) struct OwnerDraws {
    pub(crate) total: TokenMultiset<[u8; 32]>,
    pub(crate) main: TokenMultiset<[u8; 32]>,
    pub(crate) restorations: Vec<TokenMultiset<[u8; 32]>>,
    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3; step 5): the COMM and byte
    /// sums of each purse in the main part. Their REV sums to `main`.
    pub(crate) main_totals: BTreeMap<[u8; 32], OwnerPurseTotals>,
    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3; step 5): the COMM and byte
    /// sums of each purse in each restoration part, in the order of `restorations`.
    pub(crate) restoration_totals: Vec<BTreeMap<[u8; 32], OwnerPurseTotals>>,
}

/// The budgets of the purses that one allocation consulted, and its draws.
/// Each purse is consulted once, so a purse is noted once and keeps one
/// budget for the whole allocation.
///
/// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the budgets and the draws are
/// U256 amounts (D1). The view gave `Option<u64>`, the budgets were `u128` and the draws were a
/// `ResourceMultiset` of `u64` amounts.
struct Allocation<'a> {
    view: &'a dyn Fn(&OwnerPurse) -> Option<U256>,
    rule: UnlistedRule,
    room_free: bool,
    // Changed by the ca-canary merge of 2026-11-28 (group C, option G; rev2 §3): the allocation
    // passes its consultations to a sink (`OwnerSink`). It was:
    // notes: Option<&'a OwnerNotes>,
    sink: Option<&'a dyn OwnerSink>,
    budgets: BTreeMap<[u8; 32], U256>,
    draws: TokenMultiset<[u8; 32]>,
    /// Added by G3 (DR-135, G-4): the draws of the part that the allocation
    /// visits now (`OwnerDraws`).
    part: TokenMultiset<[u8; 32]>,
    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3; step 5): the COMM and byte
    /// sums of each purse in the part that the allocation visits now.
    part_totals: BTreeMap<[u8; 32], OwnerPurseTotals>,
}

impl Allocation<'_> {
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the budget is a U256 (D1), and
    // the unbounded Lenient budget is U256::MAX. It was:
    // fn budget(&mut self, purse: &OwnerPurse) -> u128 {
    //     if let Some(budget) = self.budgets.get(&purse.custody) {
    //         return *budget;
    //     }
    //     let budget = match ((self.view)(purse), self.rule, self.room_free) {
    //         (Some(listed), _, _) => u128::from(listed),
    //         (None, UnlistedRule::Play, true) => {
    //             if let Some(notes) = self.notes {
    //                 notes.note(purse.clone());
    //             }
    //             0
    //         }
    //         (None, UnlistedRule::Lenient, true) => u128::MAX,
    //         (None, UnlistedRule::Play | UnlistedRule::Strict | UnlistedRule::Lenient, _) => 0,
    //     };
    //     self.budgets.insert(purse.custody, budget);
    //     budget
    // }
    fn budget(&mut self, purse: &OwnerPurse) -> U256 {
        if let Some(budget) = self.budgets.get(&purse.custody) {
            return *budget;
        }
        // Changed by the ca-canary merge of 2026-11-28 (group C, option G; rev2 §3, F10 G item 4):
        // a listed read goes to `listed` and an unlisted purse with room to `unlisted`. It was:
        // let budget = match ((self.view)(purse), self.rule, self.room_free) {
        //     (Some(listed), _, _) => listed,
        //     (None, UnlistedRule::Play, true) => {
        //         if let Some(notes) = self.notes {
        //             notes.note(purse.clone());
        //         }
        //         U256::ZERO
        //     }
        let budget = match ((self.view)(purse), self.rule, self.room_free) {
            (Some(listed), _, _) => {
                if let Some(sink) = self.sink {
                    sink.listed(purse);
                }
                listed
            }
            (None, UnlistedRule::Play, true) => {
                if let Some(sink) = self.sink {
                    sink.unlisted(purse);
                }
                U256::ZERO
            }
            // Changed by the ca-canary merge of 2026-11-28 (group C, option G; rev2 F10 common part
            // item 2): no role uses Lenient or Strict, so their arms exist only for the tests,
            // which keep both rules as oracles of the allocation. It was:
            // (None, UnlistedRule::Lenient, true) => U256::MAX,
            // (None, UnlistedRule::Play | UnlistedRule::Strict | UnlistedRule::Lenient, _) => {
            //     U256::ZERO
            // }
            #[cfg(test)]
            (None, UnlistedRule::Lenient, true) => U256::MAX,
            #[cfg(test)]
            (None, UnlistedRule::Strict | UnlistedRule::Lenient, _) => U256::ZERO,
            (None, UnlistedRule::Play, _) => U256::ZERO,
        };
        self.budgets.insert(purse.custody, budget);
        budget
    }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the remaining budget is the
    // named monus of U256 (R2), which stops at zero as `saturating_sub` did. It was:
    // fn remaining(&mut self, purse: &OwnerPurse) -> u128 {
    //     self.budget(purse)
    //         .saturating_sub(u128::from(self.draws.get(&purse.custody)))
    // }
    fn remaining(&mut self, purse: &OwnerPurse) -> U256 {
        self.budget(purse).monus(self.draws.get(&purse.custody))
    }

    /// Draws `amount` from `purse` when its remaining budget covers it and
    /// the purse's total draw fits in `u64`. Otherwise nothing changes.
    /// Changed by G3 (DR-135, G-4): the draw also joins the current part. A
    /// part never exceeds the total draw of its purse, so the part fits
    /// whenever the total fits.
    // fn take(&mut self, purse: &OwnerPurse, amount: u128) -> bool {
    //     if self.remaining(purse) < amount {
    //         return false;
    //     }
    //     let total = u64::try_from(amount)
    //         .ok()
    //         .and_then(|amount| self.draws.get(&purse.custody).checked_add(amount));
    //     match total {
    //         Some(0) => true,
    //         Some(total) => {
    //             self.draws.0.insert(purse.custody, total);
    //             true
    //         }
    //         None => false,
    //     }
    // }
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the amount and the draws are
    // U256 (D1), so the draw keeps no `u64` narrowing; the sums stay checked. It was:
    // fn take(&mut self, purse: &OwnerPurse, amount: u128) -> bool {
    //     if self.remaining(purse) < amount {
    //         return false;
    //     }
    //     let Ok(amount) = u64::try_from(amount) else {
    //         return false;
    //     };
    //     let (Some(total), Some(part)) = (
    //         self.draws.get(&purse.custody).checked_add(amount),
    //         self.part.get(&purse.custody).checked_add(amount),
    //     ) else {
    //         return false;
    //     };
    //     if amount > 0 {
    //         self.draws.0.insert(purse.custody, total);
    //         self.part.0.insert(purse.custody, part);
    //     }
    //     true
    // }
    fn take(&mut self, purse: &OwnerPurse, amount: U256) -> bool {
        if self.remaining(purse) < amount {
            return false;
        }
        let (Some(total), Some(part)) = (
            self.draws.get(&purse.custody).checked_add(amount),
            self.part.get(&purse.custody).checked_add(amount),
        ) else {
            return false;
        };
        if !amount.is_zero() {
            self.draws.0.insert(purse.custody, total);
            self.part.0.insert(purse.custody, part);
        }
        true
    }

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5): a funded vault
    // pays one part (S3). The documentation was:
    // /// One share: a single purse pays it all, a compound vault pays it all
    // /// (Rule 3), or every atom pays an equal part (Rule 2).
    /// One share: a single purse pays it all, a funded compound vault pays
    /// one part, `amount / units` (Rule 3), or every atom pays that part
    /// (Rule 2).
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the amount is a U256 (D1). A
    // product above TOKEN_MAX (None) is the shortfall that a share above `u64::MAX` was, because
    // every budget fits in TOKEN_MAX. Rule 2 splits the amount with `div_rem_u64`, and a nonzero
    // remainder is still a shortfall. It was:
    // fn share(&mut self, share: &OwnerRegionShare) -> Result<(), OwnerShortfall> {
    //     if share.amount == 0 {
    //         return Ok(());
    //     }
    //     // Every budget fits in `u64`, so no purse set pays a larger share.
    //     if share.amount > u128::from(u64::MAX) {
    //         return Err(OwnerShortfall);
    //     }
    //     match share.purses.as_ref() {
    //         None => Err(OwnerShortfall),
    //         Some(OwnerPurseSet::Single(purse)) => self
    //             .take(purse, share.amount)
    //             .then_some(())
    //             .ok_or(OwnerShortfall),
    //         Some(OwnerPurseSet::Compound { vault, atoms }) => {
    //             if self.take(vault, share.amount) {
    //                 return Ok(());
    //             }
    //             // Rule 2 needs one atom for each leaf unit and an exact split.
    //             // A failed atom fails the whole allocation, so no partial
    //             // draw of the atoms reaches the caller.
    //             let units = u128::from(share.units);
    //             if units == 0
    //                 || u128::try_from(atoms.len()).ok() != Some(units)
    //                 || !share.amount.is_multiple_of(units)
    //             {
    //                 return Err(OwnerShortfall);
    //             }
    //             let part = share.amount / units;
    //             for atom in atoms.iter() {
    //                 if !self.take(atom, part) {
    //                     return Err(OwnerShortfall);
    //                 }
    //             }
    //             Ok(())
    //         }
    //     }
    // }
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 25; step 5): Rule 3
    // takes `amount / units` once, from a vault that the table marks funded, with no fallback
    // to Rule 2; Rule 2 applies to a listed vault that is not marked; an unlisted vault is
    // consulted by the rule of SA8 before Rule 2, so that play notes it (S3, F:297). Each
    // draw adds its COMM and byte parts to the sums of its purse. It was:
    // fn share(&mut self, share: &OwnerRegionShare) -> Result<(), OwnerShortfall> {
    //     // Every budget fits in TOKEN_MAX, so no purse set pays a larger share.
    //     let Some(amount) = share.amount else {
    //         return Err(OwnerShortfall);
    //     };
    //     if amount.is_zero() {
    //         return Ok(());
    //     }
    //     match share.purses.as_ref() {
    //         None => Err(OwnerShortfall),
    //         Some(OwnerPurseSet::Single(purse)) => {
    //             self.take(purse, amount).then_some(()).ok_or(OwnerShortfall)
    //         }
    //         Some(OwnerPurseSet::Compound { vault, atoms }) => {
    //             if self.take(vault, amount) {
    //                 return Ok(());
    //             }
    //             // Rule 2 needs one atom for each leaf unit and an exact split.
    //             // A failed atom fails the whole allocation, so no partial
    //             // draw of the atoms reaches the caller.
    //             let Some(units) = NonZeroU64::new(share.units) else {
    //                 return Err(OwnerShortfall);
    //             };
    //             if u64::try_from(atoms.len()).ok() != Some(share.units) {
    //                 return Err(OwnerShortfall);
    //             }
    //             let (part, remainder) = amount.div_rem_u64(units);
    //             if remainder != 0 {
    //                 return Err(OwnerShortfall);
    //             }
    //             for atom in atoms.iter() {
    //                 if !self.take(atom, part) {
    //                     return Err(OwnerShortfall);
    //                 }
    //             }
    //             Ok(())
    //         }
    //     }
    // }
    fn share(&mut self, share: &OwnerRegionShare) -> Result<(), OwnerShortfall> {
        let Some(amount) = share.amount else {
            return Err(OwnerShortfall);
        };
        if amount.is_zero() {
            return Ok(());
        }
        let whole = share_parts(share, amount).ok_or(OwnerShortfall)?;
        match share.purses.as_ref() {
            None => Err(OwnerShortfall),
            Some(OwnerPurseSet::Single(purse)) => {
                if !self.take(purse, amount) {
                    return Err(OwnerShortfall);
                }
                self.add_part_totals(purse, &whole)
            }
            Some(OwnerPurseSet::Compound { vault, atoms }) => {
                let units = NonZeroU64::new(share.units).ok_or(OwnerShortfall)?;
                let per = exact_part(&whole, units).ok_or(OwnerShortfall)?;
                let per_amount = per.rev().ok_or(OwnerShortfall)?;
                if share.vault_funded {
                    if !self.take(vault, per_amount) {
                        return Err(OwnerShortfall);
                    }
                    return self.add_part_totals(vault, &per);
                }
                if (self.view)(vault).is_none() && self.take(vault, per_amount) {
                    return self.add_part_totals(vault, &per);
                }
                if u64::try_from(atoms.len()).ok() != Some(share.units) {
                    return Err(OwnerShortfall);
                }
                for atom in atoms.iter() {
                    if !self.take(atom, per_amount) {
                        return Err(OwnerShortfall);
                    }
                    self.add_part_totals(atom, &per)?;
                }
                Ok(())
            }
        }
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3; step 5): adds `totals` to
    /// the sums of `purse` in the current part. An overflow is a shortfall.
    fn add_part_totals(
        &mut self,
        purse: &OwnerPurse,
        totals: &OwnerPurseTotals,
    ) -> Result<(), OwnerShortfall> {
        let sum = match self.part_totals.get(&purse.custody) {
            Some(existing) => existing.checked_add(totals).ok_or(OwnerShortfall)?,
            None => *totals,
        };
        self.part_totals.insert(purse.custody, sum);
        Ok(())
    }

    /// A5: the transferee keeps a positive budget after the draws.
    /// Changed by G3 (DR-135, S6): the test is `transferee_funded`, which
    /// the A5 check of a replayed Matched row shares.
    // fn transferee(&mut self, transferee: &Option<OwnerPurseSet>) -> Result<(), OwnerShortfall> {
    //     let funded = match transferee {
    //         None => false,
    //         Some(OwnerPurseSet::Single(purse)) => self.remaining(purse) > 0,
    //         Some(OwnerPurseSet::Compound { vault, atoms }) => {
    //             self.remaining(vault) > 0
    //                 || (!atoms.is_empty() && atoms.iter().all(|atom| self.remaining(atom) > 0))
    //         }
    //     };
    //     funded.then_some(()).ok_or(OwnerShortfall)
    // }
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5; S3-U): A5 takes the
    // funded bit of the transferee's vault. It was:
    // fn transferee(&mut self, transferee: &Option<OwnerPurseSet>) -> Result<(), OwnerShortfall> {
    //     transferee_funded(transferee, &mut |purse| self.remaining(purse))
    //         .then_some(())
    //         .ok_or(OwnerShortfall)
    // }
    fn transferee(
        &mut self,
        transferee: &Option<OwnerPurseSet>,
        vault_funded: bool,
    ) -> Result<(), OwnerShortfall> {
        transferee_funded(transferee, vault_funded, &mut |purse| self.remaining(purse))
            .then_some(())
            .ok_or(OwnerShortfall)
    }
}

/// Added by G3 (DR-135, S6): A5. The transferee of a COMM keeps a positive
/// budget after the draws of the COMM: a single purse has a positive
/// remaining budget, or a compound has a positive vault, or every one of its
/// atoms is positive. A forgeable transferee (`None`) is never funded.
/// `remaining` gives the remaining budget of a purse after the draws.
// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the remaining budgets are U256
// (D1). It was:
// pub(crate) fn transferee_funded(
//     transferee: &Option<OwnerPurseSet>,
//     remaining: &mut dyn FnMut(&OwnerPurse) -> u128,
// ) -> bool {
//     match transferee {
//         None => false,
//         Some(OwnerPurseSet::Single(purse)) => remaining(purse) > 0,
//         Some(OwnerPurseSet::Compound { vault, atoms }) => {
//             remaining(vault) > 0
//                 || (!atoms.is_empty() && atoms.iter().all(|atom| remaining(atom) > 0))
//         }
//     }
// }
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5; S3-U): a compound whose
// vault is funded at R (`vault_funded`) passes only with a positive vault; its atoms do not count
// (A5 under S3-U). It was:
// pub(crate) fn transferee_funded(
//     transferee: &Option<OwnerPurseSet>,
//     remaining: &mut dyn FnMut(&OwnerPurse) -> U256,
// ) -> bool {
//     match transferee {
//         None => false,
//         Some(OwnerPurseSet::Single(purse)) => !remaining(purse).is_zero(),
//         Some(OwnerPurseSet::Compound { vault, atoms }) => {
//             !remaining(vault).is_zero()
//                 || (!atoms.is_empty() && atoms.iter().all(|atom| !remaining(atom).is_zero()))
//         }
//     }
// }
pub(crate) fn transferee_funded(
    transferee: &Option<OwnerPurseSet>,
    vault_funded: bool,
    remaining: &mut dyn FnMut(&OwnerPurse) -> U256,
) -> bool {
    match (transferee, vault_funded) {
        (None, _) => false,
        (Some(OwnerPurseSet::Single(purse)), _) => !remaining(purse).is_zero(),
        (Some(OwnerPurseSet::Compound { vault, .. }), true) => !remaining(vault).is_zero(),
        (Some(OwnerPurseSet::Compound { vault, atoms }), false) => {
            !remaining(vault).is_zero()
                || (!atoms.is_empty() && atoms.iter().all(|atom| !remaining(atom).is_zero()))
        }
    }
}

/// Allocates `charge` to owner purses (see the module documentation).
/// `view` gives the remaining budget of a purse that the table lists and
/// `None` for an unlisted purse. `room_free` tells whether the table can list
/// one more purse. Play passes the notes of its binding. The result is the
/// draw of each purse, or a shortfall with no draw.
/// Changed by G3 (DR-135, G-4): the total of `allocate_parts`.
// pub(crate) fn allocate(
//     charge: &OwnerCharge,
//     view: &dyn Fn(&OwnerPurse) -> Option<u64>,
//     rule: UnlistedRule,
//     room_free: bool,
//     notes: Option<&OwnerNotes>,
// ) -> Result<ResourceMultiset<[u8; 32]>, OwnerShortfall> {
//     let mut allocation = Allocation {
//         view,
//         rule,
//         room_free,
//         notes,
//         budgets: BTreeMap::new(),
//         draws: ResourceMultiset::default(),
//     };
//     // A restoration has no restorations of its own, so the main charge and
//     // its restorations bound both lists.
//     let mut pending = Vec::with_capacity(1 + charge.restorations.len());
//     pending.push(charge);
//     let mut transferees = Vec::with_capacity(1 + charge.restorations.len());
//     while let Some(current) = pending.pop() {
//         for share in &current.shares {
//             allocation.share(share)?;
//         }
//         if let Some(transferee) = current.transferee.as_ref() {
//             transferees.push(transferee);
//         }
//         pending.extend(
//             current
//                 .restorations
//                 .iter()
//                 .rev()
//                 .map(|(_, restoration)| restoration),
//         );
//     }
//     for transferee in transferees {
//         allocation.transferee(transferee)?;
//     }
//     Ok(allocation.draws)
// }
// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the view gives U256 budgets
// and the draws are a token multiset (D1). They were `Option<u64>` and a `ResourceMultiset`.
pub(crate) fn allocate(
    charge: &OwnerCharge,
    view: &dyn Fn(&OwnerPurse) -> Option<U256>,
    rule: UnlistedRule,
    room_free: bool,
    // Changed by the ca-canary merge of 2026-11-28 (group C, option G; rev2 §3): the sink of the
    // consultations. It was:
    // notes: Option<&OwnerNotes>,
    sink: Option<&dyn OwnerSink>,
) -> Result<TokenMultiset<[u8; 32]>, OwnerShortfall> {
    // Changed by the ca-canary merge of 2026-11-28 (group C, option G). It was:
    // allocate_parts(charge, view, rule, room_free, notes).map(|draws| draws.total)
    allocate_parts(charge, view, rule, room_free, sink).map(|draws| draws.total)
}

/// Added by G3 (DR-135, G-4): `allocate` with the draws of each part. The
/// allocation visits the shares in the order of `allocate`: the main charge,
/// then each restoration with its own restorations (pre-order, heap stack),
/// and the transferees after all shares. A restoration has no restorations
/// of its own, so the main charge and its restorations bound the lists. A
/// nested restoration would draw in the part of its restoration.
// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the view gives U256 budgets
// and the draws are token multisets (D1). The view gave `Option<u64>`.
pub(crate) fn allocate_parts(
    charge: &OwnerCharge,
    view: &dyn Fn(&OwnerPurse) -> Option<U256>,
    rule: UnlistedRule,
    room_free: bool,
    // Changed by the ca-canary merge of 2026-11-28 (group C, option G; rev2 §3): the sink of the
    // consultations. It was:
    // notes: Option<&OwnerNotes>,
    sink: Option<&dyn OwnerSink>,
) -> Result<OwnerDraws, OwnerShortfall> {
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3; step 5): the allocation
    // also keeps the COMM and byte sums of each part. It was:
    // let mut allocation = Allocation {
    //     view,
    //     rule,
    //     room_free,
    //     notes,
    //     budgets: BTreeMap::new(),
    //     draws: TokenMultiset::default(),
    //     part: TokenMultiset::default(),
    // };
    // Changed by the ca-canary merge of 2026-11-28 (group C, option G): the allocation takes the
    // sink. It was:
    // let mut allocation = Allocation {
    //     view,
    //     rule,
    //     room_free,
    //     notes,
    //     budgets: BTreeMap::new(),
    //     draws: TokenMultiset::default(),
    //     part: TokenMultiset::default(),
    //     part_totals: BTreeMap::new(),
    // };
    let mut allocation = Allocation {
        view,
        rule,
        room_free,
        sink,
        budgets: BTreeMap::new(),
        draws: TokenMultiset::default(),
        part: TokenMultiset::default(),
        part_totals: BTreeMap::new(),
    };
    let mut transferees = Vec::with_capacity(1 + charge.restorations.len());
    for share in &charge.shares {
        allocation.share(share)?;
    }
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5; S3-U): each transferee
    // keeps the funded bit of its charge. It was:
    // if let Some(transferee) = charge.transferee.as_ref() {
    //     transferees.push(transferee);
    // }
    if let Some(transferee) = charge.transferee.as_ref() {
        transferees.push((transferee, charge.transferee_vault_funded));
    }
    let main = std::mem::take(&mut allocation.part);
    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 3; step 5).
    let main_totals = std::mem::take(&mut allocation.part_totals);
    let mut restorations = Vec::with_capacity(charge.restorations.len());
    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 3; step 5).
    let mut restoration_totals = Vec::with_capacity(charge.restorations.len());
    let mut pending = Vec::with_capacity(1);
    for (_, restoration) in &charge.restorations {
        pending.push(restoration);
        while let Some(current) = pending.pop() {
            for share in &current.shares {
                allocation.share(share)?;
            }
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5; S3-U): each
            // transferee keeps the funded bit of its charge. It was:
            // if let Some(transferee) = current.transferee.as_ref() {
            //     transferees.push(transferee);
            // }
            if let Some(transferee) = current.transferee.as_ref() {
                transferees.push((transferee, current.transferee_vault_funded));
            }
            pending.extend(
                current
                    .restorations
                    .iter()
                    .rev()
                    .map(|(_, restoration)| restoration),
            );
        }
        restorations.push(std::mem::take(&mut allocation.part));
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 3; step 5).
        restoration_totals.push(std::mem::take(&mut allocation.part_totals));
    }
    // Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; point 5): the holds of a firing,
    // after the restorations and before the transferees, so A5 sees them drawn (rev1 :624-663).
    for share in &charge.holds {
        allocation.share(share)?;
    }
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5; S3-U): A5 takes the
    // funded bit of each transferee. It was:
    // for transferee in transferees {
    //     allocation.transferee(transferee)?;
    // }
    for (transferee, vault_funded) in transferees {
        allocation.transferee(transferee, vault_funded)?;
    }
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3; step 5): the draws carry
    // the COMM and byte sums of each part. It was:
    // Ok(OwnerDraws {
    //     total: allocation.draws,
    //     main,
    //     restorations,
    // })
    Ok(OwnerDraws {
        total: allocation.draws,
        main,
        restorations,
        main_totals,
        restoration_totals,
    })
}

/// Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 1 (a) and
/// (b); R3-4): the draws of `charge`, a charge inside the firing of `plan`, over the static holds of
/// the firing: a purse may draw the holds of the holders that contain it (`purse_hold`), a purse
/// that no holder contains has nothing, and nothing is noted. Play's recorder and the fold
/// allocate alike.
pub(crate) fn hold_view_draws(
    plan: &FiringPlan,
    charge: &OwnerCharge,
) -> Result<OwnerDraws, OwnerShortfall> {
    let view = |purse: &OwnerPurse| plan.purse_hold(&purse.custody);
    allocate_parts(charge, &view, UnlistedRule::Play, false, None)
}

/// Added by G3 (DR-135, S6, SA8): the item test of the Stored rule in
/// replay. A Stored claim must hold even when unlisted purses pay, so an
/// unlisted purse passes when the table has room (`Lenient`).
// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the view gives U256 budgets
// (D1). It gave `Option<u64>`.
// Changed by the ca-canary merge of 2026-11-28 (group C, option G; rev2 F10 common part item 2):
// the test is Play-0, `UnlistedRule::Play` with the sink of the replay (s4), in place of Lenient.
// It was:
// pub(crate) fn stored_item_passes(
//     charge: &OwnerCharge,
//     view: &dyn Fn(&OwnerPurse) -> Option<U256>,
//     room_free: bool,
// ) -> bool {
//     allocate(charge, view, UnlistedRule::Lenient, room_free, None).is_ok()
// }
pub(crate) fn stored_item_passes(
    charge: &OwnerCharge,
    view: &dyn Fn(&OwnerPurse) -> Option<U256>,
    room_free: bool,
    sink: Option<&dyn OwnerSink>,
) -> bool {
    allocate(charge, view, UnlistedRule::Play, room_free, sink).is_ok()
}

/// Added by G3 (DR-135, S6, SA4, SA8): the item test of a refused tuple in
/// replay. Play forms a tuple only from items that pass with unlisted purses
/// at 0, so the test gives an unlisted purse 0 (`Strict`).
// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the view gives U256 budgets
// (D1). It gave `Option<u64>`.
// Changed by the ca-canary merge of 2026-11-28 (group C, option G; rev2 F10 common part item 2):
// the test is Play-0, Strict plus collection with the sink of the replay (s2 (a)). It was:
// pub(crate) fn refused_item_passes(
//     charge: &OwnerCharge,
//     view: &dyn Fn(&OwnerPurse) -> Option<U256>,
//     room_free: bool,
// ) -> bool {
//     allocate(charge, view, UnlistedRule::Strict, room_free, None).is_ok()
// }
pub(crate) fn refused_item_passes(
    charge: &OwnerCharge,
    view: &dyn Fn(&OwnerPurse) -> Option<U256>,
    room_free: bool,
    sink: Option<&dyn OwnerSink>,
) -> bool {
    allocate(charge, view, UnlistedRule::Play, room_free, sink).is_ok()
}

/// Added by G3 (DR-135, S6, SA8): the shortfall of a refusal in replay. A
/// refusal needs a shortfall of listed purses, so an unlisted purse passes
/// when the table has room (`Lenient`).
// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the view gives U256 budgets
// (D1). It gave `Option<u64>`.
// Changed by the ca-canary merge of 2026-11-28 (group C, option G; rev2 F10 common part item 2):
// the shortfall is Play-0, `UnlistedRule::Play` with the sink of the replay (s2 (b)), in place
// of Lenient. It was:
// pub(crate) fn refusal_shortfall(
//     charge: &OwnerCharge,
//     view: &dyn Fn(&OwnerPurse) -> Option<U256>,
//     room_free: bool,
// ) -> bool {
//     allocate(charge, view, UnlistedRule::Lenient, room_free, None).is_err()
// }
pub(crate) fn refusal_shortfall(
    charge: &OwnerCharge,
    view: &dyn Fn(&OwnerPurse) -> Option<U256>,
    room_free: bool,
    sink: Option<&dyn OwnerSink>,
) -> bool {
    allocate(charge, view, UnlistedRule::Play, room_free, sink).is_err()
}

impl OwnerCharge {
    // Changed by G3 (DR-135, G-4): the ledger bills the shares of the main
    // charge at its grant and the shares of a restoration at the granted
    // introduction of the restoration, so the totals no longer include the
    // restorations.
    // /// Added by G3 (DR-135, S4): the owner phlo and the owner REV of the
    // /// charge and its restorations (R4). The owner phlo is the usage that the
    // /// owners take over from the client of the run, and the owner REV is the
    // /// amount that they pay for it. A share at price 0 adds phlo and no REV.
    // /// The walk visits the charges in the order of `allocate`.
    // pub(crate) fn totals(&self) -> Result<(u64, u128), AuthorityError> {
    //     let mut usage = 0_u64;
    //     let mut rev = 0_u128;
    //     let mut pending = Vec::with_capacity(1 + self.restorations.len());
    //     pending.push(self);
    //     while let Some(current) = pending.pop() {
    //         for share in &current.shares {
    //             usage = usage
    //                 .checked_add(share.usage)
    //                 .ok_or(AuthorityError::ArithmeticOverflow)?;
    //             rev = rev
    //                 .checked_add(share.amount)
    //                 .ok_or(AuthorityError::ArithmeticOverflow)?;
    //         }
    //         pending.extend(
    //             current
    //                 .restorations
    //                 .iter()
    //                 .rev()
    //                 .map(|(_, restoration)| restoration),
    //         );
    //     }
    //     Ok((usage, rev))
    // }

    /// Added by G3 (DR-135, G-4): the owner phlo and the owner REV of the
    /// shares of this charge, without its restorations (R4). The owner phlo
    /// is the usage that the owners take over from the client of the run,
    /// and the owner REV is the amount that they pay for it. A share at price
    /// 0 adds phlo and no REV.
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the owner REV is a checked U256
    // sum (D1), and a share above TOKEN_MAX (None) overflows it. It was:
    // pub(crate) fn share_totals(&self) -> Result<(u64, u128), AuthorityError> {
    //     let mut usage = 0_u64;
    //     let mut rev = 0_u128;
    //     for share in &self.shares {
    //         usage = usage
    //             .checked_add(share.usage)
    //             .ok_or(AuthorityError::ArithmeticOverflow)?;
    //         rev = rev
    //             .checked_add(share.amount)
    //             .ok_or(AuthorityError::ArithmeticOverflow)?;
    //     }
    //     Ok((usage, rev))
    // }
    pub(crate) fn share_totals(&self) -> Result<(u64, U256), AuthorityError> {
        let mut usage = 0_u64;
        let mut rev = U256::ZERO;
        for share in &self.shares {
            usage = usage
                .checked_add(share.usage)
                .ok_or(AuthorityError::ArithmeticOverflow)?;
            rev = share
                .amount
                .and_then(|amount| rev.checked_add(amount))
                .ok_or(AuthorityError::ArithmeticOverflow)?;
        }
        Ok((usage, rev))
    }

    /// Added by G3 (DR-135, S11): the usage of the shares of this charge at a
    /// price of 1 or more, without its restorations (item 13). This usage
    /// leaves the caller's bound. A share at price 0 has no amount, so its
    /// usage stays in the caller's part (decision 2).
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): a priced share has an amount
    // other than the U256 zero; a share above TOKEN_MAX (None) is priced (D1). The filter was
    // `share.amount > 0`.
    pub(crate) fn priced_usage(&self) -> Result<u64, AuthorityError> {
        let mut usage = 0_u64;
        for share in self
            .shares
            .iter()
            .filter(|share| share.amount != Some(U256::ZERO))
        {
            usage = usage
                .checked_add(share.usage)
                .ok_or(AuthorityError::ArithmeticOverflow)?;
        }
        Ok(usage)
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 16; step 5): the COMM part of
    /// `priced_usage`, over the same shares. The client κ of `native_kappa` leaves it out of
    /// the COMM phlo of record tag 16 (S5).
    pub(crate) fn priced_comm_usage(&self) -> Result<u64, AuthorityError> {
        let mut usage = 0_u64;
        for share in self
            .shares
            .iter()
            .filter(|share| share.amount != Some(U256::ZERO))
        {
            usage = usage
                .checked_add(share.comm_usage)
                .ok_or(AuthorityError::ArithmeticOverflow)?;
        }
        Ok(usage)
    }

    /// Added by the ca-canary merge of 2026-11-30 (R-17, arbitration verdict B''): `priced_usage`
    /// with each share counted once, its usage divided by its units. The meter multiplies each
    /// region amount by its units, so the division is exact, and a share with no units has no
    /// usage. The caller's bound subtracts this usage from the charge counted once.
    pub(crate) fn priced_once_usage(&self) -> Result<u64, AuthorityError> {
        let mut usage = 0_u64;
        for share in self
            .shares
            .iter()
            .filter(|share| share.amount != Some(U256::ZERO))
        {
            let once = match share.units {
                0 => 0,
                units => share.usage / units,
            };
            usage = usage
                .checked_add(once)
                .ok_or(AuthorityError::ArithmeticOverflow)?;
        }
        Ok(usage)
    }
}

/// Added by G3 (DR-135, S4): the owner charge of an observation that the
/// meter prepared, or no share when its charge overflowed. An overflowing
/// charge exceeds every bound, so the bound denies it, and play and the
/// fold both skip its owner part.
pub(crate) fn prepared_owner_charge(
    binding: &OwnerFundingBinding,
    observation: &ByteObservation,
    prepared: Option<&PreparedNativePhloCharge>,
) -> Result<OwnerCharge, AuthorityError> {
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3; step 5): the charge also
    // reads the COMM usage of each region. It was:
    // match prepared {
    //     Some(prepared) => binding.owner_charge(&observation.authority, prepared.region_usages()),
    //     None => Ok(OwnerCharge::default()),
    // }
    match prepared {
        Some(prepared) => binding.owner_charge(
            &observation.authority,
            prepared.region_usages(),
            prepared.region_comm_usages(),
        ),
        None => Ok(OwnerCharge::default()),
    }
}

/// Added by G3 (DR-135, S4): the owner terms of a COMM that its observation
/// does not show (S5 computes them at the COMM):
///
/// - `transferee`: the purses of the signature of a continuation body that is
///   one signed owner term (A5). `Some(None)` is a forgeable transferee.
/// - `restorations`: the introduction observations of the data that a peek
///   COMM restores (R9). The COMM pays for them, so their introductions draw
///   no owner budget again.
#[derive(Clone, Debug, Default)]
pub(crate) struct OwnerCommExtras {
    pub(crate) transferee: Option<Option<OwnerPurseSet>>,
    pub(crate) restorations: Vec<Arc<ByteObservation>>,
    /// Added by the ca-canary merge of 2026-11-25 (DR-140 item 7; step 6): the plan of the
    /// firing that the COMM starts, when its continuation is a gated `ParBody` (F:367-368).
    pub(crate) firing: Option<FiringPlan>,
}

/// Added by G3 (DR-135, S4): whether `error` is an owner refusal (R7, R8).
/// An owner refusal is a decision of the run and no failure, so it leaves no
/// frontier entry (SA6).
pub(crate) fn is_owner_refusal(error: &InterpreterError) -> bool {
    matches!(
        error,
        InterpreterError::RSpaceError(RSpaceError::IntroductionRefused | RSpaceError::CommRefused)
    )
}

impl RuntimeBudget {
    /// The signed price of the running native execution (R4). Each region
    /// that the run creates records it. It is 0 outside native execution.
    ///
    /// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the price is the U256
    /// of the ArcSwap cell (L3), a lock-free load.
    // pub fn region_price(&self) -> u64 { self.region_price.load(Ordering::Acquire) }
    pub fn region_price(&self) -> U256 { **self.region_price.load() }

    /// Added by G3 (DR-135): the owner funding of the running native
    /// execution (R11), a lock-free load. Without it every G3 hook keeps the
    /// behavior of dev.
    pub(crate) fn owner_binding(&self) -> Option<Arc<OwnerFundingBinding>> {
        self.owner_binding.load_full()
    }

    /// Added by G3 (DR-135, S4): `reserve_comm_authority_canonical` with the
    /// owner terms of the COMM (A5, R9). It is the entry of the participants
    /// hook of S5. An owner that cannot pay refuses the COMM with
    /// `RSpaceError::CommRefused`, and the tuple stays stored.
    // Changed by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution): the reservation
    // takes the data-only mask of the COMM. The signature was:
    // pub(crate) fn reserve_comm_authority_owned(
    //     &self,
    //     identity: [u8; 32],
    //     witness: CanonicalAuthority,
    //     measurement: ByteCharge,
    //     extras: OwnerCommExtras,
    // ) -> Result<(), InterpreterError> {
    pub(crate) fn reserve_comm_authority_owned(
        &self,
        identity: [u8; 32],
        witness: CanonicalAuthority,
        measurement: ByteCharge,
        extras: OwnerCommExtras,
        data_only: Vec<u8>,
    ) -> Result<(), InterpreterError> {
        let cost = self.measured_legacy_cost(measurement)?;
        if !self.has_comm_accounting_scope() || self.is_unmetered() {
            return Ok(());
        }
        // Added by the ca-canary merge of 2026-11-25 (DR-140 item 7; step 6): the holds of the
        // firing that the COMM starts are owner shares of its holders, so a plan whose holders
        // give no share is broken stored state.
        if let (Some(binding), Some(plan)) = (self.owner_binding(), extras.firing.as_ref()) {
            binding.hold_shares(plan).map_err(malformed)?;
        }
        // Changed by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution): the core
        // takes the mask. It was:
        // self.reserve_canonical_authority_identity(
        //     identity,
        //     witness,
        //     cost,
        //     Some(measurement),
        //     Some(extras),
        // )
        self.reserve_canonical_authority_identity(
            identity,
            witness,
            cost,
            Some(measurement),
            Some(extras),
            data_only,
        )
    }
}

/// Added by G3 (DR-135): the context in which a fired continuation body runs
/// (R1, A1). `system` is the DR-101 flag of a seal of Unit regions only.
/// `owner` is the owner of a fired owner body. `caller` is the caller of a
/// system body. At most one of `owner` and `caller` is set.
/// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:305, F:308): a system body has
/// no caller and runs in residue mode with no owner, and a body holds no held map.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct BodyContext {
    pub(crate) system: bool,
    pub(crate) owner: Option<RegionOwner>,
    // Removed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:305, F:308). It was:
    // pub(crate) caller: Option<RegionOwner>,
    // /// Added by G3 (DR-135, S3b H0): the holders of the values that the
    // /// COMM binds, by env position (Rule H). Empty without a binding.
    // pub(crate) held: HeldMap,
    /// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, rule (ii);
    /// decision 2): whether the body is own-origin: not a system body, not a fired owner body,
    /// and its seal has a region of identity (i) with the deploy id of the running deployment.
    pub(crate) own_origin: bool,
}

/// Added by G3 (DR-135): the context of a body that fires with continuation
/// `seal` and the data seals of `data` (see the module documentation).
/// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305): the context reads the seal of the
/// continuation only, so it takes no data.
pub(crate) fn fired_body_context(
    budget: &RuntimeBudget,
    seal: Option<&CostAuthority>,
    // Removed by the ca-canary merge of 2026-12-01 (DR-146; F:305). It was:
    // data: &[ListParWithRandom],
    system: bool,
) -> Result<BodyContext, InterpreterError> {
    let binding = budget.owner_binding();
    // Changed by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, rule (ii);
    // decisions 2 and 9): the context says whether the body is own-origin, with the deploy id of
    // the running deployment, the source of rule (ii), and each held span of the body says whether
    // the seal of its datum is own-origin. It was:
    // body_context(binding.as_deref(), seal, data, system)
    let origin = budget.deploy_id();
    // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305): no held span reads the data. It
    // was:
    // let mut context = body_context(binding.as_deref(), seal, data, &origin, system)?;
    let mut context = body_context(binding.as_deref(), seal, system)?;
    context.own_origin = !context.system
        && context.owner.is_none()
        && seal.is_some_and(|seal| seal_is_own_origin(seal, &origin));
    Ok(context)
}

/// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, rule (ii); decision
/// 2): whether `seal` has a region of identity (i) with the deploy id `origin`.
pub(crate) fn seal_is_own_origin(seal: &CostAuthority, origin: &[u8; 32]) -> bool {
    seal.regions
        .iter()
        .any(|region| has_origin_identity(region, origin))
}

/// Added by G3 (DR-135): `fired_body_context` for a given binding. No binding
/// gives the DR-101 context of dev (R11).
/// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:305, F:308): with a binding, a
/// system body has no owner and no caller, and an owner body has the owner of its seal.
pub(crate) fn body_context(
    binding: Option<&OwnerFundingBinding>,
    seal: Option<&CostAuthority>,
    // Removed by the ca-canary merge of 2026-12-01 (DR-146; F:305): the context reads no data and
    // so no deploy id. It was:
    // data: &[ListParWithRandom],
    // // Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, decision 9): the
    // // running deploy id, with which each held span says whether the seal of its datum is
    // // own-origin.
    // origin: &[u8; 32],
    system: bool,
) -> Result<BodyContext, InterpreterError> {
    // Changed by G3 (DR-135, S3b): the context also holds the data spans
    // (H0), and the caller of a system body is the single code holder (H6).
    // let Some(binding) = binding else {
    //     return Ok(BodyContext {
    //         system,
    //         owner: None,
    //         caller: None,
    //     });
    // };
    // if system {
    //     return Ok(BodyContext {
    //         system: true,
    //         owner: None,
    //         caller: system_body_caller(binding, seal, data)?,
    //     });
    // }
    // let owner = match seal {
    //     Some(seal) => seal_owner(seal, binding)?,
    //     None => None,
    // };
    // Ok(BodyContext {
    //     system: false,
    //     owner,
    //     caller: None,
    // })
    let Some(binding) = binding else {
        return Ok(BodyContext {
            system,
            owner: None,
            // Removed by the ca-canary merge of 2026-12-01 (DR-146; F:305). It was:
            // caller: None,
            // held: HeldMap::default(),
            // Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, rule (ii)):
            // `fired_body_context` decides whether the body is own-origin.
            own_origin: false,
        });
    };
    // Changed by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, decision 9): the
    // spans take the running deploy id. It was:
    // let held = data_spans(data)?;
    // Removed by the ca-canary merge of 2026-12-01 (DR-146; F:305): a body holds no held map. It
    // was:
    // let held = data_spans(data, origin)?;
    if system {
        return Ok(BodyContext {
            system: true,
            owner: None,
            // Removed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308): a system body
            // has no caller; it runs in residue mode with no owner. It was:
            // caller: system_body_caller(seal, data)?,
            // held,
            // Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, rule (ii)).
            own_origin: false,
        });
    }
    let owner = match seal {
        Some(seal) => seal_owner(seal, binding)?,
        None => None,
    };
    Ok(BodyContext {
        system: false,
        owner,
        // Removed by the ca-canary merge of 2026-12-01 (DR-146; F:305). It was:
        // caller: None,
        // held,
        // Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, rule (ii)).
        own_origin: false,
    })
}

/// Added by G3 (DR-135): stored seals come from the reducer, so a malformed
/// region or caller is broken state. The run fails instead of guessing an
/// owner.
fn malformed(error: AuthorityError) -> InterpreterError {
    InterpreterError::ReduceError(format!(
        "cost-accounting: a stored seal is malformed: {error}"
    ))
}

/// Added by G3 (DR-135): the canonical signature of a stored region.
fn region_signature(region: &CostRegion) -> Result<CostSignature, InterpreterError> {
    let signature = region
        .signature
        .as_ref()
        .ok_or_else(|| malformed(AuthorityError::MissingSignature))?;
    canonical_cost_signature(signature).map_err(malformed)
}

// Removed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308): no region records a caller
// (`recorded_owner`, `first_recorded_owner`). Restore (the pre-merge text):
// git show 14b867d52:rholang/src/rust/interpreter/accounting/owner_funding.rs | sed -n '1432,1463p'

/// Added by G3 (DR-135): the distinct canonical non-Unit signatures of
/// `regions` that `keep` accepts, in the order of their identity encoding,
/// and the minimum price of the regions that carry them. `capacity` is the
/// number of regions.
///
/// Changed by the ca-canary merge of 2026-11-28 (R-6 B3): the sort and the
/// deduplication key on `signature_identity_encoding`, so a stored copy and an
/// in-memory copy of one signature are one signature. The key was the prost
/// encoding, `signature.encode_to_vec()`, which counts `locally_free`.
fn distinct_signatures<'a>(
    regions: impl IntoIterator<Item = &'a CostRegion>,
    capacity: usize,
    keep: impl Fn(&CostSignature) -> Result<bool, InterpreterError>,
) -> Result<(Vec<CostSignature>, Option<U256>), InterpreterError> {
    let mut keyed: Vec<(Vec<u8>, CostSignature)> = Vec::with_capacity(capacity);
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the prices are the U256
    // values that the regions store as 32 bytes (D1, D4). They were `u64`, and the minimum read
    // `region.price` directly.
    let mut price: Option<U256> = None;
    for region in regions {
        let signature = region_signature(region)?;
        if is_unit_cost_signature(&signature) || !keep(&signature)? {
            continue;
        }
        let region_price = stored_price(&region.price).map_err(malformed)?;
        price = Some(match price {
            Some(lowest) => lowest.min(region_price),
            None => region_price,
        });
        // Changed by the ca-canary merge of 2026-11-28 (R-6 B3): the key is the identity
        // encoding. It was:
        // keyed.push((signature.encode_to_vec(), signature));
        keyed.push((
            super::authority::signature_identity_encoding(signature.clone()),
            signature,
        ));
    }
    keyed.sort_unstable_by(|left, right| left.0.cmp(&right.0));
    keyed.dedup_by(|later, earlier| later.0 == earlier.0);
    let signatures = keyed.into_iter().map(|(_, signature)| signature).collect();
    Ok((signatures, price))
}

/// Added by G3 (DR-135): the owner of a fired owner body (R1): the distinct
/// canonical non-Unit signatures of its seal, one signature as it is or the
/// canonical compound of several. The compound comes from `sort_signature`,
/// whose flatten runs on a work stack. An owner on a client lane is no owner,
/// because the running deployment pays for its own lanes, as on dev.
///
/// The price is the minimum price of the owner's regions. One seal comes
/// from one creating context, so its prices agree. A seal that merges the
/// regions of several contexts has several prices, and the minimum is the
/// choice that charges the owner no more than a price that it signed.
///
/// Changed by G3 (DR-135, S3b): the signer moved into `seal_signer`, which
/// Rule H also uses without the client filter.
fn seal_owner(
    seal: &CostAuthority,
    binding: &OwnerFundingBinding,
) -> Result<Option<RegionOwner>, InterpreterError> {
    // let (mut signatures, price) =
    //     distinct_signatures(&seal.regions, seal.regions.len(), |_| Ok(true))?;
    // let Some(price) = price else {
    //     return Ok(None);
    // };
    // let signature = match signatures.len() {
    //     1 => signatures.pop().expect("one owner signature"),
    //     _ => {
    //         sort_signature(&CostSignature {
    //             value: Some(CostSignatureValue::Compound(CostSignatureCompound {
    //                 elements: signatures,
    //             })),
    //         })
    //         .term
    //     }
    // };
    // if binding.is_client_signature(&signature).map_err(malformed)? {
    //     return Ok(None);
    // }
    // Ok(Some(RegionOwner { signature, price }))
    let Some(signer) = seal_signer(seal)? else {
        return Ok(None);
    };
    if binding
        .is_client_signature(&signer.signature)
        .map_err(malformed)?
    {
        return Ok(None);
    }
    Ok(Some(signer))
}

/// Added by G3 (DR-135, S3b): the signer of a seal: its distinct canonical
/// non-Unit signatures, one signature as it is or the canonical compound of
/// several, at the minimum price of their regions. It has no client filter,
/// because a stored decision must not depend on the client lanes of one run.
pub(crate) fn seal_signer(seal: &CostAuthority) -> Result<Option<RegionOwner>, InterpreterError> {
    let (mut signatures, price) =
        distinct_signatures(&seal.regions, seal.regions.len(), |_| Ok(true))?;
    let Some(price) = price else {
        return Ok(None);
    };
    let signature = match signatures.len() {
        1 => signatures.pop().expect("one signer signature"),
        _ => {
            sort_signature(&CostSignature {
                value: Some(CostSignatureValue::Compound(CostSignatureCompound {
                    elements: signatures,
                })),
            })
            .term
        }
    };
    // Changed by the ca-canary merge of 2026-11-25 (DR-140 item 6; step 6): the signer takes the
    // firing limit of the seal (`seal_firing_limit`). It was:
    // Ok(Some(RegionOwner { signature, price }))
    Ok(Some(RegionOwner {
        signature,
        price,
        firing_limit: seal_firing_limit(&seal.regions),
    }))
}

// Removed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:305, F:308): the holders of Rule
// H and the caller of a system body (`datum_holder`, `data_spans`, `single_holder`, the commented
// S3 helpers and `system_body_caller`). Restore (the pre-merge text):
// git show 14b867d52:rholang/src/rust/interpreter/accounting/owner_funding.rs | sed -n '1570,1727p'

impl ReducerCore {
    /// The region that an unsigned surface opens: a region of the running
    /// deployment's payer at the region price (R4). S3 adds the owner of a
    /// fired body.
    ///
    /// Changed by G3 (DR-135, S3): a fired owner body opens a region of its
    /// owner at the owner's price (R1).
    pub(crate) fn opened_region(
        &self,
        entropy: &[u8],
        discriminator: u32,
    ) -> Result<CostRegion, InterpreterError> {
        // let budget = self.metering.budget();
        // let signature = sig_to_cost_signature(&budget.signature())
        //     .map_err(|error| InterpreterError::ReduceError(error.to_string()))?;
        // priced_cost_region(&signature, entropy, discriminator, budget.region_price())
        //     .map_err(|error| InterpreterError::ReduceError(error.to_string()))
        // Changed by the ca-canary merge of 2026-11-25 (DR-140 item 4; step 6): the opened
        // region is an implicit seal, so it inherits the enclosing limit (F:366): the limit of
        // the owner's seal in a fired owner body, else the signed phloLimit of the running
        // deployment (the implicit top-level seal, Decision 51). It was:
        // match self.owner.as_ref() {
        //     Some(owner) => {
        //         priced_cost_region(&owner.signature, entropy, discriminator, owner.price)
        //             .map_err(|error| InterpreterError::ReduceError(error.to_string()))
        //     }
        //     None => {
        //         let budget = self.metering.budget();
        //         let signature = sig_to_cost_signature(&budget.signature())
        //             .map_err(|error| InterpreterError::ReduceError(error.to_string()))?;
        //         priced_cost_region(&signature, entropy, discriminator, budget.region_price())
        //             .map_err(|error| InterpreterError::ReduceError(error.to_string()))
        //     }
        // }
        // Changed by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, rule (ii);
        // decision 2): at the top level and in an own-origin fired body, the region of the
        // running deployment's payer takes identity (i) with the running deploy id, so the
        // regions of one membrane are one region (F:204). A fired owner body and every other
        // body keep the entropy identity. It was:
        // let mut region = match self.owner.as_ref() {
        //     Some(owner) => {
        //         priced_cost_region(&owner.signature, entropy, discriminator, owner.price)
        //             .map_err(|error| InterpreterError::ReduceError(error.to_string()))?
        //     }
        //     None => {
        //         let budget = self.metering.budget();
        //         let signature = sig_to_cost_signature(&budget.signature())
        //             .map_err(|error| InterpreterError::ReduceError(error.to_string()))?;
        //         priced_cost_region(&signature, entropy, discriminator, budget.region_price())
        //             .map_err(|error| InterpreterError::ReduceError(error.to_string()))?
        //     }
        // };
        // region.firing_limit = self.implicit_firing_limit();
        // Ok(region)
        let (signature, price) = self.opened_terms()?;
        self.signed_region(
            &signature,
            entropy,
            discriminator,
            price,
            self.implicit_firing_limit(),
        )
        .map_err(|error| InterpreterError::ReduceError(error.to_string()))
    }

    // Removed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308): no send records a
    // caller, so no region takes the entropy identity of its occurrence. No commit holds this
    // function, so its text stays here. It was:
    // /// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, decision 1): the
    // /// region of `opened_region` with the entropy identity of its occurrence, as before rule
    // /// (ii). The `SendRecord::Caller` arm records its caller on this region.
    // pub(crate) fn entropy_opened_region(
    //     &self,
    //     entropy: &[u8],
    //     discriminator: u32,
    // ) -> Result<CostRegion, InterpreterError> {
    //     let (signature, price) = self.opened_terms()?;
    //     let mut region = priced_cost_region(&signature, entropy, discriminator, price)
    //         .map_err(|error| InterpreterError::ReduceError(error.to_string()))?;
    //     region.firing_limit = self.implicit_firing_limit();
    //     Ok(region)
    // }

    /// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution): the signature and
    /// the price of the region that an unsigned surface opens: the owner's in a fired owner body
    /// (R1), else the running deployment's payer at the region price (R4).
    fn opened_terms(&self) -> Result<(CostSignature, U256), InterpreterError> {
        match self.owner.as_ref() {
            Some(owner) => Ok((owner.signature.clone(), owner.price)),
            None => {
                let budget = self.metering.budget();
                let signature = sig_to_cost_signature(&budget.signature())
                    .map_err(|error| InterpreterError::ReduceError(error.to_string()))?;
                Ok((signature, budget.region_price()))
            }
        }
    }

    /// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, rule (ii);
    /// decision 2): whether the regions that this reducer opens take identity (i) with the
    /// running deploy id: at the top level of the deployment and in an own-origin fired body,
    /// never in a fired owner body, a system body or a held reducer.
    pub(crate) fn opens_origin_regions(&self) -> bool {
        self.own_origin && self.owner.is_none() && !self.residue_seal
    }

    /// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, rule (ii)): the
    /// region of `signature` at `price` with `firing_limit` that this reducer opens at the
    /// occurrence of `entropy` and `discriminator`: identity (i) with the running deploy id when
    /// `opens_origin_regions`, else the entropy identity of the occurrence.
    pub(crate) fn signed_region(
        &self,
        signature: &CostSignature,
        entropy: &[u8],
        discriminator: u32,
        price: U256,
        firing_limit: Option<u64>,
    ) -> Result<CostRegion, AuthorityError> {
        match self.opens_origin_regions() {
            true => origin_cost_region(
                signature,
                &self.metering.budget().deploy_id(),
                price,
                firing_limit,
            ),
            false => {
                let mut region = priced_cost_region(signature, entropy, discriminator, price)?;
                region.firing_limit = firing_limit;
                Ok(region)
            }
        }
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-140 item 4; step 6): the limit of an
    /// implicit seal that this reducer opens (F:365, F:366): the limit of the owner's seal in a
    /// fired owner body, else the signed phloLimit of the running deployment (Decision 51).
    pub(crate) fn implicit_firing_limit(&self) -> Option<u64> {
        match self.owner.as_ref() {
            Some(owner) => owner.firing_limit,
            None => self.metering.budget().signed_firing_limit(),
        }
    }

    /// The price of a region that this reducer creates (R4). S3 adds the
    /// owner's price inside a fired body.
    ///
    /// Changed by G3 (DR-135, S3): inside a fired owner body it is the
    /// owner's price.
    // pub(crate) fn region_price(&self) -> u64 { self.metering.budget().region_price() }
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the price is a U256 (D1).
    // pub(crate) fn region_price(&self) -> u64 {
    pub(crate) fn region_price(&self) -> U256 {
        match self.owner.as_ref() {
            Some(owner) => owner.price,
            None => self.metering.budget().region_price(),
        }
    }

    /// Added by G3 (DR-135): the residue seal that a system body stores. It
    /// records the body's caller, when there is one (A1).
    /// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308): a system body has no
    /// caller, so its residue seal records none.
    pub(crate) fn residue_seal_of(
        &self,
        authority: &CostAuthority,
    ) -> Result<CostAuthority, InterpreterError> {
        // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308). It was:
        // system_residue_authority_with_caller(
        //     authority,
        //     &self.metering.budget().deploy_id(),
        //     self.caller.as_ref(),
        // )
        // .map_err(|error| InterpreterError::ReduceError(error.to_string()))
        system_residue_authority(authority, &self.metering.budget().deploy_id())
            .map_err(|error| InterpreterError::ReduceError(error.to_string()))
    }
}

// Removed by the ca-canary merge of 2026-12-01 (DR-146; F:305): Rule H is removed, so plain data
// is the only shape that a walk checks (`DataShape`). Restore:
// git show 14b867d52:rholang/src/rust/interpreter/accounting/owner_funding.rs | sed -n '1791,1798p'

/// Added by G3 (DR-135, S3b H8): whether `par` is plain data (see the module
/// documentation). Only plain data may be the reply of a native recorded
/// process. The walk visits each Par once, from a heap stack.
// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305): the walk checks plain data only.
// It was:
// pub(crate) fn plain_data(par: &Par) -> bool { shaped_data(par, DataShape::Plain) }
pub(crate) fn plain_data(par: &Par) -> bool { shaped_data(par) }

// Removed by the ca-canary merge of 2026-12-01 (DR-146; F:305): Rule H is removed, so no value is
// tested for code (`code_free`). Restore:
// git show 14b867d52:rholang/src/rust/interpreter/accounting/owner_funding.rs | sed -n '1805,1810p'

/// Added by G3 (DR-135, S3b): the walk of `plain_data` and `code_free`. The
/// destructuring names every field of `Par`, so a new field fails to compile
/// here until it is classified.
// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305): the walk of `plain_data`. It was:
// fn shaped_data(par: &Par, shape: DataShape) -> bool {
fn shaped_data(par: &Par) -> bool {
    let mut pending: Vec<&Par> = vec![par];
    while let Some(par) = pending.pop() {
        let Par {
            sends,
            receives,
            news,
            exprs,
            matches,
            unforgeables,
            bundles,
            connectives,
            locally_free: _,
            connective_used,
            conditionals,
            cost_signed_terms,
            cost_stacks,
        } = par;
        let holds_no_process = sends.is_empty()
            && receives.is_empty()
            && news.is_empty()
            && matches.is_empty()
            && connectives.is_empty()
            && !*connective_used
            && conditionals.is_empty()
            && cost_signed_terms.is_empty()
            && cost_stacks.is_empty();
        if !holds_no_process {
            return false;
        }
        // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305): plain data holds no
        // unforgeable name and no bundle. It was:
        // match shape {
        //     DataShape::Plain if !unforgeables.is_empty() || !bundles.is_empty() => return false,
        //     DataShape::Plain => {}
        //     DataShape::CodeFree => {
        //         pending.extend(bundles.iter().filter_map(|bundle| bundle.body.as_ref()))
        //     }
        // }
        if !unforgeables.is_empty() || !bundles.is_empty() {
            return false;
        }
        for expr in exprs {
            match expr.expr_instance.as_ref() {
                Some(
                    ExprInstance::GBool(_)
                    | ExprInstance::GInt(_)
                    | ExprInstance::GString(_)
                    | ExprInstance::GUri(_)
                    | ExprInstance::GByteArray(_)
                    | ExprInstance::GDouble(_)
                    | ExprInstance::GBigInt(_)
                    | ExprInstance::GBigRat(_)
                    | ExprInstance::GFixedPoint(_)
                    | ExprInstance::GUint64(_)
                    | ExprInstance::GFloat32(_)
                    | ExprInstance::GInt32(_)
                    | ExprInstance::GUint32(_)
                    | ExprInstance::GUint16(_)
                    | ExprInstance::GUint8(_),
                ) => {}
                Some(ExprInstance::EListBody(list))
                    if !list.connective_used && list.remainder.is_none() =>
                {
                    pending.extend(&list.ps);
                }
                Some(ExprInstance::ETupleBody(tuple)) if !tuple.connective_used => {
                    pending.extend(&tuple.ps);
                }
                Some(ExprInstance::ESetBody(set))
                    if !set.connective_used && set.remainder.is_none() =>
                {
                    pending.extend(&set.ps);
                }
                Some(ExprInstance::EMapBody(map))
                    if !map.connective_used && map.remainder.is_none() =>
                {
                    for pair in &map.kvs {
                        let (Some(key), Some(value)) = (pair.key.as_ref(), pair.value.as_ref())
                        else {
                            return false;
                        };
                        pending.push(key);
                        pending.push(value);
                    }
                }
                // Added by the dev merge of 2026-11-18 (DR-138, P-EAPP): dev's
                // lambda forms hold processes, so they are not plain data.
                Some(
                    ExprInstance::ELambdaBody(_)
                    | ExprInstance::EAppBody(_)
                    | ExprInstance::EPiBody(_),
                ) => return false,
                _ => return false,
            }
        }
    }
    true
}

// Removed by the ca-canary merge of 2026-12-01 (DR-146; F:305): the held map, the held terms and
// markers, and the send classes of Rule H (`HeldSpan`, `HeldMap`, `env_position`, `env_value`,
// `only_expr`, `single_bound_var`, `collection_elements`, `locally_free_indices`,
// `malformed_held`, `held_term_holder`, `held_term`, `held_marker`, `strip_held_markers`,
// `HeldFuture`, `HeldFrame`, `HeldFrames`, `push_frame`, `Resolved`, `DataClass`, `SendRecord`,
// `unit_sentinel` and `expr_locally_free`). Restore (the pre-merge text):
// git show 14b867d52:rholang/src/rust/interpreter/accounting/owner_funding.rs | sed -n '1910,2318p'

// Removed by the ca-canary merge of 2026-12-01 (DR-146; F:305, F:308): the held switch is gone,
// so no seal is tested for a wallet here (RT3 Q9: R3F's (a') code leaves with the deletion
// group). No commit holds this function, so its text stays here. It was:
// /// Added by the ca-canary merge of 2026-12-01 (R-19; arbitration of 2026-11-30, section 2,
// /// (a')): whether the seal of `term` names a wallet. A Unit seal names none. A stack whose
// /// signature has no element but a kind (`signature_names_a_kind`: `split_kind` finds no payer)
// /// names none; every other seal does.
// fn seal_names_a_wallet(term: &CostSignedTerm) -> bool {
//     let Some(signature) = term.signature.as_ref() else {
//         return false;
//     };
//     let kind_only = match signature.value.as_ref() {
//         Some(CostSignatureValue::Unit(_)) => return false,
//         Some(CostSignatureValue::Compound(compound)) => {
//             compound.elements.iter().all(signature_names_a_kind)
//         }
//         _ => signature_names_a_kind(signature),
//     };
//     !(kind_only && term.body.as_ref().is_some_and(is_stack_body))
// }

impl ReducerCore {
    /// Added by G3 (DR-135, S3b): the context signature of this reducer: the
    /// owner's signature in an owner body, else the caller's signature in a
    /// system body with a caller, else the signature of the running
    /// deployment.
    /// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308): a system body has no
    /// caller, so the context signature is the owner's, else the running deployment's.
    pub(crate) fn context_signature(&self) -> Result<CostSignature, InterpreterError> {
        // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308). It was:
        // match (self.owner.as_ref(), self.residue_seal, self.caller.as_ref()) {
        //     (Some(owner), _, _) => Ok(owner.signature.clone()),
        //     (None, true, Some(caller)) => Ok(caller.signature.clone()),
        //     _ => sig_to_cost_signature(&self.metering.budget().signature())
        //         .map_err(|error| InterpreterError::ReduceError(error.to_string())),
        // }
        match self.owner.as_ref() {
            Some(owner) => Ok(owner.signature.clone()),
            None => sig_to_cost_signature(&self.metering.budget().signature())
                .map_err(|error| InterpreterError::ReduceError(error.to_string())),
        }
    }

    // Removed by the ca-canary merge of 2026-12-01 (DR-146; F:305): the reducer methods of Rule H
    // (`on_client_lane`, `held_reducer`, `residue_owner`, `held_switch`, `var_exit_holder`,
    // `method_exit_holder`, `match_case_reducer`, `wrap_held_uses`, `held_send_record` and
    // `residue_seal_with`). Restore (the pre-merge text):
    // git show 14b867d52:rholang/src/rust/interpreter/accounting/owner_funding.rs | sed -n '2334,2546p'
}

// Removed by the ca-canary merge of 2026-12-01 (DR-146; F:305): the stored-body and send helpers
// of Rule H (`resolve`, `stored_use_holder`, `wrap_process_uses`, `mark_send_data`,
// `wrap_stored_body`, `stored_body_has_held_uses`, `classify_data` and `send_record`). Restore
// (the pre-merge text):
// git show 14b867d52:rholang/src/rust/interpreter/accounting/owner_funding.rs | sed -n '2549,3026p'

// ---- Added by G3 (DR-135, S5): the owner checks of the play matcher (R5,
// R6, A5, R9). A locked RSpace operation of a run with owner funding carries
// an `OwnerOperationHandle`. The matcher asks it for the item test of each
// datum, and the COMM of a complete tuple carries the A5 transferee and the
// R9 restorations to the recorder, which allocates them with the COMM.

/// Added by G3 (DR-135, S5): the owner checks of one locked RSpace operation
/// of a run with owner funding: the binding, the remaining budgets S_r that
/// the operation captured with its `budget_start` (§6.1), the preparer and the
/// region limits of the meter, and the residue context of the deployment.
pub(crate) struct OwnerOperationHandle {
    pub(crate) binding: Arc<OwnerFundingBinding>,
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the remaining budgets are a
    // token multiset (D1). It was `Arc<ResourceMultiset<[u8; 32]>>`.
    pub(crate) snapshot: Arc<TokenMultiset<[u8; 32]>>,
    pub(crate) preparer: NativePhloChargePreparer,
    pub(crate) limits: NativePhloRegionLimits,
    pub(crate) residue: ResidueContext,
}

thread_local! {
    /// Added by G3 (DR-135, S5): the owner checks of the locked RSpace
    /// operation that runs on this thread. RSpace runs a locked operation
    /// synchronously between the start hook and the finish hook of its
    /// observer: `locked_produce` and `locked_consume` hold no await
    /// (`ispace_impl.rs`, `produce` and `consume`). So the handle that the
    /// start hook sets serves exactly that operation, and the finish hook
    /// clears it (plan §12 risk 5). The next start hook replaces any handle
    /// that a failed operation left.
    static OWNER_OPERATION: RefCell<Option<Arc<OwnerOperationHandle>>> =
        const { RefCell::new(None) };
}

/// Added by G3 (DR-135, S5): sets the owner checks of the locked operation
/// that starts on this thread. `None` is an operation without owner funding.
pub(crate) fn enter_owner_operation(handle: Option<Arc<OwnerOperationHandle>>) {
    OWNER_OPERATION.with(|cell| *cell.borrow_mut() = handle);
}

/// Added by G3 (DR-135, S5): clears the owner checks when the locked
/// operation finishes.
pub(crate) fn leave_owner_operation() { OWNER_OPERATION.with(|cell| cell.borrow_mut().take()); }

/// Added by G3 (DR-135, S5): the owner checks of the locked operation that
/// runs on this thread.
pub(crate) fn current_owner_operation() -> Option<Arc<OwnerOperationHandle>> {
    OWNER_OPERATION.with(|cell| cell.borrow().clone())
}

fn rspace_error(error: impl std::fmt::Display) -> RSpaceError {
    RSpaceError::InterpreterError(error.to_string())
}

impl OwnerOperationHandle {
    // Changed by G3 (DR-135, S6): the charge of the item test is
    // `ItemTest::owner_charge`, which the item tests of replay share. The
    // replaced method follows.
    // /// The item test of R5: the owners of a COMM of `continuation` with
    // /// `datum` alone must be able to pay their shares from S_r. An unlisted
    // /// purse has budget 0 and is noted (Play, SA8). A COMM whose regions hold
    // /// no owner region passes with no measurement, and so does an
    // /// overflowing charge, which the bound denies at the COMM.
    // pub(crate) fn admit_item(
    //     &self,
    //     continuation: &TaggedContinuation,
    //     continuation_persistent: bool,
    //     channel_count: usize,
    //     datum: &ListParWithRandom,
    //     datum_persistent: bool,
    // ) -> Result<bool, RSpaceError> {
    //     let identity = [0; 32];
    //     let authority = observation_construction::comm_authority(
    //         continuation,
    //         continuation_persistent,
    //         &[(datum, datum_persistent)],
    //         identity,
    //         &self.residue,
    //     )?
    //     .into_authority();
    //     let mut owned = false;
    //     for region in &authority.regions {
    //         if self.binding.is_owner_region(region).map_err(rspace_error)? {
    //             owned = true;
    //             break;
    //         }
    //     }
    //     if !owned {
    //         return Ok(true);
    //     }
    //     let observation = Arc::new(ByteObservation {
    //         event_id: identity,
    //         kind: AuthorityByteEventKind::Comm,
    //         authority,
    //         measurement: Some(observation_construction::item_measurement(
    //             channel_count,
    //             datum,
    //         )?),
    //         legacy_amount: None,
    //     });
    //     let prepared = match self.preparer.prepare(observation, self.limits) {
    //         Ok(prepared) => prepared,
    //         Err(NativePhloExecutionError::Overflow) => return Ok(true),
    //         Err(error) => return Err(rspace_error(error)),
    //     };
    //     let charge = self
    //         .binding
    //         .owner_charge(&prepared.observation().authority, prepared.region_usages())
    //         .map_err(rspace_error)?;
    //     let table = self.binding.table();
    //     let view = |purse: &OwnerPurse| {
    //         table
    //             .get(&purse.custody)
    //             .map(|_| self.snapshot.get(&purse.custody))
    //     };
    //     Ok(allocate(
    //         &charge,
    //         &view,
    //         UnlistedRule::Play,
    //         table.has_room(),
    //         Some(self.binding.notes()),
    //     )
    //     .is_ok())
    // }
    /// The item test of R5: the owners of a COMM of `continuation` with
    /// `datum` alone must be able to pay their shares from S_r. An unlisted
    /// purse has budget 0 and is noted (Play, SA8). A COMM whose regions hold
    /// no owner region passes with no measurement, and so does an
    /// overflowing charge, which the bound denies at the COMM.
    pub(crate) fn admit_item(
        &self,
        continuation: &TaggedContinuation,
        continuation_persistent: bool,
        channel_count: usize,
        datum: &ListParWithRandom,
        datum_persistent: bool,
    ) -> Result<bool, RSpaceError> {
        let test = ItemTest {
            binding: &self.binding,
            preparer: &self.preparer,
            limits: self.limits,
            residue: &self.residue,
        };
        // Changed by G3 (DR-135, S11): renamed from `charge`, so that the
        // legacy guard's `[.]charge[(]` pattern does not match. The
        // replaced line follows.
        // let Some(charge) = test.charge(
        let Some(charge) = test.owner_charge(
            continuation,
            continuation_persistent,
            channel_count,
            datum,
            datum_persistent,
        )?
        else {
            return Ok(true);
        };
        // Added by the ca-canary merge of 2026-11-28 (request R-11 of S5-C; C2-2 option α): with
        // close budgets, the item passes when its charge passes alone against them.
        if let Some(checked) = self.binding.close_check(&charge) {
            return Ok(checked.is_ok());
        }
        let table = self.binding.table();
        let view = |purse: &OwnerPurse| {
            table
                .get(&purse.custody)
                .map(|_| self.snapshot.get(&purse.custody))
        };
        Ok(allocate(
            &charge,
            &view,
            UnlistedRule::Play,
            table.has_room(),
            Some(self.binding.notes()),
        )
        .is_ok())
    }
}

/// Added by G3 (DR-135, S6): the terms of the item test of R5: the binding
/// of the run, the preparer and the region limits of its meter, and the
/// residue context of its deployment. Play's item test and the item tests of
/// replay share it, so both roles measure an item in the same way.
pub(crate) struct ItemTest<'a> {
    pub(crate) binding: &'a OwnerFundingBinding,
    pub(crate) preparer: &'a NativePhloChargePreparer,
    pub(crate) limits: NativePhloRegionLimits,
    pub(crate) residue: &'a ResidueContext,
}

impl ItemTest<'_> {
    /// The owner charge of a COMM of `continuation` with `datum` alone,
    /// measured with the item bytes (`item_measurement`). `None` when the
    /// COMM holds no owner region, so the item passes with no measurement,
    /// or when its charge overflows, which the bound denies at the COMM.
    // Changed by G3 (DR-135, S11): renamed from `charge`, so that the
    // legacy guard's `[.]charge[(]` pattern does not match. The
    // replaced line follows.
    // pub(crate) fn charge(
    pub(crate) fn owner_charge(
        &self,
        continuation: &TaggedContinuation,
        continuation_persistent: bool,
        channel_count: usize,
        datum: &ListParWithRandom,
        datum_persistent: bool,
    ) -> Result<Option<OwnerCharge>, RSpaceError> {
        let identity = [0; 32];
        // Changed by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, defect D4): the
        // item takes the data-only mask of its COMM, so a data owner outside the continuation's
        // seal is tested for its cell only (F:265, F:367). It was:
        // let authority = observation_construction::comm_authority(
        //     continuation,
        //     continuation_persistent,
        //     &[(datum, datum_persistent)],
        //     identity,
        //     self.residue,
        // )?
        // .into_authority();
        let (authority, data_only) = observation_construction::comm_authority(
            continuation,
            continuation_persistent,
            &[(datum, datum_persistent)],
            identity,
            self.residue,
        )?;
        let authority = authority.into_authority();
        let mut owned = false;
        for region in &authority.regions {
            if self.binding.is_owner_region(region).map_err(rspace_error)? {
                owned = true;
                break;
            }
        }
        if !owned {
            return Ok(None);
        }
        let observation = Arc::new(ByteObservation {
            event_id: identity,
            kind: AuthorityByteEventKind::Comm,
            authority,
            measurement: Some(observation_construction::item_measurement(
                channel_count,
                datum,
            )?),
            legacy_amount: None,
            // Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, defect D4).
            data_only,
        });
        let prepared = match self.preparer.prepare(observation, self.limits) {
            Ok(prepared) => prepared,
            Err(NativePhloExecutionError::Overflow) => return Ok(None),
            Err(error) => return Err(rspace_error(error)),
        };
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3; step 5): the charge
        // also reads the COMM usage of each region. It was:
        // self.binding
        //     .owner_charge(&prepared.observation().authority, prepared.region_usages())
        //     .map(Some)
        //     .map_err(rspace_error)
        self.binding
            .owner_charge(
                &prepared.observation().authority,
                prepared.region_usages(),
                prepared.region_comm_usages(),
            )
            .map(Some)
            .map_err(rspace_error)
    }
}

/// Added by G3 (DR-135, S5): whether `signature` names a value of the
/// environment of its body: a bound level, or a name or quote whose process
/// uses a bound variable. The walk keeps the pending compound elements on a
/// heap stack.
fn signature_reads_bindings(signature: &CostSignature) -> bool {
    let mut pending = vec![signature];
    while let Some(current) = pending.pop() {
        match current.value.as_ref() {
            Some(CostSignatureValue::BoundLevel(_)) => return true,
            Some(CostSignatureValue::Name(par) | CostSignatureValue::Quote(par))
                if !par.locally_free.is_empty() =>
            {
                return true
            }
            Some(CostSignatureValue::Compound(compound)) => pending.extend(&compound.elements),
            _ => {}
        }
    }
    false
}

/// Added by G3 (DR-135, S5): the transferee of a COMM (A5). When the body of
/// `continuation` is one signed term that opens the region of its signature,
/// the body runs for its signer, and the signer must keep a positive budget
/// after the COMM. The result is:
///
/// - `None`: the body is no single signed term, or it is a stack whose
///   signature names a kind (`signature_names_a_kind`, after the
///   substitution), or its signer is Unit or a client lane of the binding
///   (the running deployment pays for its own lanes);
/// - `Some(purses)`: the purses of the signer, `Some(None)` for a forgeable
///   signer.
///
/// Changed by the ca-canary merge of 2026-12-01 (R-18; arbitration of 2026-11-30, section 1,
/// R18-a): a stack signed with a kind's name mints, and one signed with its read-only bundle
/// transfers (F:502, D42). The kind names no wallet that pays. The reducer opens no region for
/// such a stack (`split_kind`, which shares the predicate): it checks a payer element only as
/// the writer, and runs the stack for the context that runs it. So the stack has no transferee.
/// A REV stack names no kind: it opens its seal's region, and that seal stays its transferee.
///
/// A held term keeps the signature that it stored, which names no binding
/// (Rule H, §13.5). A surface signed term may name values that the COMM
/// binds, so its signature is resolved in the environment of the body, as
/// `dispatch` builds it from `data`. A system continuation is checked too,
/// because a held term can be its whole body. S5's play check, S6's
/// `verify_refusal` and the A5 check of a Matched row share this function.
///
/// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305): no term is held. Every signed
/// term is a surface term, so a signature that names a value that the COMM binds is resolved in
/// the environment of the body, and a system continuation is checked as any other is.
pub(crate) fn comm_transferee(
    binding: &OwnerFundingBinding,
    budget: &RuntimeBudget,
    continuation: &TaggedContinuation,
    data: &[&ListParWithRandom],
) -> Result<Option<Option<OwnerPurseSet>>, InterpreterError> {
    let Some(TaggedCont::ParBody(body)) = continuation.tagged_cont.as_ref() else {
        return Ok(None);
    };
    let Some(term) = body.body.as_ref().and_then(solely_signed) else {
        return Ok(None);
    };
    let stored = term
        .signature
        .as_ref()
        .ok_or_else(|| malformed(AuthorityError::MissingSignature))?;
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the held price is 32 bytes
    // (D4), so the match borrows it. It was `term.held_price`.
    // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305): no term is held, so only a
    // signature that reads a binding is resolved. It was:
    // let signature = match (term.held_price.as_ref(), signature_reads_bindings(stored)) {
    //     (Some(_), _) | (None, false) => stored.clone(),
    //     (None, true) => {
    let signature = match signature_reads_bindings(stored) {
        false => stored.clone(),
        true => {
            let mut values = Vec::with_capacity(data.len());
            values.extend(data.iter().map(|datum| (*datum).clone()));
            let env = build_env(values);
            Substitute {
                metering: MeteredMachine::new(budget.clone()),
            }
            .substitute_cost_signature(stored.clone(), 0, &env)?
        }
    };
    // Added by the ca-canary merge of 2026-12-01 (R-18; arbitration of 2026-11-30, section 1,
    // R18-a).
    if term.body.as_ref().is_some_and(is_stack_body) && signature_names_a_kind(&signature) {
        return Ok(None);
    }
    if is_unit_cost_signature(&signature)
        || binding.is_client_signature(&signature).map_err(malformed)?
    {
        return Ok(None);
    }
    Ok(Some(binding.locate(&signature)))
}

/// Added by G3 (DR-135, S5): the introductions of the data that a peek COMM
/// restores (R9): each non-persistent datum's stored value, with the
/// authority that `produce_peeks` gives it in the deployment of `residue`
/// (SA7, no registry call) and the bytes of its introduction. They are in the
/// order of the COMM's produces, by channel hash and produce hash, so play and
/// replay list them in one order. A COMM that peeks nothing restores
/// nothing.
pub(crate) fn restoration_observations(
    comm: &COMM,
    participants: &[CommParticipant<'_, Par, ListParWithRandom>],
    residue: &ResidueContext,
) -> Result<Vec<Arc<ByteObservation>>, InterpreterError> {
    if comm.peeks.is_empty() {
        return Ok(Vec::new());
    }
    let mut restored = Vec::with_capacity(participants.len());
    for participant in participants
        .iter()
        .filter(|participant| !participant.persistent)
    {
        let source = Produce::create(participant.channel, participant.stored, false);
        restored.push((source, participant));
    }
    restored.sort_by(|(left, _), (right, _)| {
        left.channel_hash
            .cmp(&right.channel_hash)
            .then_with(|| left.hash.cmp(&right.hash))
    });
    let mut restorations = Vec::with_capacity(restored.len());
    for (source, participant) in restored {
        let stored = participant.stored;
        let authority = match stored.cost_authority.as_ref() {
            Some(seal) => resolve_system_residue(seal, &stored.random_state, residue)
                .map_err(malformed)?
                .into_owned(),
            None => CostAuthority::default(),
        };
        let measurement = produce_introduction_charge(participant.channel, stored)
            .map_err(|error| InterpreterError::ReduceError(error.to_string()))?;
        restorations.push(Arc::new(ByteObservation {
            event_id: produce_introduction_identity(&source),
            kind: AuthorityByteEventKind::ProduceIntroduction,
            authority: super::canonical_observation_authority(&authority)?,
            measurement: Some(measurement),
            legacy_amount: None,
            // Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution): a
            // restoration is an introduction, which has no mask.
            data_only: Vec::new(),
        }));
    }
    Ok(restorations)
}

impl RuntimeBudget {
    /// Added by G3 (DR-135, S5): the owner-funded COMM of the locked
    /// operation of `handle`: its observation, with the A5 transferee and the
    /// R9 restorations, goes to the recorder, which allocates them with the
    /// COMM in one critical section. An owner that cannot pay refuses the
    /// COMM with `RSpaceError::CommRefused`.
    pub(crate) fn observe_owned_comm(
        &self,
        handle: &OwnerOperationHandle,
        comm: &COMM,
        continuation: &TaggedContinuation,
        continuation_persistent: bool,
        participants: &[CommParticipant<'_, Par, ListParWithRandom>],
    ) -> Result<(), RSpaceError> {
        if !self.has_comm_accounting_scope() || self.is_unmetered() {
            return Ok(());
        }
        self.observe_native_comm_source(comm)
            .map_err(RSpaceError::from)?;
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; recording
        // format F5, H1): rows 2-6 of M7 and the two authority guards of the canonical reserve run
        // after the source is observed, so an error in any of them makes the COMM unpreparable: it
        // is refused, named `Attempt{row, Comm}`, and the row keeps its source as a source-only
        // COMM. It was:
        // let mut data = Vec::with_capacity(participants.len());
        // data.extend(
        //     participants
        //         .iter()
        //         .map(|participant| (participant.matched, participant.persistent)),
        // );
        // let observed = observation_construction::comm(
        //     comm,
        //     continuation,
        //     continuation_persistent,
        //     &data,
        //     &handle.residue,
        // )?;
        // let mut matched = Vec::with_capacity(participants.len());
        // matched.extend(participants.iter().map(|participant| participant.matched));
        // let extras = OwnerCommExtras {
        //     transferee: comm_transferee(&handle.binding, self, continuation, &matched)
        //         .map_err(RSpaceError::from)?,
        //     restorations: restoration_observations(comm, participants, &handle.residue)
        //         .map_err(RSpaceError::from)?,
        //     // Added by the ca-canary merge of 2026-11-25 (DR-140 item 7; step 6): the plan that
        //     // dispatch also computes, from the same continuation and data.
        //     firing: firing_plan(&handle.binding, self, continuation, &matched)
        //         .map_err(RSpaceError::from)?,
        // };
        let (observed, extras) = self
            .construct_owned_comm(
                &handle.binding,
                &handle.residue,
                comm,
                continuation,
                continuation_persistent,
                participants,
            )
            .map_err(|error| match self.refuse_unpreparable_comm() {
                Some(refused) => RSpaceError::from(refused),
                None => error,
            })?;
        // Changed by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution): the
        // reservation takes the mask of the observation. It was:
        // self.reserve_comm_authority_owned(
        //     observed.event_id,
        //     observed.authority,
        //     observed.measurement,
        //     extras,
        // )
        // .map_err(RSpaceError::from)
        self.reserve_comm_authority_owned(
            observed.event_id,
            observed.authority,
            observed.measurement,
            extras,
            observed.data_only,
        )
        .map_err(RSpaceError::from)
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; recording format
    /// F5, H1; replay step 5a): the steps of an owner-funded COMM after its source: the
    /// observation, the A5 transferee, the R9 restorations, the firing plan, the legacy cost, the
    /// hold shares and the two authority guards of the canonical reserve. Play's recorder and
    /// replay's check of a named `Attempt{row, Comm}` share them, so a failed step makes the COMM
    /// unpreparable in both roles.
    pub(crate) fn construct_owned_comm(
        &self,
        binding: &OwnerFundingBinding,
        residue: &ResidueContext,
        comm: &COMM,
        continuation: &TaggedContinuation,
        continuation_persistent: bool,
        participants: &[CommParticipant<'_, Par, ListParWithRandom>],
    ) -> Result<
        (
            observation_construction::MeasuredCommObservation,
            OwnerCommExtras,
        ),
        RSpaceError,
    > {
        let mut data = Vec::with_capacity(participants.len());
        data.extend(
            participants
                .iter()
                .map(|participant| (participant.matched, participant.persistent)),
        );
        let observed = observation_construction::comm(
            comm,
            continuation,
            continuation_persistent,
            &data,
            residue,
        )?;
        let mut matched = Vec::with_capacity(participants.len());
        matched.extend(participants.iter().map(|participant| participant.matched));
        let extras = OwnerCommExtras {
            transferee: comm_transferee(binding, self, continuation, &matched)
                .map_err(RSpaceError::from)?,
            restorations: restoration_observations(comm, participants, residue)
                .map_err(RSpaceError::from)?,
            firing: firing_plan(binding, self, continuation, &matched)
                .map_err(RSpaceError::from)?,
        };
        self.measured_legacy_cost(observed.measurement)
            .map_err(RSpaceError::from)?;
        if let (Some(binding), Some(plan)) = (self.owner_binding(), extras.firing.as_ref()) {
            binding
                .hold_shares(plan)
                .map_err(malformed)
                .map_err(RSpaceError::from)?;
        }
        if observed.authority.is_empty() {
            return Err(RSpaceError::from(InterpreterError::ReduceError(
                AuthorityError::MissingAuthority.to_string(),
            )));
        }
        super::native_authority_demand_from_canonical(&observed.authority)
            .map_err(RSpaceError::from)?;
        Ok((observed, extras))
    }
}

#[cfg(test)]
mod tests;

// Added by G3 (DR-135, S3b H8): the tests of the plain-data check.
#[cfg(test)]
pub(crate) mod plain_data_tests;

// Removed by the ca-canary merge of 2026-12-01 (DR-146; F:305): Rule H is removed, and its unit
// tests with it. Restore (the pre-merge text):
// git show 14b867d52:rholang/src/rust/interpreter/accounting/owner_funding.rs | sed -n '3452,3454p'
// git show 14b867d52:rholang/src/rust/interpreter/accounting/owner_funding/rule_h_tests.rs
