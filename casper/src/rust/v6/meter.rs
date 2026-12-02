// Added by the ca-canary merge of 2026-11-25 (DR-139 items 1, 6, 17; Phase 3 step 5): the branch
// meter inside Greg's protocol-6 executor. It gives the gate the demand of an envelope (S2), the
// runs their owner budgets (S3), the metered run with its failure class and outcome (S1, S5), the
// per-wallet usage that settlement charges (S4), and the close its owner-only configuration (S7,
// S7b). The run construction moves here from costacc/direct_wallet_funding/execution.rs.

// Added by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5, part 3b): the native
// replay of a run (`replay`) and the measure that both roles share.
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::num::NonZeroU64;
use std::sync::Arc;

use crypto::rust::signatures::signed::Cosigned;
use models::rhoapi::cost_signature::Value as CostSignatureValue;
use models::rhoapi::{CostRegion, CostSignature, Par};
use models::rust::casper::protocol::casper_message::Event;
use models::rust::cost_protocol_limits::offered_funded_v6_limits;
use models::rust::deploy_envelope::{DeployEnvelope, DeployEnvelopeRef};
use models::rust::deploy_id::DeployIdV6;
use models::rust::normalizer_env::normalizer_env_from_envelope;
use models::rust::phlo_controls::PhloControlsWireError;
use models::rust::phlo_intent::{
    PhloFundingIntentError, PhloFundingIntentV3, PhloFundingIntentV3Error,
};
use models::rust::phlo_quote_v2::PhloQuoteV2Error;
use models::rust::phlo_resource::PhloResourceKeyError;
use models::rust::phlo_schedule::{PhloGenesisPolicy, PhloScheduleError, PhloScheduleV1};
use models::rust::phlo_source::PhloSourceError;
use models::rust::phlo_wire::PhloWireError;
// Added by the ca-canary merge of 2026-11-28 (R-7): the gate fills the term like the run.
use models::rust::rholang::dismantle::dismantle_term;
use models::rust::signed_phlo_deploy::OfferedFundedDeploy;
use num_bigint::BigInt;
use prost::bytes::Bytes;
use rholang::rust::interpreter::accounting::authority::{cost_signature_to_sig, AuthorityError};
use rholang::rust::interpreter::accounting::costs::Cost;
// Changed by the ca-canary merge of 2026-11-28 (R-7): the estimate resolves and sizes the term
// that the gate filled like the run, so it no longer parses the source again. It was:
// use rholang::rust::interpreter::accounting::delta_sigma::estimate::{
//     estimate_offered_term, Completeness,
// };
use rholang::rust::interpreter::accounting::delta_sigma::estimate::{
    linear_cost_estimate, Completeness,
};
use rholang::rust::interpreter::accounting::firing::fill_firing_limits;
use rholang::rust::interpreter::accounting::lexical::resolve_lexical_names_for_funding;
use rholang::rust::interpreter::accounting::monetary_allocation::FundingSearchError;
use rholang::rust::interpreter::accounting::native_phlo_rules::{
    native_kappa, NativeBoundSource, NativeBudgetTraceLimits, NativePhloDimension,
    NativePhloExecutionContract, NativePhloExecutionError, NativePhloMeasurements,
    NativePhloRegionLimits, NativePhloRules,
};
use rholang::rust::interpreter::accounting::owner_funding::recorded_owner_table;
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 20; step 5, part 3c; O-11, C2-2
// option α): the close's binding reads the close budgets of its owners. It was:
// use rholang::rust::interpreter::accounting::owner_funding::{
//     OwnerFundingBinding, OwnerPurse, OwnerPurseSet, OwnerTable, OwnerTableEntry, OwnerTotals,
//     PreStateFunding, PreStateFundingError,
// };
use rholang::rust::interpreter::accounting::owner_funding::{
    CloseOwnerBudgets, OwnerFundingBinding, OwnerPurse, OwnerPurseSet, OwnerTable, OwnerTableEntry,
    OwnerTotals, PreStateFunding, PreStateFundingError,
};
use rholang::rust::interpreter::accounting::phlo_controls::{
    check_offered_phlo_controls, CheckedPhloControls, PhloControlsBinding, PhloControlsView,
    PhloOffer, PhloScheduleBinding,
};
use rholang::rust::interpreter::accounting::rev_stack::native::rev_wallet_definition;
use rholang::rust::interpreter::accounting::rev_stack::process::{
    has_bare_stack, self_sealed_envelope,
};
use rholang::rust::interpreter::accounting::rev_stack::region::{
    named_owners, paying_owners, signature_owner,
};
use rholang::rust::interpreter::accounting::rev_stack::CellStore;
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, part 3a): the close budgets
// carry the block's close handle. It was:
//     wallet_channel_id, CloseHolds, RevAmount, RevStackError, WalletOwner,
use rholang::rust::interpreter::accounting::rev_stack::{
    wallet_channel_id, CloseHandle, CloseHolds, RevAmount, RevStackError, WalletOwner,
};
// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; Points 3 and 4, part 3b): the
// checked journal gives the fold's firings.
use rholang::rust::interpreter::accounting::CheckedNativeOperationJournal;
use rholang::rust::interpreter::accounting::{
    decode_native_budget_recording, decode_native_operation_journal, funding_sig, CloseObservation,
    NativeBudgetRecording, NativeOperationRecord, NativeRuntimeConfig, RuntimeBudget,
};
use rholang::rust::interpreter::compiler::compiler::Compiler;
use rholang::rust::interpreter::errors::InterpreterError;
use rholang::rust::interpreter::external_services::ExternalServices;
use rholang::rust::interpreter::interpreter::{EvaluateResult, InterpreterImpl};
use rholang::rust::interpreter::matcher::r#match::Matcher;
use rholang::rust::interpreter::merging::rholang_merging_logic::RholangMergingLogic;
use rholang::rust::interpreter::reduce::ReducerCore;
use rholang::rust::interpreter::rho_runtime::RhoRuntime;
// Changed by the ca-canary merge of 2026-11-28 (D.1, scope D; d1-reporting-design.md section 4,
// step 4): the import adds `RhoSpaceLogger`, the reporting logger of a block report.
use rholang::rust::interpreter::rho_runtime::{
    create_native_replay_env_with_logger, NativeReplayEnvironment, RhoHistoryRepository,
    RhoSpaceLogger,
};
use rholang::rust::interpreter::rho_type::RhoNumber;
use rholang::rust::interpreter::system_processes::{
    BlockData, DeployData as SystemProcessDeployData,
};
use rspace_plus_plus::rspace::errors::RSpaceError;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::hashing::stable_hash_provider;
use rspace_plus_plus::rspace::merger::merging_logic::{MergeType, NumberChannelsEndVal};
use rspace_plus_plus::rspace::trace::event::Event as RspaceEvent;
use shared::rust::u256::U256;

use super::block_record::EnvelopeOutcome;
use super::body::StateHash;
use super::gate::{GateEntry, GateInput, GateOutcome, WalletId};
use super::genesis_policy::read_genesis_policy;
use super::resource_policy::ShardGenesisPolicy;
use super::run::ProcessedEnvelope;
use super::surface::BlockPurses;
use crate::rust::errors::CasperError;
use crate::rust::rholang::runtime::RuntimeOps;
use crate::rust::util::event_converter;
use crate::rust::util::rholang::acceptance::OfferedCandidateLimits;
// Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.2): the replay
// limits moved from direct_wallet_funding, which retires, to production_limits (imported below). It
// was `use crate::rust::util::rholang::costacc::direct_wallet_funding::NativeFundedReplayLimits;`.
use crate::rust::util::rholang::costacc::offered_evidence::encode_measured_runtime_recording;
use crate::rust::util::rholang::costacc::offered_evidence::native_user_event_count;
use crate::rust::util::rholang::costacc::production_limits::{
    offered_funded_v6_recording_limits, offered_funded_v6_replay_limits,
    offered_funded_v6_trace_limits, NativeFundedReplayLimits,
};
use crate::rust::util::rholang::runtime_manager::RuntimeManager;
use crate::rust::util::rholang::tools::Tools;

fn invalid(message: impl std::fmt::Display) -> CasperError {
    CasperError::RuntimeError(message.to_string())
}

#[derive(Clone, Debug)]
pub struct MeterPolicy {
    genesis: Arc<ShardGenesisPolicy>,
    minimum_price: U256,
}

impl MeterPolicy {
    pub fn at_genesis(genesis: Arc<ShardGenesisPolicy>, minimum_price: U256) -> Self {
        MeterPolicy {
            genesis,
            minimum_price,
        }
    }

    pub fn minimum_price(&self) -> U256 { self.minimum_price }

    pub fn schedule(&self) -> Result<PhloScheduleV1<'_>, CasperError> {
        self.genesis.schedule.schedule().map_err(invalid)
    }

    pub fn trace_limits(&self) -> NativeBudgetTraceLimits { offered_funded_v6_trace_limits() }

    pub fn replay_limits(&self) -> NativeFundedReplayLimits { offered_funded_v6_replay_limits() }

    // Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.2; review
    // decision F6): the one record-room function of the meter and of the exploratory dry run, so it
    // takes no policy. The dry run's copy (`native_record_room`,
    // direct_wallet_funding/execution.rs:331) retires with its file. It was
    // `pub fn record_room(&self) -> u64 {`.
    pub fn record_room() -> u64 {
        let protocol = offered_funded_v6_limits();
        let replay = offered_funded_v6_replay_limits();
        let room = (replay.trace.telemetry_bytes / 3)
            .min(protocol.deploy_log_bytes / 3)
            .min(protocol.evidence.total_bytes / 2);
        u64::try_from(room).unwrap_or(0)
    }

    fn bind_contract<'a>(
        &self,
        controls: CheckedPhloControls<'a>,
        binding: &PhloScheduleBinding<'_>,
        bound_source: NativeBoundSource,
    ) -> Result<NativePhloExecutionContract<'a>, Rejection> {
        let genesis = self.schedule().map_err(Rejection::Fault)?;
        let environment = controls.schedule().environment;
        if controls.minimum_price() != self.minimum_price
            || environment.protocol_version != genesis.protocol_version
            || environment.shard != genesis.shard
        {
            return Err(Rejection::Terms(
                "captured phlo context differs from the adopted genesis policy".to_string(),
            ));
        }
        let required = PhloScheduleBinding::new(&genesis, PhloGenesisPolicy::LIMITS)
            .map_err(|error| Rejection::Fault(invalid(error)))?;
        binding
            .bind_policy(required.policy())
            .map_err(|error| Rejection::Terms(error.to_string()))?;
        NativePhloExecutionContract::new(controls, binding, bound_source).map_err(|error| {
            match error {
                NativePhloExecutionError::Work(FundingSearchError::AllocationFailed) => {
                    Rejection::Fault(invalid(error))
                }
                other => Rejection::Terms(other.to_string()),
            }
        })
    }
}

#[derive(Clone, Default)]
pub struct MeterSource {
    policy: Arc<tokio::sync::OnceCell<Option<Arc<MeterPolicy>>>>,
}

impl MeterSource {
    pub fn given(policy: Arc<MeterPolicy>) -> Self {
        MeterSource {
            policy: Arc::new(tokio::sync::OnceCell::from(Some(policy))),
        }
    }

    pub async fn policy(
        &self,
        runtime_manager: &RuntimeManager,
        root: &StateHash,
    ) -> Result<Option<Arc<MeterPolicy>>, CasperError> {
        self.policy
            .get_or_try_init(|| read_meter_policy(runtime_manager, root))
            .await
            .cloned()
    }
}

async fn read_meter_policy(
    runtime_manager: &RuntimeManager,
    root: &StateHash,
) -> Result<Option<Arc<MeterPolicy>>, CasperError> {
    let Some(genesis) = read_genesis_policy(runtime_manager, root).await? else {
        return Ok(None);
    };
    let Some(parameters) = runtime_manager.get_consensus_parameters(root).await? else {
        return Ok(None);
    };
    Ok(Some(Arc::new(MeterPolicy::at_genesis(
        Arc::new(genesis),
        U256::from(parameters.min_phlo_price),
    ))))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EnvelopeDemand {
    Unparsed,
    InvalidTerms,
    Estimated(LaneDemand),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaneDemand {
    pub bound: Option<u64>,
    pub lanes: Vec<(WalletOwner, u64)>,
    pub keys: Vec<[u8; 32]>,
    pub funding_lane: [u8; 32],
    pub foreign: bool,
    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 22; step 5, decision O-9 option a):
    // the lane of each seal of the term whose owner is known before the run (`seal_lanes`).
    pub seal_lanes: Vec<(WalletOwner, [u8; 32])>,
}

impl LaneDemand {
    pub fn without_estimate(funding_lane: [u8; 32]) -> Self {
        LaneDemand {
            bound: None,
            lanes: Vec::new(),
            keys: Vec::new(),
            funding_lane,
            foreign: false,
            // Added by the ca-canary merge of 2026-11-25 (DR-139 item 22; step 5, decision O-9
            // option a).
            seal_lanes: Vec::new(),
        }
    }

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 22; step 5, decision O-9 option
    // a): the owner test moved to `client_owner`, which `client_lanes` also applies to the seal
    // lanes. It was:
    // fn client(&self, lane: usize, input: &GateInput, payers: &[WalletOwner]) -> bool {
    //     let (owner, _) = &self.lanes[lane];
    //     if self.keys[lane] == self.funding_lane || payers.contains(owner) {
    //         return true;
    //     }
    //     match owner {
    //         WalletOwner::Compound(parts) if !input.joint.contains(owner) => {
    //             parts.iter().all(|part| payers.contains(part))
    //         }
    //         _ => false,
    //     }
    // }
    fn client(&self, lane: usize, input: &GateInput, payers: &[WalletOwner]) -> bool {
        self.keys[lane] == self.funding_lane
            || Self::client_owner(&self.lanes[lane].0, input, payers)
    }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 22; step 5, decision O-9 option a):
    // an owner whose lane the payers pay: a payer, or a compound outside the joint wallets whose
    // parts all pay.
    fn client_owner(owner: &WalletOwner, input: &GateInput, payers: &[WalletOwner]) -> bool {
        if payers.contains(owner) {
            return true;
        }
        match owner {
            WalletOwner::Compound(parts) if !input.joint.contains(owner) => {
                parts.iter().all(|part| payers.contains(part))
            }
            _ => false,
        }
    }

    pub fn gate_bound(&self, input: &GateInput, payers: &[WalletOwner]) -> Option<u64> {
        let bound = self.bound?;
        match !self.foreign && (0..self.lanes.len()).all(|lane| self.client(lane, input, payers)) {
            true => Some(bound),
            false => None,
        }
    }

    pub fn delta(&self, input: &GateInput, payers: &[WalletOwner]) -> Option<u64> {
        let limit = u64::try_from(input.phlo_limit).ok()?;
        Some(
            self.gate_bound(input, payers)
                .map_or(limit, |bound| bound.min(limit)),
        )
    }

    pub fn share(
        &self,
        input: &GateInput,
        payers: &[WalletOwner],
        wallet: &WalletOwner,
        delta: u64,
    ) -> u64 {
        if self.gate_bound(input, payers).is_none() {
            return delta;
        }
        let mut sum = 0u64;
        for (owner, layer) in &self.lanes {
            let pays = owner == wallet
                || matches!(owner, WalletOwner::Compound(parts)
                    if !input.joint.contains(owner) && parts.contains(wallet));
            if pays {
                sum = sum.saturating_add(*layer);
            }
        }
        sum.min(delta)
    }

    pub fn client_lanes(&self, input: &GateInput, payers: &[WalletOwner]) -> BTreeSet<[u8; 32]> {
        let mut lanes = BTreeSet::new();
        lanes.insert(self.funding_lane);
        for lane in 0..self.lanes.len() {
            if self.client(lane, input, payers) {
                lanes.insert(self.keys[lane]);
            }
        }
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 22; step 5, decision O-9 option
        // a): the lane of each seal whose owner the payers pay is a client lane, whatever the
        // estimate names, as the base branch takes the source lanes of the payers
        // (`client_lane_set`, `source_lanes`).
        for (owner, lane) in &self.seal_lanes {
            if Self::client_owner(owner, input, payers) {
                lanes.insert(*lane);
            }
        }
        lanes
    }

    pub fn lane_bounds(
        &self,
        input: &GateInput,
        payers: &[WalletOwner],
    ) -> BTreeMap<[u8; 32], u64> {
        let mut bounds = BTreeMap::new();
        if self.gate_bound(input, payers).is_none() {
            return bounds;
        }
        bounds.insert(self.funding_lane, 0);
        for (key, (_, layer)) in self.keys.iter().zip(&self.lanes) {
            bounds.insert(*key, *layer);
        }
        bounds
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Classified {
    pub named: Vec<WalletOwner>,
    pub sealed: Vec<WalletOwner>,
    pub bare_stack: bool,
    pub demand: EnvelopeDemand,
}

enum Rejection {
    Terms(String),
    Fault(CasperError),
}

impl Rejection {
    fn into_error(self) -> CasperError {
        match self {
            Rejection::Terms(reason) => invalid(reason),
            Rejection::Fault(error) => error,
        }
    }
}

fn wire_allocation(error: &PhloWireError) -> bool {
    matches!(error, PhloWireError::AllocationFailed)
}

fn schedule_allocation(error: &PhloScheduleError) -> bool {
    matches!(
        error,
        PhloScheduleError::Wire(PhloWireError::AllocationFailed)
    )
}

fn controls_allocation(error: &PhloControlsWireError) -> bool {
    match error {
        PhloControlsWireError::Schedule(error) => schedule_allocation(error),
        PhloControlsWireError::Wire(error) => wire_allocation(error),
        _ => false,
    }
}

fn source_allocation(error: &PhloSourceError) -> bool {
    match error {
        PhloSourceError::Resource(PhloResourceKeyError::Wire(error)) => wire_allocation(error),
        PhloSourceError::Wire(error) => wire_allocation(error),
        _ => false,
    }
}

// Changed by the ca-canary merge of 2026-11-28 (DR-139 item 28; step 7, S7's REQ-1): pub(crate) for
// the gate's intent decode. It was:
// fn intent_allocation(error: &PhloFundingIntentV3Error) -> bool {
pub(crate) fn intent_allocation(error: &PhloFundingIntentV3Error) -> bool {
    match error {
        PhloFundingIntentV3Error::Base(PhloFundingIntentError::Controls(error)) => {
            controls_allocation(error)
        }
        PhloFundingIntentV3Error::Base(PhloFundingIntentError::Source(error)) => {
            source_allocation(error)
        }
        PhloFundingIntentV3Error::Base(PhloFundingIntentError::Wire(error)) => {
            wire_allocation(error)
        }
        PhloFundingIntentV3Error::Wire(error) => wire_allocation(error),
        PhloFundingIntentV3Error::QuoteEvidence(PhloQuoteV2Error::Wire(error)) => {
            wire_allocation(error)
        }
        _ => false,
    }
}

fn rejected<E: std::fmt::Display>(error: E, allocation: bool) -> Rejection {
    match allocation {
        true => Rejection::Fault(invalid(error)),
        false => Rejection::Terms(error.to_string()),
    }
}

// Changed by the ca-canary merge of 2026-11-28 (DR-139 item 28; step 7, S7's REQ-1): pub(crate) for
// the gate's intent decode. It was:
// fn candidate_limits() -> OfferedCandidateLimits {
pub(crate) fn candidate_limits() -> OfferedCandidateLimits {
    let base = offered_funded_v6_limits().envelope.payload.funding;
    OfferedCandidateLimits {
        funding: models::rust::phlo_intent::PhloFundingIntentV3Limits {
            wire: base.wire,
            base,
            grant_uses: base.wire.total_bytes / 8,
            grant_id_bytes: base.wire.field_bytes,
            quote_evidence_bytes: base.wire.field_bytes,
        },
        max_phlo_limit: i64::MAX as u64,
    }
}

fn decode_intent(
    signed: &Cosigned<OfferedFundedDeploy>,
) -> Result<PhloFundingIntentV3<'_>, Rejection> {
    PhloFundingIntentV3::decode(signed.data.funding_intent(), candidate_limits().funding).map_err(
        |error| {
            let allocation = intent_allocation(&error);
            rejected(error, allocation)
        },
    )
}

fn select_schedule<'i, 't>(
    intent: &'i PhloFundingIntentV3<'t>,
    signed_price: U256,
) -> Result<&'i PhloScheduleV1<'t>, Rejection> {
    let mut selected = None;
    for schedule in &intent.base.controls.permitted_schedules {
        let digest = schedule
            .digest(PhloGenesisPolicy::LIMITS)
            .map_err(|error| {
                let allocation = schedule_allocation(&error);
                rejected(error, allocation)
            })?;
        if schedule.actual_price == signed_price
            && digest == intent.base.schedule_commitment
            && selected.replace(schedule).is_some()
        {
            return Err(Rejection::Terms(
                "offered intent selects more than one concrete schedule".to_string(),
            ));
        }
    }
    selected.ok_or_else(|| {
        Rejection::Terms("offered intent has no matching signed schedule".to_string())
    })
}

fn bind_schedule<'a>(
    selected: &'a PhloScheduleV1<'a>,
) -> Result<PhloScheduleBinding<'a>, Rejection> {
    PhloScheduleBinding::new(selected, PhloGenesisPolicy::LIMITS).map_err(|error| {
        let allocation = schedule_allocation(&error);
        rejected(error, allocation)
    })
}

fn bind_controls<'a>(
    intent: &'a PhloFundingIntentV3<'_>,
) -> Result<PhloControlsBinding<'a>, Rejection> {
    PhloControlsBinding::new(
        &intent.base.controls,
        candidate_limits().funding.base.controls(),
    )
    .map_err(|error| {
        let allocation = controls_allocation(&error);
        rejected(error, allocation)
    })
}

fn controls_view<'a>(
    controls: &'a PhloControlsBinding<'_>,
) -> Result<PhloControlsView<'a>, Rejection> {
    controls.view().map_err(|error| {
        let allocation = wire_allocation(&error);
        rejected(error, allocation)
    })
}

fn check_controls<'a>(
    policy: &MeterPolicy,
    signed: &Cosigned<OfferedFundedDeploy>,
    view: &'a PhloControlsView<'_>,
    schedule: &'a PhloScheduleBinding<'_>,
    resource_bound: u64,
) -> Result<CheckedPhloControls<'a>, Rejection> {
    check_offered_phlo_controls(
        schedule.schedule().environment,
        policy.minimum_price(),
        U256::MAX,
        PhloOffer {
            limit: signed.data.phlo_limit(),
            price: signed.data.phlo_price(),
        },
        view.terms(),
        schedule.schedule(),
        resource_bound,
    )
    .map(|checked| checked.controls())
    .map_err(|error| Rejection::Terms(error.to_string()))
}

pub fn classify(
    policy: Option<&MeterPolicy>,
    core: &ReducerCore,
    envelope: &DeployEnvelope,
) -> Result<Classified, CasperError> {
    let source = &envelope.body().term;
    // Changed by the ca-canary merge of 2026-11-28 (R-7): the gate reads the term that the run
    // executes, so the parsed term is filled before it is read. It was:
    // let Some(term) = normalizer_env_from_envelope(envelope)
    let Some(mut term) = normalizer_env_from_envelope(envelope)
        .ok()
        .and_then(|env| Compiler::source_to_adt_with_normalizer_env(source, env).ok())
    else {
        return Ok(Classified {
            named: Vec::new(),
            sealed: Vec::new(),
            bare_stack: false,
            demand: EnvelopeDemand::Unparsed,
        });
    };
    // Added by the ca-canary merge of 2026-11-28 (R-7): the estimate binds the contract of the
    // run and fills `term` with its signed limit, as the native run does (rholang
    // interpreter.rs:163-176), before the payers, the bare-stack check and the seal lanes read
    // the term. A term without a contract stays unfilled.
    let estimated = policy.map(|policy| estimated_demand(policy, core, envelope, &mut term));
    let bare_stack = has_bare_stack(&term);
    let (named, sealed) = match self_sealed_envelope(&term) {
        Some(process) => (Vec::new(), vec![process]),
        None => (named_owners(&term), Vec::new()),
    };
    // Changed by the ca-canary merge of 2026-11-28 (R-7): the estimate ran on the filled term
    // above. It was:
    // let demand = match policy.map(|policy| estimated_demand(policy, core, envelope)) {
    let demand = match estimated {
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 22; step 5, decision O-9
        // option a): the demand also holds the lanes of the term's seals. It was:
        // Some(Ok(demand)) => EnvelopeDemand::Estimated(demand),
        Some(Ok(demand)) => EnvelopeDemand::Estimated(LaneDemand {
            seal_lanes: seal_lanes(&term),
            ..demand
        }),
        None | Some(Err(Rejection::Terms(_))) => EnvelopeDemand::InvalidTerms,
        // Changed by the ca-canary merge of 2026-11-28 (R-7): the gate's term is the only parse
        // that the estimate reads, so it is dropped without recursion, as the estimate dropped
        // its own parse. It was:
        // Some(Err(Rejection::Fault(error))) => return Err(error),
        Some(Err(Rejection::Fault(error))) => {
            dismantle_term(term);
            return Err(error);
        }
    };
    // Added by the ca-canary merge of 2026-11-28 (R-7): the term is dropped without recursion.
    dismantle_term(term);
    Ok(Classified {
        named,
        sealed,
        bare_stack,
        demand,
    })
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 22; step 5, decision O-9 option a): the
// lane of each seal of the term whose owner is known before the run, with that owner, in the
// order of the term. A hash seal names the owner of its process and a `new` injection the owner
// of its name. A seal that only the run resolves has no entry.
pub fn seal_lanes(term: &models::rhoapi::Par) -> Vec<(WalletOwner, [u8; 32])> {
    use rholang::rust::interpreter::accounting::rev_stack::region::{
        resolved_owners, resolved_signatures,
    };

    let owners = resolved_owners(term);
    let signatures = resolved_signatures(term);
    let mut lanes = Vec::with_capacity(owners.len());
    for (owner, signature) in owners.into_iter().zip(&signatures) {
        if let Ok(sig) = cost_signature_to_sig(signature) {
            lanes.push((owner, sig.lane_hash()));
        }
    }
    lanes
}

// Changed by the ca-canary merge of 2026-11-28 (R-7): the estimate reads the term that `classify`
// parsed and fills it like the run. It was:
// fn estimated_demand(
//     policy: &MeterPolicy,
//     core: &ReducerCore,
//     envelope: &DeployEnvelope,
// ) -> Result<LaneDemand, Rejection> {
fn estimated_demand(
    policy: &MeterPolicy,
    core: &ReducerCore,
    envelope: &DeployEnvelope,
    term: &mut models::rhoapi::Par,
) -> Result<LaneDemand, Rejection> {
    let DeployEnvelopeRef::OfferedFunded(signed) = envelope.view() else {
        return Err(Rejection::Terms(
            "a protocol-6 envelope must use the offered-funded authorization".to_string(),
        ));
    };
    let limit = u64::try_from(signed.data.phlo_limit())
        .map_err(|_| Rejection::Terms("offered phloLimit is negative".to_string()))?;
    let intent = decode_intent(signed)?;
    let selected = select_schedule(&intent, signed.data.phlo_price())?;
    let schedule = bind_schedule(selected)?;
    let controls = bind_controls(&intent)?;
    let view = controls_view(&controls)?;
    let checked = check_controls(policy, signed, &view, &schedule, limit)?;
    // Changed by the ca-canary merge of 2026-11-28 (R-7): the run fills each seal that declares no
    // limit with the signed limit of this contract (`NativeRuntimeConfig::new` reads
    // `contract.controls().terms().limit`), so the gate fills its term with the same limit. It was:
    // policy.bind_contract(checked, &schedule, NativeBoundSource::SignedLimit)?;
    let contract = policy.bind_contract(checked, &schedule, NativeBoundSource::SignedLimit)?;
    fill_firing_limits(term, contract.controls().terms().limit);
    if signed
        .selected_signers_v61()
        .map_or(true, |signers| signers.is_empty())
    {
        return Err(Rejection::Terms(
            "a protocol-6 envelope selects no signer".to_string(),
        ));
    }
    let funding = funding_sig(signed);
    // Changed by the ca-canary merge of 2026-11-28 (R-7): the estimate resolves and sizes the
    // filled term. `estimate_offered_term` parsed the source again and filled each undeclared
    // seal with `u64::MAX`, so a hash seal over such a process had a lane that the run never
    // uses. It was:
    // let normalizer_env = normalizer_env_from_envelope(envelope)
    //     .map_err(|error| Rejection::Terms(error.to_string()))?;
    // let estimate = estimate_offered_term(
    //     &envelope.body().term,
    //     normalizer_env,
    //     crate::rust::util::rholang::tools::Tools::user_envelope_rng(envelope),
    //     &funding,
    //     schedule.descriptor(),
    //     core,
    // )
    // .map_err(|error| Rejection::Terms(error.to_string()))?;
    let resolved = resolve_lexical_names_for_funding(
        term,
        crate::rust::util::rholang::tools::Tools::user_envelope_rng(envelope),
        &core.urn_map,
    )
    .map_err(|error| Rejection::Terms(error.to_string()))?;
    let estimate = linear_cost_estimate(&resolved, &funding, schedule.descriptor(), core);
    dismantle_term(resolved);
    let estimate = estimate.map_err(|error| Rejection::Terms(error.to_string()))?;
    let bounds = estimate
        .layer_bounds(schedule.descriptor())
        .map_err(|error| Rejection::Terms(error.to_string()))?;
    let mut counted = BTreeSet::new();
    counted.extend(estimate.quantities.keys().map(|(lane, _)| *lane));
    let mut lanes = Vec::with_capacity(counted.len());
    let mut keys = Vec::with_capacity(counted.len());
    let mut foreign = false;
    let mut overflow = false;
    for lane in counted {
        let owner = estimate.signatures.get(&lane).and_then(lane_owner);
        match (owner, bounds.get(&lane)) {
            (Some(owner), Some(Some(layer))) => {
                lanes.push((owner, *layer));
                keys.push(lane);
            }
            (Some(owner), Some(None)) => {
                overflow = true;
                lanes.push((owner, u64::MAX));
                keys.push(lane);
            }
            _ => foreign = true,
        }
    }
    let complete = matches!(estimate.completeness, Completeness::Complete) && !overflow;
    Ok(LaneDemand {
        bound: complete.then_some(estimate.bound_phlo),
        lanes,
        keys,
        funding_lane: funding.lane_hash(),
        foreign,
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 22; step 5, decision O-9 option
        // a): `classify` sets the seal lanes from the parsed term.
        seal_lanes: Vec::new(),
    })
}

fn leaf_owners(signature: &CostSignature) -> Option<Vec<(WalletOwner, &CostSignature)>> {
    let mut leaves = Vec::new();
    let mut stack = vec![signature];
    while let Some(next) = stack.pop() {
        match &next.value {
            Some(CostSignatureValue::Compound(compound)) if !compound.elements.is_empty() => {
                stack.extend(compound.elements.iter().rev())
            }
            Some(
                CostSignatureValue::Ground(_)
                | CostSignatureValue::Name(_)
                | CostSignatureValue::Quote(_),
            ) => leaves.push((signature_owner(next).ok()?, next)),
            _ => return None,
        }
    }
    Some(leaves)
}

pub fn lane_owner(signature: &CostSignature) -> Option<WalletOwner> {
    let leaves = leaf_owners(signature)?;
    let mut owners = Vec::with_capacity(leaves.len());
    owners.extend(leaves.into_iter().map(|(owner, _)| owner));
    WalletOwner::compound(owners).ok()
}

fn custody_of(owner: &WalletOwner) -> Option<[u8; 32]> { wallet_channel_id(owner).try_into().ok() }

pub fn v6_purse_of(signature: &CostSignature) -> Option<OwnerPurseSet> {
    let leaves = leaf_owners(signature)?;
    if let [(owner, _)] = leaves.as_slice() {
        return Some(OwnerPurseSet::Single(OwnerPurse {
            custody: custody_of(owner)?,
            signature: signature.clone(),
        }));
    }
    let mut owners = Vec::with_capacity(leaves.len());
    let mut atoms = Vec::with_capacity(leaves.len());
    for (owner, leaf) in leaves {
        atoms.push(OwnerPurse {
            custody: custody_of(&owner)?,
            signature: leaf.clone(),
        });
        owners.push(owner);
    }
    let vault = WalletOwner::compound(owners).ok()?;
    Some(OwnerPurseSet::Compound {
        vault: OwnerPurse {
            custody: custody_of(&vault)?,
            signature: signature.clone(),
        },
        atoms: atoms.into(),
    })
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5, part 3c; C1 read switch): the
// owner table of a recording, keyed by custody, with the room `room`. Replay and the tests read
// the recorded entries through it, so no read depends on the signature of an entry.
pub fn v6_recorded_owner_table(
    recording: &NativeBudgetRecording,
    room: usize,
) -> Result<OwnerTable, CasperError> {
    // Changed by the ca-canary merge of 2026-11-28 (group C, option G; C1 owner-table switch, S5-R):
    // the record keys each entry by its custody, so the builder locates nothing. It was:
    // recorded_owner_table(&recording.owner_table, &v6_purse_of, room).map_err(invalid)
    recorded_owner_table(&recording.owner_table, room).map_err(invalid)
}

fn purse_owner(custody: &[u8; 32], signature: &CostSignature) -> Result<WalletOwner, CasperError> {
    let owner = lane_owner(signature)
        .ok_or_else(|| invalid("an owner purse has a signature that names no wallet"))?;
    match custody_of(&owner) {
        Some(found) if found == *custody => Ok(owner),
        _ => Err(invalid(
            "an owner purse's custody differs from the wallet of its signature",
        )),
    }
}

#[derive(Clone)]
pub struct OwnerBudgets {
    purses: Arc<BlockPurses>,
    runs: NonZeroU64,
}

impl OwnerBudgets {
    pub fn new(purses: Arc<BlockPurses>, gate: &GateOutcome) -> Self {
        let admitted = gate.entries.iter().filter(|entry| entry.admitted()).count();
        let runs =
            NonZeroU64::new(u64::try_from(admitted).unwrap_or(u64::MAX)).unwrap_or(NonZeroU64::MIN);
        OwnerBudgets { purses, runs }
    }

    pub fn purses(&self) -> &Arc<BlockPurses> { &self.purses }

    pub fn budget(&self, owner: &WalletOwner) -> Result<U256, CasperError> {
        Ok(self.purses.free(owner)?.div_rem_u64(self.runs).0)
    }

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5, part 3b; option G
    // item 2): each new entry also takes its funded byte at the pre-state R, the test that
    // `funded_marks` applied, from the signature of its note. Until the owner-table switch (C1)
    // the byte rides in the table's funded marks, which keep the marks of the prior table. It was:
    // pub fn table(&self, noted: &[OwnerPurse], prior: &OwnerTable) -> Result<OwnerTable, CasperError> {
    //     let free = prior.room().saturating_sub(prior.len());
    //     let fresh = &noted[..free.min(noted.len())];
    //     let mut entries = Vec::with_capacity(prior.len().saturating_add(fresh.len()));
    //     entries.extend(prior.entries().iter().cloned());
    //     for purse in fresh {
    //         let owner = purse_owner(&purse.custody, &purse.signature)?;
    //         entries.push((purse.custody, OwnerTableEntry {
    //             signature: purse.signature.clone(),
    //             budget: self.budget(&owner)?,
    //         }));
    //     }
    //     entries.sort_by_key(|(custody, _)| *custody);
    //     OwnerTable::new(entries, prior.room()).map_err(invalid)
    // }
    // Changed by the ca-canary merge of 2026-11-28 (group C, option G; C1 owner-table switch, S5-R):
    // each new entry carries its funded byte, and the prior entries keep theirs, so the table has
    // no separate marks. The body was:
    // let free = prior.room().saturating_sub(prior.len());
    // let fresh = &noted[..free.min(noted.len())];
    // let mut entries = Vec::with_capacity(prior.len().saturating_add(fresh.len()));
    // entries.extend(prior.entries().iter().cloned());
    // let mut funded = prior.funded().clone();
    // for purse in fresh {
    //     let owner = purse_owner(&purse.custody, &purse.signature)?;
    //     entries.push((purse.custody, OwnerTableEntry {
    //         signature: purse.signature.clone(),
    //         budget: self.budget(&owner)?,
    //     }));
    //     if joint_wallet_funded(&self.purses, &owner)? {
    //         funded.insert(purse.custody);
    //     }
    // }
    // entries.sort_by_key(|(custody, _)| *custody);
    // OwnerTable::new(entries, prior.room())
    //     .and_then(|table| table.with_funded(funded))
    //     .map_err(invalid)
    pub fn table(
        &self,
        noted: &[OwnerPurse],
        prior: &OwnerTable,
    ) -> Result<OwnerTable, CasperError> {
        let free = prior.room().saturating_sub(prior.len());
        let fresh = &noted[..free.min(noted.len())];
        let mut entries = Vec::with_capacity(prior.len().saturating_add(fresh.len()));
        entries.extend(prior.entries().iter().cloned());
        for purse in fresh {
            let owner = purse_owner(&purse.custody, &purse.signature)?;
            entries.push((purse.custody, OwnerTableEntry {
                budget: self.budget(&owner)?,
                funded: joint_wallet_funded(&self.purses, &owner)?,
            }));
        }
        entries.sort_by_key(|(custody, _)| *custody);
        OwnerTable::new(entries, prior.room()).map_err(invalid)
    }

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5, part 3b; option G
    // item 5): replay no longer checks every entry from its signature. `verify_reads` checks the
    // entries that replay read, after the drain. It was:
    // pub fn check(&self, table: &OwnerTable) -> Result<(), CasperError> {
    //     for (custody, entry) in table.entries() {
    //         let owner = purse_owner(custody, &entry.signature)?;
    //         if self.budget(&owner)? != entry.budget {
    //             return Err(invalid(
    //                 "a recorded owner budget differs from its budget at the pre-state",
    //             ));
    //         }
    //     }
    //     Ok(())
    // }

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5, part 3b; option G
    // items 2 and 5): `table` computes the funded byte of each new entry, and `verify_reads`
    // checks the byte of each read entry. It was:
    // pub fn funded_marks(&self, table: &OwnerTable) -> Result<BTreeSet<[u8; 32]>, CasperError> {
    //     let mut marks = BTreeSet::new();
    //     for (custody, entry) in table.entries() {
    //         let owner = purse_owner(custody, &entry.signature)?;
    //         if joint_wallet_funded(&self.purses, &owner)? {
    //             marks.insert(*custody);
    //         }
    //     }
    //     Ok(marks)
    // }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5, part 3b; option G item
    // 5; revision 2 section 4, check 17): the verification of every entry that replay read, with
    // the smallest signature that the read log kept for its custody. The signature names the
    // owner of the custody, the owner's budget at the pre-state R is the entry's budget, and the
    // entry's funded byte is whether the owner is a compound whose joint wallet holds REV at R. A
    // mismatch differs. A store read error keeps its own class, so `classify` makes an availability
    // error a fault.
    pub fn verify_reads(
        &self,
        reads: &BTreeMap<[u8; 32], CostSignature>,
        table: &OwnerTable,
    ) -> Result<(), CasperError> {
        for (custody, signature) in reads {
            let owner = purse_owner(custody, signature)?;
            let entry = table.get(custody).ok_or_else(|| {
                invalid("replay read an owner entry that its table does not list")
            })?;
            if self.budget(&owner)? != entry.budget {
                return Err(invalid(
                    "a read owner budget differs from its budget at the pre-state",
                ));
            }
            let purse = OwnerPurse {
                custody: *custody,
                signature: signature.clone(),
            };
            if joint_wallet_funded(&self.purses, &owner)? != table.is_funded(&purse, None) {
                return Err(invalid(
                    "a read owner entry's funded byte differs from the pre-state",
                ));
            }
        }
        Ok(())
    }
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5, part 3b; option G item 7;
// revision 2 section 4, check 10): the end check of a replayed run. Replay may consult an unlisted
// purse only when the table is full, so C_U is empty or the table has no room. Otherwise play left
// a consulted purse out of the table, and the record differs.
pub fn owner_end_check(
    consulted: &BTreeMap<[u8; 32], CostSignature>,
    table: &OwnerTable,
) -> Result<(), CasperError> {
    match consulted.is_empty() || !table.has_room() {
        true => Ok(()),
        false => Err(invalid(
            "replay consulted an unlisted owner purse while its table had room",
        )),
    }
}

fn joint_wallet_funded(purses: &BlockPurses, owner: &WalletOwner) -> Result<bool, CasperError> {
    match owner {
        WalletOwner::Compound(_) => Ok(!purses.balance(owner)?.is_zero()),
        _ => Ok(false),
    }
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5, S3-U and arbitration U5): the
// pre-state source of every v6 owner binding. It reads whether the joint wallet of a compound
// vault that the owner table does not list holds REV at the block's pre-state R, with the
// function and the cache of the funded marks (`BlockPurses::balance`), so play and replay read
// one bit. A read error stays in the binding's fault slot (`check_pre_state_funding`).
struct PreStateVaultFunding(Arc<BlockPurses>);

impl PreStateFunding for PreStateVaultFunding {
    fn joint_wallet_funded(&self, vault: &OwnerPurse) -> Result<bool, PreStateFundingError> {
        purse_owner(&vault.custody, &vault.signature)
            .and_then(|owner| joint_wallet_funded(&self.0, &owner))
            .map_err(|error| PreStateFundingError(Arc::new(error)))
    }
}

fn pre_state_source(purses: &Arc<BlockPurses>) -> Arc<dyn PreStateFunding> {
    Arc::new(PreStateVaultFunding(Arc::clone(purses)))
}

pub fn check_pre_state_funding(binding: &OwnerFundingBinding) -> Result<(), CasperError> {
    match binding.pre_state_funding_fault() {
        Some(fault) => Err(CasperError::PreStateFundingRead(fault.0.to_string())),
        None => Ok(()),
    }
}

pub fn owner_binding(
    client_lanes: &BTreeSet<[u8; 32]>,
    budgets: &OwnerBudgets,
    table: OwnerTable,
) -> Result<Arc<OwnerFundingBinding>, CasperError> {
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5, part 3b; option G item
    // 2): the table carries the funded byte of each entry from `OwnerBudgets::table`, so the
    // binding reads nothing more. It was:
    // let marks = budgets.funded_marks(&table)?;
    // let table = table.with_funded(marks).map_err(invalid)?;
    Ok(Arc::new(OwnerFundingBinding::with_pre_state_funding(
        client_lanes.clone(),
        v6_purse_of,
        table,
        pre_state_source(budgets.purses()),
    )))
}

fn relist(
    budgets: &OwnerBudgets,
    table: &OwnerTable,
    noted: &[OwnerPurse],
) -> Result<Option<OwnerTable>, CasperError> {
    match noted.is_empty() || !table.has_room() {
        true => Ok(None),
        false => budgets.table(noted, table).map(Some),
    }
}

#[derive(Clone)]
pub struct RunPlan {
    pub deploy_id: DeployIdV6,
    pub delta: u64,
    pub bound_source: NativeBoundSource,
    pub shares: BTreeMap<WalletId, u64>,
    pub lane_bounds: BTreeMap<[u8; 32], u64>,
    pub client_lanes: BTreeSet<[u8; 32]>,
    pub owner_room: usize,
    pub budgets: OwnerBudgets,
    pub joint: Vec<WalletOwner>,
}

pub fn plan(
    input: &GateInput,
    entry: &GateEntry,
    budgets: &OwnerBudgets,
) -> Result<RunPlan, CasperError> {
    let EnvelopeDemand::Estimated(demand) = &input.demand else {
        return Err(invalid("an admitted envelope has no estimated demand"));
    };
    let payers = input.paying_wallets();
    let limit = u64::try_from(input.phlo_limit)
        .map_err(|_| invalid("an admitted envelope has a negative phlo limit"))?;
    let bound_source = match demand.gate_bound(input, &payers) {
        Some(bound) if bound <= limit => NativeBoundSource::Certificate,
        _ => NativeBoundSource::SignedLimit,
    };
    let mut shares = BTreeMap::new();
    for payer in &payers {
        shares.insert(
            wallet_channel_id(payer),
            demand.share(input, &payers, payer, entry.delta),
        );
    }
    Ok(RunPlan {
        deploy_id: input.deploy_id,
        delta: entry.delta,
        bound_source,
        shares,
        lane_bounds: demand.lane_bounds(input, &payers),
        client_lanes: demand.client_lanes(input, &payers),
        owner_room: offered_funded_v6_limits()
            .envelope
            .payload
            .funding
            .sources
            .saturating_sub(payers.len()),
        budgets: budgets.clone(),
        joint: input.joint.clone(),
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunFailure {
    User,
    SignedLimit,
    Certificate,
    FiringExhausted,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WalletUsage {
    pub owner: WalletOwner,
    pub comm_phlo: u64,
    pub byte_phlo: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnerDraw {
    pub owner: WalletOwner,
    pub comm_phlo: u64,
    pub comm_rev: U256,
    pub byte_phlo: u64,
    pub byte_rev: U256,
}

impl OwnerDraw {
    pub fn rev(&self) -> Option<U256> { self.comm_rev.checked_add(self.byte_rev) }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FiringUsage {
    pub firing_id: [u8; 32],
    pub payer: Vec<[u8; 32]>,
    pub bound: u64,
    pub charged: u64,
    pub exhausted: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeEvidence {
    pub recording: Bytes,
    pub operations: Bytes,
    pub bound_source: NativeBoundSource,
}

impl Default for NativeEvidence {
    fn default() -> Self {
        NativeEvidence {
            recording: Bytes::new(),
            operations: Bytes::new(),
            bound_source: NativeBoundSource::SignedLimit,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MeteredRun {
    pub failure: Option<RunFailure>,
    pub comm_phlo: u64,
    pub byte_phlo: u64,
    pub by_wallet: BTreeMap<WalletId, WalletUsage>,
    pub owner_draws: BTreeMap<WalletId, OwnerDraw>,
    pub evidence: NativeEvidence,
    pub firings: Vec<FiringUsage>,
    pub user_log: Vec<Event>,
}

// Added by the ca-canary merge of 2026-11-25 (DR-140 item 3; step 5, part 3b): the native
// configuration of a run, from the deployment's execution contract, in both roles. Its signed
// firing limit fills each seal that declares no limit (F:365, M7 `LimitFromWriterOnly`), so play
// and replay build it with this one constructor and add no fill of their own.
fn run_config(
    policy: &MeterPolicy,
    checked: CheckedPhloControls<'_>,
    schedule: &PhloScheduleBinding<'_>,
    bound_source: NativeBoundSource,
    binding: &Arc<OwnerFundingBinding>,
) -> Result<NativeRuntimeConfig, CasperError> {
    let contract = policy
        .bind_contract(checked, schedule, bound_source)
        .map_err(Rejection::into_error)?;
    // Changed by the ca-canary merge of 2026-11-28 (D.3; review decision F6): `record_room` takes
    // no policy. The second line was `.with_record_room(policy.record_room())`.
    Ok(NativeRuntimeConfig::new(contract, policy.trace_limits())
        .with_record_room(MeterPolicy::record_room())
        .with_owner_funding(Arc::clone(binding)))
}

pub async fn play(
    ops: &mut RuntimeOps,
    envelope: &DeployEnvelope,
    plan: &RunPlan,
    policy: &MeterPolicy,
) -> Result<(MeteredRun, NumberChannelsEndVal), CasperError> {
    let DeployEnvelopeRef::OfferedFunded(signed) = envelope.view() else {
        return Err(invalid("a protocol-6 run needs an offered envelope"));
    };
    let identity: [u8; 32] = envelope
        .identity()
        .as_bytes()
        .try_into()
        .map_err(|_| invalid("an offered envelope identity is not 32 bytes"))?;
    let intent = decode_intent(signed).map_err(Rejection::into_error)?;
    let selected =
        select_schedule(&intent, signed.data.phlo_price()).map_err(Rejection::into_error)?;
    let schedule = bind_schedule(selected).map_err(Rejection::into_error)?;
    let controls = bind_controls(&intent).map_err(Rejection::into_error)?;
    let view = controls_view(&controls).map_err(Rejection::into_error)?;
    let checked = check_controls(policy, signed, &view, &schedule, plan.delta)
        .map_err(Rejection::into_error)?;
    // Changed by the ca-canary merge of 2026-11-25 (DR-140 item 3; DR-139 item 21; step 5,
    // part 3b): the configuration comes from `run_config`, the constructor that replay also uses,
    // so both roles fill the same seal limits (F:365) and admit the same evidence. It was:
    // let limits = policy.trace_limits();
    let base_root = ops.runtime.get_root().await;
    let mut table = OwnerTable::empty(plan.owner_room);
    let (binding, checkpoint, evaluation) = loop {
        let binding = owner_binding(&plan.client_lanes, &plan.budgets, table.clone())?;
        // let contract = policy
        //     .bind_contract(checked, &schedule, plan.bound_source)
        //     .map_err(Rejection::into_error)?;
        // let config = NativeRuntimeConfig::new(contract, limits)
        //     .with_record_room(policy.record_room())
        //     .with_owner_funding(Arc::clone(&binding));
        let config = run_config(policy, checked, &schedule, plan.bound_source, &binding)?;
        let checkpoint = ops.runtime.create_soft_checkpoint().await;
        let evaluated = ops.evaluate_native_envelope(envelope, config).await;
        let mut evaluation = match check_pre_state_funding(&binding).and(evaluated) {
            Ok(evaluation) => evaluation,
            Err(error) => {
                ops.finish_native_fs_scope(false);
                ops.runtime.revert_to_soft_checkpoint(checkpoint).await;
                return Err(error);
            }
        };
        ops.reject_bitmask_clears(&checkpoint, &mut evaluation)
            .await;
        let noted = binding.take_notes();
        let listed = match relist(&plan.budgets, &table, &noted) {
            Ok(listed) => listed,
            Err(error) => {
                ops.finish_native_fs_scope(false);
                ops.runtime.revert_to_soft_checkpoint(checkpoint).await;
                return Err(error);
            }
        };
        let Some(listed) = listed else {
            break (binding, checkpoint, evaluation);
        };
        ops.finish_native_fs_scope(false);
        ops.runtime.revert_to_soft_checkpoint(checkpoint).await;
        ops.runtime.take_event_log().await;
        table = listed;
    };
    let measured = match ops.runtime.get_root().await == base_root {
        true => measure_run(
            &evaluation,
            &binding,
            &schedule,
            checked,
            identity,
            plan,
            policy,
        ),
        false => Err(invalid("a protocol-6 run changed its base root")),
    };
    let mut metered = match measured {
        Ok(metered) => metered,
        Err(error) => {
            ops.finish_native_fs_scope(false);
            ops.runtime.revert_to_soft_checkpoint(checkpoint).await;
            return Err(error);
        }
    };
    let deploy_log = ops.runtime.take_event_log().await;
    metered.user_log.reserve_exact(deploy_log.len());
    metered
        .user_log
        .extend(deploy_log.into_iter().map(event_converter::to_casper_event));
    match metered.failure {
        Some(_) => {
            ops.finish_native_fs_scope(false);
            ops.runtime.revert_to_soft_checkpoint(checkpoint).await;
        }
        None => ops.finish_native_fs_scope(true),
    }
    let number_channels = ops.get_number_channels_data(&evaluation.mergeable).await?;
    Ok((metered, number_channels))
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5, part 3b; DR-140; step 6;
// Points 3 and 4): the measure of a run splits into the journal fold (`fold_journal`), which
// replay runs on the recorded journal before it evaluates, and the measure of the evaluation
// (`metered_run`), which both roles run after the evaluation. The fold also gives the firings and
// whether one of them is exhausted, which is the run's failure. It was:
// fn measure_run(
//     evaluation: &rholang::rust::interpreter::interpreter::EvaluateResult,
//     binding: &OwnerFundingBinding,
//     schedule: &PhloScheduleBinding<'_>,
//     checked: CheckedPhloControls<'_>,
//     identity: [u8; 32],
//     plan: &RunPlan,
//     policy: &MeterPolicy,
// ) -> Result<MeteredRun, CasperError> {
//     if !evaluation.byte_observations.has_complete_measurements() {
//         return Err(invalid(format!(
//             "a protocol-6 run has incomplete byte measurements: errors={:?}",
//             evaluation.errors
//         )));
//     }
//     if evaluation.native_phlo_usage.is_none() {
//         return Err(invalid("a protocol-6 run has no phlo usage"));
//     }
//     let recording = evaluation
//         .native_budget_recording
//         .as_ref()
//         .ok_or_else(|| invalid("a protocol-6 run has no complete budget recording"))?;
//     let operations = evaluation
//         .native_operation_recording
//         .clone()
//         .ok_or_else(|| invalid("a protocol-6 run has no complete operation journal"))?;
//     let contract = policy
//         .bind_contract(checked, schedule, plan.bound_source)
//         .map_err(Rejection::into_error)?;
//     let checked = contract.check_operation_journal_with_owners(
//         identity,
//         recording,
//         operations,
//         offered_funded_v6_replay_limits().journal,
//         Some(binding),
//     );
//     check_pre_state_funding(binding)?;
//     let totals = checked.map_err(invalid)?.owner_totals();
//     let encoded = encode_measured_runtime_recording(evaluation, offered_funded_v6_recording_limits())?;
//     let limits = policy.trace_limits();
//     let rules = NativePhloRules::resolve(schedule.descriptor()).map_err(invalid)?;
//     let measured = rules
//         .measure(
//             &evaluation.byte_observations,
//             offered_funded_v6_limits().deploy_log_events,
//         )
//         .map_err(invalid)?;
//     let keeps = |region: &CostRegion| binding.is_owner_region(region).map(|owner| !owner);
//     let by_wallet = client_usage(
//         &measured,
//         limits.regions,
//         &keeps,
//         schedule.descriptor(),
//         &plan.joint,
//     )?;
//     let overrun = lane_overrun(
//         &measured,
//         limits.regions,
//         &plan.lane_bounds,
//         schedule.descriptor(),
//     )?;
//     let kappa = native_kappa(
//         schedule,
//         &evaluation.byte_observations,
//         limits.regions,
//         Some(binding),
//     );
//     check_pre_state_funding(binding)?;
//     let kappa = kappa.map_err(invalid)?;
//     let bound_denied = recording
//         .attempts
//         .iter()
//         .any(|attempt| !attempt.granted && !attempt.owner_refused);
//     Ok(MeteredRun {
//         failure: run_failure(
//             bound_denied,
//             plan.bound_source,
//             overrun,
//             false,
//             evaluation_failed(evaluation),
//         ),
//         comm_phlo: kappa.comm_phlo,
//         byte_phlo: kappa.byte_phlo,
//         by_wallet,
//         owner_draws: owner_draws(totals.as_ref())?,
//         evidence: NativeEvidence {
//             recording: Bytes::from(encoded.budget),
//             operations: Bytes::from(encoded.journal),
//             bound_source: plan.bound_source,
//         },
//         firings: Vec::new(),
//         user_log: Vec::new(),
//     })
// }

// Added by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5, part 3b): the measured
// parts of an evaluation, which both roles require: complete byte measurements, a phlo usage, the
// budget recording and the operation journal.
fn measured_parts(
    evaluation: &EvaluateResult,
) -> Result<(&NativeBudgetRecording, Arc<[NativeOperationRecord]>), CasperError> {
    if !evaluation.byte_observations.has_complete_measurements() {
        return Err(invalid(format!(
            "a protocol-6 run has incomplete byte measurements: errors={:?}",
            evaluation.errors
        )));
    }
    if evaluation.native_phlo_usage.is_none() {
        return Err(invalid("a protocol-6 run has no phlo usage"));
    }
    let recording = evaluation
        .native_budget_recording
        .as_ref()
        .ok_or_else(|| invalid("a protocol-6 run has no complete budget recording"))?;
    let operations = evaluation
        .native_operation_recording
        .clone()
        .ok_or_else(|| invalid("a protocol-6 run has no complete operation journal"))?;
    Ok((recording, operations))
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5, part 3b; DR-140; step 6;
// Points 3 and 4): what the owner fold of a checked journal gives the measure of a run: the billed
// owner sums, the firings in attempt order, and whether one of them is exhausted.
struct FoldedJournal {
    totals: Option<OwnerTotals>,
    firings: Vec<FiringUsage>,
    firing_exhausted: bool,
}

impl FoldedJournal {
    fn of(journal: &CheckedNativeOperationJournal) -> Self {
        FoldedJournal {
            totals: journal.owner_totals(),
            firings: fold_firings(journal),
            firing_exhausted: journal.any_exhausted(),
        }
    }
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5, part 3b): the journal
// check of a run with its owner binding. A fault of the binding's pre-state reads comes before the
// journal's own error (S3-U).
fn fold_journal(
    contract: NativePhloExecutionContract<'_>,
    identity: [u8; 32],
    recording: &NativeBudgetRecording,
    operations: Arc<[NativeOperationRecord]>,
    binding: &OwnerFundingBinding,
) -> Result<CheckedNativeOperationJournal, CasperError> {
    let checked = contract.check_operation_journal_with_owners(
        identity,
        recording,
        operations,
        offered_funded_v6_replay_limits().journal,
        Some(binding),
    );
    check_pre_state_funding(binding)?;
    checked.map_err(invalid)
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5, part 3b): the measure of
// a played run: the fold of its own journal, then the measure of its evaluation.
fn measure_run(
    evaluation: &EvaluateResult,
    binding: &OwnerFundingBinding,
    schedule: &PhloScheduleBinding<'_>,
    checked: CheckedPhloControls<'_>,
    identity: [u8; 32],
    plan: &RunPlan,
    policy: &MeterPolicy,
) -> Result<MeteredRun, CasperError> {
    let (recording, operations) = measured_parts(evaluation)?;
    let contract = policy
        .bind_contract(checked, schedule, plan.bound_source)
        .map_err(Rejection::into_error)?;
    let journal = fold_journal(contract, identity, recording, operations, binding)?;
    metered_run(
        evaluation,
        recording,
        binding,
        schedule,
        plan,
        policy,
        FoldedJournal::of(&journal),
    )
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5, part 3b; DR-140; step 6;
// Points 3 and 4): the measure of an evaluated run in either role, from its byte observations,
// its recording and the fold of its journal. An exhausted firing is the run's failure, and the
// firings are the fold's.
fn metered_run(
    evaluation: &EvaluateResult,
    recording: &NativeBudgetRecording,
    binding: &OwnerFundingBinding,
    schedule: &PhloScheduleBinding<'_>,
    plan: &RunPlan,
    policy: &MeterPolicy,
    folded: FoldedJournal,
) -> Result<MeteredRun, CasperError> {
    let encoded =
        encode_measured_runtime_recording(evaluation, offered_funded_v6_recording_limits())?;
    let limits = policy.trace_limits();
    let rules = NativePhloRules::resolve(schedule.descriptor()).map_err(invalid)?;
    let measured = rules
        .measure(
            &evaluation.byte_observations,
            offered_funded_v6_limits().deploy_log_events,
        )
        .map_err(invalid)?;
    let keeps = |region: &CostRegion| binding.is_owner_region(region).map(|owner| !owner);
    let by_wallet = client_usage(
        &measured,
        limits.regions,
        &keeps,
        schedule.descriptor(),
        &plan.joint,
    )?;
    let overrun = lane_overrun(
        &measured,
        limits.regions,
        &plan.lane_bounds,
        schedule.descriptor(),
    )?;
    let kappa = native_kappa(
        schedule,
        &evaluation.byte_observations,
        limits.regions,
        Some(binding),
    );
    check_pre_state_funding(binding)?;
    let kappa = kappa.map_err(invalid)?;
    // Moved by the ca-canary merge of 2026-11-28 (D.1; k3-3-decisions.md item 4, decision 7) from
    // direct_wallet_funding/execution/producer.rs (:1021-1030) and replay.rs (:522-531), which
    // retire: the exact identity of decision 7. The native usage of the run is its client part plus
    // its owner part. Play and replay both run it.
    // Changed by the ca-canary merge of 2026-11-28 (D.1; window step 5, fix F20): the identity holds
    // for a run whose firings all keep their bounds. An exhausted firing charges its bound and drops
    // its operations (firing.rs `finish`), so its run is the failure `FiringExhausted` in play and
    // replay (`run_failure`), as before the move, and the identity does not apply to it. The
    // retired producer and replay had no firings, and the K3 model of the identity has no firing
    // exhaustion (CommRowAttribution.tla `MeteredIdentity`). It was:
    // check_metered_usage(
    //     evaluation.byte_observations.has_complete_measurements(),
    //     evaluation.native_phlo_usage,
    //     kappa
    //         .total()
    //         .and_then(|client| {
    //             client.checked_add(folded.totals.as_ref().map_or(0, |totals| totals.usage))
    //         })
    //         .ok_or_else(|| invalid("native owner usage overflows"))?,
    // )?;
    match folded.firing_exhausted {
        true => {}
        false => check_metered_usage(
            evaluation.byte_observations.has_complete_measurements(),
            evaluation.native_phlo_usage,
            kappa
                .total()
                .and_then(|client| {
                    // Changed by the ca-canary merge of 2026-12-01 (R-21; arbitration of
                    // 2026-11-30, section 3, R21-1): the owner term is the priced owner usage,
                    // each leaf counted, which `native_kappa` takes out of κ; a share at price 0
                    // stays in κ. It was:
                    // client.checked_add(folded.totals.as_ref().map_or(0, |totals| totals.usage))
                    client.checked_add(
                        folded
                            .totals
                            .as_ref()
                            .map_or(0, |totals| totals.priced_usage),
                    )
                })
                .ok_or_else(|| invalid("native owner usage overflows"))?,
        )?,
    }
    let bound_denied = recording
        .attempts
        .iter()
        .any(|attempt| !attempt.granted && !attempt.owner_refused);
    Ok(MeteredRun {
        failure: run_failure(
            bound_denied,
            plan.bound_source,
            overrun,
            folded.firing_exhausted,
            evaluation_failed(evaluation),
        ),
        comm_phlo: kappa.comm_phlo,
        byte_phlo: kappa.byte_phlo,
        by_wallet,
        owner_draws: owner_draws(folded.totals.as_ref())?,
        evidence: NativeEvidence {
            recording: Bytes::from(encoded.budget),
            operations: Bytes::from(encoded.journal),
            bound_source: plan.bound_source,
        },
        firings: folded.firings,
        user_log: Vec::new(),
    })
}

// Moved by the ca-canary merge of 2026-11-28 (D.1; k3-3-decisions.md item 4, decision 7) from
// direct_wallet_funding/execution/settlement.rs (`check_metered_usage`, :391-402), which retires: a
// run settles only with complete observations and a native usage equal to the derived usage.
fn check_metered_usage(
    complete: bool,
    observed: Option<u64>,
    derived: u64,
) -> Result<(), CasperError> {
    if !complete || observed != Some(derived) {
        return Err(invalid(
            "native settlement requires complete observations and exact metered usage",
        ));
    }
    Ok(())
}

// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; Point 4, part 3b): the firings of a
// checked journal, the granted COMM attempts with a plan in attempt order, field for field.
fn fold_firings(journal: &CheckedNativeOperationJournal) -> Vec<FiringUsage> {
    let listed = journal.firings();
    let mut firings = Vec::with_capacity(listed.len());
    firings.extend(listed.iter().map(|firing| FiringUsage {
        firing_id: firing.firing_id,
        payer: firing.payer.clone(),
        bound: firing.bound,
        charged: firing.charged,
        exhausted: firing.exhausted,
    }));
    firings
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 24; step 5, part 3b; recording
// format 9.1 (d)): a replayed run and its native replay environment, whose cells and changes the
// executor reads after the run, as it reads the runtime of a played run.
pub struct ReplayedRun {
    pub metered: MeteredRun,
    pub number_channels: NumberChannelsEndVal,
    pub environment: NativeReplayEnvironment,
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 items 23, 24 and 25; step 5, part 3b;
// revision 2 F10, option G, and section 4): the replay of an admitted run in the native replay
// environment. It replaces the stub that waited for the environment (option A).
// 1. The controls, the schedule and the bound source are play's.
// 2. The binding holds the recorded owner table with no store read (option G item 3). It keeps
//    S3-U's pre-state source (R3-2) and a read log (item 4).
// 3. The journal check folds the recorded journal with that binding, so the fold's sites log and
//    collect in it, and binds the recorded user log as the trace.
// 4. The configuration comes from `run_config`, as in play. The environment keeps the noop
//    services: replay delivers the recorded replies and calls no service (DR-114).
// 5. `open` holds the run's reservations and opens its journal in the environment's cells, and
//    the run is evaluated from a checkpoint after them.
// 6. After the drain, a fault of the binding's pre-state reads comes first, as in play. The run
//    is measured as play measures it, each entry that replay read is verified at R (check 17),
//    and the end check holds (check 10), for every run, failed or not. The record's entries
//    compare the evidence. The measured stored-byte phlo and failure equal the recorded run's.
// 7. A failed run gives its writes back, as play reverts them.
pub async fn replay<F>(
    ops: &mut RuntimeOps,
    manager: &RuntimeManager,
    pre_root: &StateHash,
    recorded: &ProcessedEnvelope,
    block_data: BlockData,
    plan: &RunPlan,
    policy: &MeterPolicy,
    // Added by the ca-canary merge of 2026-11-28 (D.1, scope D; d1-reporting-design.md section 4,
    // step 4): the reporting logger of a block report. Validation passes `None`.
    logger: Option<RhoSpaceLogger>,
    open: F,
) -> Result<ReplayedRun, CasperError>
where
    F: FnOnce(&dyn CellStore) -> Result<(), CasperError>,
{
    let envelope = &recorded.envelope;
    let DeployEnvelopeRef::OfferedFunded(signed) = envelope.view() else {
        return Err(invalid("a protocol-6 run needs an offered envelope"));
    };
    let identity: [u8; 32] = envelope
        .identity()
        .as_bytes()
        .try_into()
        .map_err(|_| invalid("an offered envelope identity is not 32 bytes"))?;
    let intent = decode_intent(signed).map_err(Rejection::into_error)?;
    let selected =
        select_schedule(&intent, signed.data.phlo_price()).map_err(Rejection::into_error)?;
    let schedule = bind_schedule(selected).map_err(Rejection::into_error)?;
    let controls = bind_controls(&intent).map_err(Rejection::into_error)?;
    let view = controls_view(&controls).map_err(Rejection::into_error)?;
    let checked = check_controls(policy, signed, &view, &schedule, plan.delta)
        .map_err(Rejection::into_error)?;
    if recorded.evidence.bound_source != plan.bound_source {
        return Err(invalid(
            "the recorded bound source differs from the replayed plan",
        ));
    }
    let (recording, operations) = decode_native_evidence(&recorded.evidence, identity)?;
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5, part 3c; C1 read
    // switch): the table is built by `v6_recorded_owner_table`, the one builder of a recorded
    // table. It was:
    // let table = recorded_owner_table(&recording.owner_table, &v6_purse_of, plan.owner_room)
    //     .map_err(invalid)?;
    let table = v6_recorded_owner_table(&recording, plan.owner_room)?;
    let binding = Arc::new(
        OwnerFundingBinding::with_pre_state_funding(
            plan.client_lanes.clone(),
            v6_purse_of,
            table,
            pre_state_source(plan.budgets.purses()),
        )
        .with_replay_log(),
    );
    let limits = policy.replay_limits();
    let user_events = native_user_event_count(&operations, limits.trace.events)?;
    if user_events != recorded.deploy_log.len() {
        return Err(invalid(
            "the recorded user log differs from the events of its journal",
        ));
    }
    let contract = policy
        .bind_contract(checked, &schedule, plan.bound_source)
        .map_err(Rejection::into_error)?;
    let journal = fold_journal(contract, identity, &recording, operations, &binding)?;
    let folded = FoldedJournal::of(&journal);
    let trace = journal
        .bind_trace(replay_events(&recorded.deploy_log), limits.trace)
        .map_err(invalid)?;
    let budget = RuntimeBudget::new(Cost::unsafe_max());
    budget.set_deploy_id_funded(identity, funding_sig(signed))?;
    budget.reset_for_native_execution(run_config(
        policy,
        checked,
        &schedule,
        plan.bound_source,
        &binding,
    )?)?;
    let history: RhoHistoryRepository = Arc::new(
        manager
            .history_repo
            .reset(&Blake2b256Hash::from_bytes_prost(pre_root))
            .map_err(|error| {
                CasperError::InterpreterError(InterpreterError::RSpaceError(
                    RSpaceError::HistoryError(error),
                ))
            })?,
    );
    let parsed = InterpreterImpl::parse_source(
        &envelope.body().term,
        normalizer_env_from_envelope(envelope).map_err(invalid)?,
    )?;
    let mut definitions = vec![rev_wallet_definition()];
    ops.begin_native_fs_scope(&identity);
    let replayed: Result<ReplayedRun, CasperError> = async {
        let mut environment = create_native_replay_env_with_logger(
            trace,
            Arc::clone(&history),
            Arc::new(Box::new(Matcher)),
            Arc::new(tokio::sync::RwLock::new(HashMap::new())),
            Arc::clone(&manager.mergeable_tags),
            &mut definitions,
            budget,
            ExternalServices::noop(),
            // Changed by the ca-canary merge of 2026-11-28 (D.1, scope D): the logger of a block
            // report. It was `None,`.
            logger,
            ops.runtime.fs_handles.clone(),
        )
        .await?;
        *environment.block_data.write().await = block_data;
        environment.set_invalid_blocks(HashMap::new()).await;
        *environment.deploy_data.write().await = SystemProcessDeployData::from_envelope(envelope);
        open(environment.cells()?.as_ref())?;
        let checkpoint = environment.checkpoint().await?;
        let evaluated = environment
            .evaluate(parsed, Tools::user_envelope_rng(envelope))
            .await
            .map_err(CasperError::from);
        let mut evaluation = check_pre_state_funding(&binding).and(evaluated)?;
        RuntimeOps::reject_replayed_bitmask_clears(&history, &environment, &mut evaluation).await?;
        let (measured_recording, _) = measured_parts(&evaluation)?;
        let metered = metered_run(
            &evaluation,
            measured_recording,
            &binding,
            &schedule,
            plan,
            policy,
            folded,
        )?;
        let log = binding
            .replay_log()
            .ok_or_else(|| invalid("a replay binding has no read log"))?;
        plan.budgets
            .verify_reads(&log.take_reads(), binding.table())?;
        owner_end_check(&log.take_consulted(), binding.table())?;
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 16; step 5, part 3b; S5):
        // a recorded run whose stored-byte phlo or failure differs from its replay fails replay,
        // as dev's replay rejects a recorded cost or status that differs (gated_executor_spec
        // `a_failed_run_pays_its_commitment_and_a_run_never_spends_more`).
        // Added by the ca-canary merge of 2026-12-01 (DR-139 item 15, amended). The flag cannot
        // tell a user error from a left-out operation; the ledger marks the latter, and
        // `completed_evidence` fails inside `evaluate` (Differs).
        match (
            metered.byte_phlo == recorded.byte_phlo,
            metered.failure.is_some() == recorded.is_failed,
        ) {
            (true, true) => {}
            (false, _) => {
                return Err(invalid(
                    "the recorded stored-byte phlo of the run differs from its replay",
                ))
            }
            (true, false) => {
                return Err(invalid(
                    "the recorded failure of the run differs from its replay",
                ))
            }
        }
        if metered.failure.is_some() {
            environment.restore(checkpoint).await?;
        }
        let number_channels = replay_number_channels(&environment, &evaluation.mergeable).await?;
        Ok(ReplayedRun {
            metered,
            number_channels,
            environment,
        })
    }
    .await;
    match &replayed {
        Ok(run) if run.metered.failure.is_none() => ops.finish_native_fs_scope(true),
        Ok(_) | Err(_) => ops.finish_native_fs_scope(false),
    }
    replayed
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5, part 3b): the recorded
// budget recording and operation journal of a run, decoded under the recording limits of play.
// Both must name the run's envelope.
fn decode_native_evidence(
    evidence: &NativeEvidence,
    identity: [u8; 32],
) -> Result<(NativeBudgetRecording, Arc<[NativeOperationRecord]>), CasperError> {
    let limits = offered_funded_v6_recording_limits();
    let mut recording =
        decode_native_budget_recording(&evidence.recording, limits).map_err(invalid)?;
    if recording.session != identity {
        return Err(invalid("a recorded budget names another envelope"));
    }
    let operations = decode_native_operation_journal(&evidence.operations, &mut recording, limits)
        .map_err(invalid)?;
    if operations
        .iter()
        .any(|row| row.occurrence.session != identity)
    {
        return Err(invalid("a recorded journal row names another envelope"));
    }
    Ok((recording, operations))
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5, part 3b): the recorded
// user log as the events of the replay trace. The journal bounds their count, and `bind_trace`
// checks their sizes.
fn replay_events(log: &[Event]) -> Arc<[RspaceEvent]> {
    let mut events = Vec::with_capacity(log.len());
    events.extend(log.iter().map(event_converter::to_rspace_event));
    events.into()
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5, part 3b): the number
// channels of a replayed run, read from its environment as play reads them from its runtime
// (`RuntimeOps::get_number_channels_data`).
async fn replay_number_channels(
    environment: &NativeReplayEnvironment,
    channels: &HashMap<Par, MergeType>,
) -> Result<NumberChannelsEndVal, CasperError> {
    let mut numbers = NumberChannelsEndVal::new();
    for (channel, merge_type) in channels {
        let values = environment
            .get_data(channel)
            .await
            .map_err(InterpreterError::from)?;
        match (values.as_slice(), merge_type) {
            ([], _) => {}
            ([single], _) => {
                if let (Some((number, _)), Some(value_merge_type)) = (
                    RholangMergingLogic::try_get_number_with_rnd(&single.a),
                    RholangMergingLogic::number_merge_type(&single.a, *merge_type),
                ) {
                    numbers.insert(
                        stable_hash_provider::hash(channel),
                        (number, value_merge_type),
                    );
                }
            }
            (_, MergeType::IntegerAdd) => {
                return Err(invalid(format!(
                    "number channel {} holds {} values; IntegerAdd single-value invariant violated",
                    hex::encode(stable_hash_provider::hash(channel).bytes()),
                    values.len(),
                )));
            }
            (_, MergeType::BitmaskOr) => {
                let mut bits = Vec::with_capacity(values.len());
                bits.extend(
                    values
                        .iter()
                        .filter(|datum| datum.a.pars.len() == 1)
                        .filter_map(|datum| RhoNumber::unapply(&datum.a.pars[0])),
                );
                if let Some(number) = RuntimeOps::fold_bitmask_or(&bits) {
                    numbers.insert(
                        stable_hash_provider::hash(channel),
                        (BigInt::from(number), MergeType::BitmaskOr),
                    );
                }
            }
        }
    }
    Ok(numbers)
}

fn evaluation_failed(evaluation: &rholang::rust::interpreter::interpreter::EvaluateResult) -> bool {
    !evaluation.errors.is_empty() || evaluation.economic_failures != Default::default()
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5, part 3b; option G item 6;
// review3 R3-6 (c)): the owner of a drawn purse comes from the fold's smallest signature of its
// custody (`OwnerTotals.signatures`), not from the table's entry. It was:
// fn owner_draws(totals: Option<&OwnerTotals>) -> Result<BTreeMap<WalletId, OwnerDraw>, CasperError> {
//     let mut draws = BTreeMap::new();
//     let Some(totals) = totals else {
//         return Ok(draws);
//     };
//     for (custody, purse) in &totals.per_purse {
//         let entry = totals
//             .table
//             .get(custody)
//             .ok_or_else(|| invalid("an owner draw names a purse that its table does not list"))?;
//         draws.insert(custody.to_vec(), OwnerDraw {
//             owner: purse_owner(custody, &entry.signature)?,
//             comm_phlo: purse.comm_phlo,
//             comm_rev: purse.comm_rev,
//             byte_phlo: purse.byte_phlo,
//             byte_rev: purse.byte_rev,
//         });
//     }
//     Ok(draws)
// }
fn owner_draws(totals: Option<&OwnerTotals>) -> Result<BTreeMap<WalletId, OwnerDraw>, CasperError> {
    let mut draws = BTreeMap::new();
    let Some(totals) = totals else {
        return Ok(draws);
    };
    for (custody, purse) in &totals.per_purse {
        let signature = match (totals.table.get(custody), totals.signatures.get(custody)) {
            (Some(_), Some(signature)) => signature,
            (None, _) => {
                return Err(invalid(
                    "an owner draw names a purse that its table does not list",
                ))
            }
            (Some(_), None) => {
                return Err(invalid(
                    "an owner draw names a purse whose signature the fold did not keep",
                ))
            }
        };
        draws.insert(custody.to_vec(), OwnerDraw {
            owner: purse_owner(custody, signature)?,
            comm_phlo: purse.comm_phlo,
            comm_rev: purse.comm_rev,
            byte_phlo: purse.byte_phlo,
            byte_rev: purse.byte_rev,
        });
    }
    Ok(draws)
}

fn class_weight(schedule: &PhloScheduleV1<'_>, class: usize) -> Result<u64, CasperError> {
    schedule
        .classes
        .get(class)
        .map(|class| class.weight)
        .ok_or_else(|| invalid("the schedule has no class for a measured quantity"))
}

pub fn client_usage(
    measured: &NativePhloMeasurements<'_>,
    limits: NativePhloRegionLimits,
    keeps: &dyn Fn(&CostRegion) -> Result<bool, AuthorityError>,
    schedule: &PhloScheduleV1<'_>,
    joint: &[WalletOwner],
) -> Result<BTreeMap<WalletId, WalletUsage>, CasperError> {
    let regions = measured
        .region_demands_filtered(limits, Some(keeps))
        .map_err(invalid)?;
    let mut usage: BTreeMap<WalletId, WalletUsage> = BTreeMap::new();
    for occurrence in regions.occurrences() {
        let measurement = occurrence.measurement();
        let Some(owner) = occurrence.region().signature.as_ref().and_then(lane_owner) else {
            continue;
        };
        let amount =
            class_weight(schedule, measurement.class())?.saturating_mul(measurement.quantity());
        let compute = measurement.dimension() == NativePhloDimension::Compute;
        for payer in paying_owners(&owner, std::slice::from_ref(&owner), joint) {
            let row = usage
                .entry(wallet_channel_id(&payer))
                .or_insert_with(|| WalletUsage {
                    owner: payer.clone(),
                    comm_phlo: 0,
                    byte_phlo: 0,
                });
            match compute {
                true => row.comm_phlo = row.comm_phlo.saturating_add(amount),
                false => row.byte_phlo = row.byte_phlo.saturating_add(amount),
            }
        }
    }
    Ok(usage)
}

pub fn lane_overrun(
    measured: &NativePhloMeasurements<'_>,
    limits: NativePhloRegionLimits,
    lane_bounds: &BTreeMap<[u8; 32], u64>,
    schedule: &PhloScheduleV1<'_>,
) -> Result<bool, CasperError> {
    if lane_bounds.is_empty() {
        return Ok(false);
    }
    let regions = measured.region_demands(limits).map_err(invalid)?;
    let mut used: BTreeMap<[u8; 32], u64> = BTreeMap::new();
    for occurrence in regions.occurrences() {
        let Some(signature) = occurrence.region().signature.as_ref() else {
            continue;
        };
        let lane = cost_signature_to_sig(signature)
            .map_err(invalid)?
            .lane_hash();
        if !lane_bounds.contains_key(&lane) {
            continue;
        }
        let measurement = occurrence.measurement();
        let amount =
            class_weight(schedule, measurement.class())?.saturating_mul(measurement.quantity());
        let total = used.entry(lane).or_insert(0);
        *total = total.saturating_add(amount);
    }
    Ok(used
        .iter()
        .any(|(lane, total)| lane_bounds.get(lane).is_some_and(|bound| total > bound)))
}

pub fn run_failure(
    bound_denied: bool,
    bound_source: NativeBoundSource,
    lane_overrun: bool,
    firing_exhausted: bool,
    evaluation_failed: bool,
) -> Option<RunFailure> {
    match (
        bound_denied,
        bound_source,
        lane_overrun,
        firing_exhausted,
        evaluation_failed,
    ) {
        (true, NativeBoundSource::Certificate, ..) | (_, _, true, _, _) => {
            Some(RunFailure::Certificate)
        }
        (_, _, _, true, _) => Some(RunFailure::FiringExhausted),
        (true, NativeBoundSource::SignedLimit, ..) => Some(RunFailure::SignedLimit),
        (_, _, _, _, true) => Some(RunFailure::User),
        _ => None,
    }
}

pub fn outcome(
    admitted: bool,
    failure: Option<RunFailure>,
    overdrawn: bool,
    merged: bool,
) -> EnvelopeOutcome {
    match (admitted, failure, overdrawn, merged) {
        (false, ..) => EnvelopeOutcome::NotRun,
        (true, Some(RunFailure::Certificate), ..) => EnvelopeOutcome::CertificateOverrun,
        (true, Some(RunFailure::FiringExhausted), ..) => EnvelopeOutcome::FiringExhausted,
        (true, Some(RunFailure::SignedLimit), ..) => EnvelopeOutcome::Exhausted,
        (true, Some(RunFailure::User), ..) => EnvelopeOutcome::UserFailure,
        (true, None, true, _) => EnvelopeOutcome::Overdrawn,
        (true, None, false, true) => EnvelopeOutcome::Completed,
        (true, None, false, false) => EnvelopeOutcome::Conflicted,
    }
}

pub struct CloseBudgets {
    room: BTreeMap<[u8; 32], U256>,
    purses: Arc<BlockPurses>,
    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, part 3a): the block's
    // close order in play or its recorded turns in replay. The handle marks the close (R3-7 (b)),
    // so the close's REV natives take the step driver.
    close_order: Option<CloseHandle>,
    // Added by the ca-canary merge of 2026-11-25 (DR-139 items 15 and 20; step 5, part 3c; O-11,
    // C2-2 option α, C2-8): the one binding of the close. It checks each owner charge of the close
    // alone against the owner's close hold and draws nothing, and its fault slot holds a failed
    // read of a hold.
    binding: Arc<OwnerFundingBinding>,
}

impl CloseBudgets {
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, part 3a): the budgets
    // start with no close handle. It was:
    //     CloseBudgets { room, purses }
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 15 and 20; step 5, part 3c;
    // O-11, C2-2 option α, C2-8): the budgets build the close's one binding, whose budget source
    // reads the same holds. It was:
    // pub fn new(room: BTreeMap<[u8; 32], U256>, purses: Arc<BlockPurses>) -> Self {
    //     CloseBudgets {
    //         room,
    //         purses,
    //         close_order: None,
    //     }
    // }
    pub fn new(room: BTreeMap<[u8; 32], U256>, purses: Arc<BlockPurses>) -> Self {
        let source = Arc::new(CloseHoldSource {
            room: room.clone(),
            purses: Arc::clone(&purses),
        });
        let binding = close_binding(&purses, source);
        CloseBudgets {
            room,
            purses,
            close_order: None,
            binding,
        }
    }

    pub fn room(&self) -> &BTreeMap<[u8; 32], U256> { &self.room }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 items 15 and 20; step 5, part 3c; C2-8):
    // the one binding of the close, which `CloseMeter::config` gives to the close's evaluation.
    pub fn binding(&self) -> &Arc<OwnerFundingBinding> { &self.binding }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, part 3a): the budgets of
    // the close with the block's close handle.
    pub fn with_close_order(mut self, close_order: CloseHandle) -> Self {
        self.close_order = Some(close_order);
        self
    }
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 items 15 and 20; step 5, part 3c; decision
// R-11): the close hold of `owner`: its close room when the room lists it, otherwise its free
// balance at the block's pre-state.
fn close_hold(
    room: &BTreeMap<[u8; 32], U256>,
    purses: &BlockPurses,
    custody: &[u8; 32],
    owner: &WalletOwner,
) -> Result<RevAmount, CasperError> {
    match room.get(custody) {
        Some(room) => Ok(*room),
        None => purses.free(owner),
    }
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 20; step 5, part 3c; O-11, C2-2
// option α, request R-11): the close budget of an owner purse that a close charge consults is the
// close hold of its owner. The close's binding reads it once per custody and draws nothing within
// the close (F:448, D119), so the budget is constant over the close.
struct CloseHoldSource {
    room: BTreeMap<[u8; 32], U256>,
    purses: Arc<BlockPurses>,
}

impl CloseOwnerBudgets for CloseHoldSource {
    fn close_budget(&self, purse: &OwnerPurse) -> Result<U256, PreStateFundingError> {
        purse_owner(&purse.custody, &purse.signature)
            .and_then(|owner| close_hold(&self.room, &self.purses, &purse.custody, &owner))
            .map_err(|error| PreStateFundingError(Arc::new(error)))
    }
}

impl CloseHolds for CloseBudgets {
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 15; step 5, part 3c; C2-8): a
    // failed read of a hold is a fault of the close's binding, with the placeholder 0, and not a
    // reply. The check after the close makes it an error in play and a fault in replay. It was:
    // fn hold(&self, owner: &WalletOwner) -> Result<RevAmount, RevStackError> {
    //     let custody = custody_of(owner)
    //         .ok_or_else(|| RevStackError::InvalidOwner("a wallet id is not 32 bytes".into()))?;
    //     match self.room.get(&custody) {
    //         Some(room) => Ok(*room),
    //         None => self
    //             .purses
    //             .free(owner)
    //             .map_err(|error| RevStackError::Store(error.to_string())),
    //     }
    // }
    fn hold(&self, owner: &WalletOwner) -> Result<RevAmount, RevStackError> {
        let custody = custody_of(owner)
            .ok_or_else(|| RevStackError::InvalidOwner("a wallet id is not 32 bytes".into()))?;
        match close_hold(&self.room, &self.purses, &custody, owner) {
            Ok(hold) => Ok(hold),
            Err(error) => {
                self.binding
                    .note_pre_state_funding_fault(PreStateFundingError(Arc::new(error)));
                Ok(RevAmount::ZERO)
            }
        }
    }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, part 3a): the system
    // processes read the handle through the close holds of the run's budget (lanes/CO
    // api-ready.md, "What casper must do", item 1).
    fn close_order(&self) -> Option<CloseHandle> { self.close_order.clone() }
}

#[derive(Clone)]
pub struct CloseMeter {
    policy: Arc<MeterPolicy>,
    holds: Arc<CloseBudgets>,
    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5, part 3c; request R-10):
    // the firings that finished in the close, in the order of tag 22, which the executor reads
    // after the close.
    firings: Arc<std::sync::OnceLock<Vec<FiringUsage>>>,
}

impl CloseMeter {
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5, part 3c; request
    // R-10): the meter starts with no firings. It was:
    //     CloseMeter { policy, holds }
    pub fn new(policy: Arc<MeterPolicy>, holds: Arc<CloseBudgets>) -> Self {
        CloseMeter {
            policy,
            holds,
            firings: Arc::default(),
        }
    }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5, part 3c; request R-10):
    // keeps the firings that finished in the close's evaluation, also when the close fails, as a
    // sorted multiset: the firings in the order of their encoding. Each payer list keeps the order
    // of its plan, the vault and then the atoms of a compound purse set.
    pub fn keep_firings(&self, mut firings: Vec<FiringUsage>) -> Result<(), CasperError> {
        crate::rust::v6::block_record::sort_close_firings(&mut firings);
        self.firings.set(firings).map_err(|_| {
            CasperError::RuntimeError("the firings of one close are kept twice".to_string())
        })
    }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5, part 3c; request R-10):
    // the firings of the close in the order of tag 22, none when the close kept none.
    pub fn firings(&self) -> Vec<FiringUsage> { self.firings.get().cloned().unwrap_or_default() }

    pub fn holds(&self) -> &CloseBudgets { &self.holds }

    pub fn config(&self) -> Result<(NativeRuntimeConfig, Arc<OwnerFundingBinding>), CasperError> {
        let holds: Arc<dyn CloseHolds> = self.holds.clone();
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 15 and 20; step 5, part 3c;
        // C2-8): the binding is the one that the close's budgets keep, so a failed read of a hold
        // is in the slot that the check after the close reads. It was:
        // let binding = close_binding(&self.holds.purses);
        let binding = Arc::clone(self.holds.binding());
        let config = close_config(&self.policy, holds, Arc::clone(&binding))?;
        Ok((config, binding))
    }

    pub fn phlo(&self, observation: CloseObservation) -> Result<u64, CasperError> {
        close_phlo(&self.policy, observation)
    }
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 20; step 5, part 3c; O-11, C2-2
// option α, request R-11): the close's binding checks each owner charge alone against the close
// budget of its owner from `budgets` and draws nothing: the close is recorded, not charged. It
// was:
// pub fn close_binding(purses: &Arc<BlockPurses>) -> Arc<OwnerFundingBinding> {
//     Arc::new(OwnerFundingBinding::with_pre_state_funding(
//         BTreeSet::new(),
//         v6_purse_of,
//         OwnerTable::empty(0),
//         pre_state_source(purses),
//     ))
// }
pub fn close_binding(
    purses: &Arc<BlockPurses>,
    budgets: Arc<dyn CloseOwnerBudgets>,
) -> Arc<OwnerFundingBinding> {
    Arc::new(
        OwnerFundingBinding::with_pre_state_funding(
            BTreeSet::new(),
            v6_purse_of,
            OwnerTable::empty(0),
            pre_state_source(purses),
        )
        .with_close_budgets(budgets),
    )
}

pub fn close_config(
    policy: &MeterPolicy,
    close_holds: Arc<dyn CloseHolds>,
    binding: Arc<OwnerFundingBinding>,
) -> Result<NativeRuntimeConfig, CasperError> {
    let descriptor = policy.schedule()?;
    let schedule =
        PhloScheduleBinding::new(&descriptor, PhloGenesisPolicy::LIMITS).map_err(invalid)?;
    NativeRuntimeConfig::owner_only(&schedule, policy.trace_limits(), binding, close_holds)
        .map_err(invalid)
}

pub fn close_phlo(policy: &MeterPolicy, observation: CloseObservation) -> Result<u64, CasperError> {
    let descriptor = policy.schedule()?;
    let rules = NativePhloRules::resolve(&descriptor).map_err(invalid)?;
    let quantities = [
        (NativePhloDimension::Compute, observation.comms),
        (
            NativePhloDimension::Introduction,
            observation.introduction_bytes,
        ),
        (NativePhloDimension::Transfer, observation.transfer_bytes),
        (NativePhloDimension::Trace, observation.trace_bytes),
    ];
    let mut phlo = 0u64;
    for (dimension, quantity) in quantities {
        let weight = class_weight(&descriptor, rules.class_for(dimension).map_err(invalid)?)?;
        phlo = phlo.saturating_add(weight.saturating_mul(quantity));
    }
    Ok(phlo)
}

#[cfg(test)]
mod tests {
    // Added by the ca-canary merge of 2026-11-28 (D.1; k3-3-decisions.md item 4, decision 7): the
    // strategies of the moved identity proptest.
    use proptest::prelude::*;

    use super::*;

    // Moved by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.2; review
    // decision F6) from direct_wallet_funding/execution.rs
    // (`native_record_room_fits_every_record_copy`, :1152-1165), which retires. DR-114: the record
    // room fits every copy of the records in each carrier (Rocq
    // `RecordedExternalReplay.charge_covers_record`). The test checks the one record-room function.
    #[test]
    fn record_room_fits_every_record_copy() {
        let protocol = offered_funded_v6_limits();
        let replay = offered_funded_v6_replay_limits();
        let room = usize::try_from(MeterPolicy::record_room()).expect("the room fits a usize");
        assert!(room > 0);
        assert!(3 * room <= replay.trace.telemetry_bytes);
        assert!(3 * room <= protocol.deploy_log_bytes);
        assert!(2 * room <= protocol.evidence.total_bytes);
    }

    // Moved by the ca-canary merge of 2026-11-28 (D.1; k3-3-decisions.md item 4, decision 7) from
    // direct_wallet_funding/execution/settlement.rs
    // (`metered_settlement_guard_refines_complete_exact_observation`, :1038-1050), which retires.
    proptest! {
        #[test]
        fn metered_settlement_guard_refines_complete_exact_observation(
            complete in any::<bool>(), present in any::<bool>(),
            used in any::<u64>(), other in any::<u64>(), keep in any::<bool>(),
        ) {
            let derived = if keep { used } else { other };
            prop_assert_eq!(
                check_metered_usage(complete, present.then_some(used), derived).is_ok(),
                complete && present && used == derived,
            );
        }
    }

    fn owner(n: u8) -> WalletOwner { WalletOwner::Unforgeable(vec![n; 32]) }

    fn ground_owner(n: u8) -> (CostSignature, WalletOwner) {
        let mut public_key = vec![n; 65];
        public_key[0] = 4;
        let signature = CostSignature {
            value: Some(CostSignatureValue::Ground(
                rholang::rust::interpreter::accounting::principal_ground_v61(&public_key),
            )),
        };
        let owner = signature_owner(&signature).expect("a ground signature names a wallet");
        (signature, owner)
    }

    fn compound(elements: Vec<CostSignature>) -> CostSignature {
        CostSignature {
            value: Some(CostSignatureValue::Compound(
                models::rhoapi::CostSignatureCompound { elements },
            )),
        }
    }

    fn demand(bound: Option<u64>, lanes: Vec<(WalletOwner, u64)>) -> LaneDemand {
        let keys = (0..lanes.len()).map(|i| [i as u8 + 1; 32]).collect();
        LaneDemand {
            bound,
            lanes,
            keys,
            funding_lane: [0; 32],
            foreign: false,
            seal_lanes: Vec::new(),
        }
    }

    fn gate_input(deployer: WalletOwner, joint: Vec<WalletOwner>) -> GateInput {
        GateInput {
            deploy_id: DeployIdV6::try_from([9u8; 32].as_slice()).expect("a 32-byte deploy id"),
            deployer: deployer.clone(),
            named: Vec::new(),
            signers: vec![deployer],
            cosignatures_valid: true,
            joint,
            sealed: Vec::new(),
            bare_stack: false,
            phlo_limit: 1_000,
            phlo_price: U256::from_u64(1),
            prior: None,
            demand: EnvelopeDemand::Unparsed,
            // Added by the ca-canary merge of 2026-11-25 (DR-139 item 28; step 7): the sources are
            // the paying wallets and the caps cover every need.
            intent: crate::rust::v6::gate::FundingIntent::Exact,
        }
    }

    #[test]
    fn a_complete_estimate_commits_the_smaller_of_its_bound_and_the_limit() {
        let a = owner(1);
        let input = gate_input(a.clone(), Vec::new());
        let payers = input.paying_wallets();
        let small = demand(Some(40), vec![(a.clone(), 40)]);
        assert_eq!(small.delta(&input, &payers), Some(40));
        let large = demand(Some(5_000), vec![(a.clone(), 5_000)]);
        assert_eq!(large.delta(&input, &payers), Some(1_000));
        let incomplete = demand(None, vec![(a, 40)]);
        assert_eq!(incomplete.delta(&input, &payers), Some(1_000));
    }

    #[test]
    fn a_lane_without_a_paying_owner_makes_the_estimate_incomplete_at_the_gate() {
        let a = owner(1);
        let input = gate_input(a.clone(), Vec::new());
        let payers = input.paying_wallets();
        let foreign = demand(Some(40), vec![(a.clone(), 30), (owner(2), 10)]);
        assert_eq!(foreign.gate_bound(&input, &payers), None);
        assert_eq!(foreign.share(&input, &payers, &a, 1_000), 1_000);
        assert!(foreign.lane_bounds(&input, &payers).is_empty());
    }

    #[test]
    fn each_component_of_an_unfunded_compound_lane_shares_its_layer_demand() {
        let (a, b) = (owner(1), owner(2));
        let pair = WalletOwner::compound(vec![a.clone(), b.clone()]).expect("a compound");
        let input = gate_input(pair.clone(), Vec::new());
        let payers = input.paying_wallets();
        assert_eq!(payers.len(), 2);
        let lanes = demand(Some(70), vec![(pair.clone(), 20), (a.clone(), 30)]);
        assert_eq!(lanes.share(&input, &payers, &a, 70), 50);
        assert_eq!(lanes.share(&input, &payers, &b, 70), 20);
        let funded = gate_input(pair.clone(), vec![pair.clone()]);
        let joint_payers = funded.paying_wallets();
        assert_eq!(joint_payers, vec![pair.clone()]);
        let joint = demand(Some(20), vec![(pair.clone(), 20)]);
        assert_eq!(joint.share(&funded, &joint_payers, &pair, 20), 20);
    }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 22; step 5, decision O-9 option a):
    // a seal lane is a client lane only when its owner pays, and the seal lanes change neither
    // the commitment nor the shares.
    #[test]
    fn the_client_lanes_hold_the_seal_lanes_of_the_payers_only() {
        let (a, b, c) = (owner(1), owner(2), owner(3));
        let input = gate_input(a.clone(), Vec::new());
        let payers = input.paying_wallets();
        let estimated = demand(Some(40), vec![(a.clone(), 40)]);
        let sealed = LaneDemand {
            seal_lanes: vec![(a.clone(), [11; 32]), (c.clone(), [13; 32])],
            ..estimated.clone()
        };
        let mut expected = estimated.client_lanes(&input, &payers);
        expected.insert([11; 32]);
        assert_eq!(sealed.client_lanes(&input, &payers), expected);
        assert_eq!(
            sealed.gate_bound(&input, &payers),
            estimated.gate_bound(&input, &payers)
        );
        assert_eq!(
            sealed.delta(&input, &payers),
            estimated.delta(&input, &payers)
        );
        assert_eq!(
            sealed.share(&input, &payers, &a, 40),
            estimated.share(&input, &payers, &a, 40)
        );
        assert_eq!(
            sealed.lane_bounds(&input, &payers),
            estimated.lane_bounds(&input, &payers)
        );
        let pair = WalletOwner::compound(vec![a.clone(), b.clone()]).expect("a compound");
        let unpaid = WalletOwner::compound(vec![a.clone(), c.clone()]).expect("a compound");
        let both = gate_input(pair.clone(), Vec::new());
        let both_payers = both.paying_wallets();
        let compounds = LaneDemand {
            seal_lanes: vec![(pair.clone(), [21; 32]), (unpaid, [23; 32])],
            ..demand(None, Vec::new())
        };
        let lanes = compounds.client_lanes(&both, &both_payers);
        assert!(lanes.contains(&[21; 32]));
        assert!(!lanes.contains(&[23; 32]));
        let unsealed = demand(None, Vec::new()).client_lanes(&input, &payers);
        assert_eq!(unsealed.len(), 1);
    }

    #[test]
    fn the_run_failure_follows_the_order_of_the_design() {
        use NativeBoundSource::{Certificate, SignedLimit};
        assert_eq!(
            run_failure(true, Certificate, false, true, true),
            Some(RunFailure::Certificate)
        );
        assert_eq!(
            run_failure(false, SignedLimit, true, true, true),
            Some(RunFailure::Certificate)
        );
        assert_eq!(
            run_failure(true, SignedLimit, false, true, true),
            Some(RunFailure::FiringExhausted)
        );
        assert_eq!(
            run_failure(true, SignedLimit, false, false, true),
            Some(RunFailure::SignedLimit)
        );
        assert_eq!(
            run_failure(false, Certificate, false, false, true),
            Some(RunFailure::User)
        );
        assert_eq!(run_failure(false, Certificate, false, false, false), None);
    }

    #[test]
    fn an_error_inside_the_evaluation_is_a_user_failure() {
        use rholang::rust::interpreter::accounting::economic_failure::EvaluationFailureSummary;
        use rholang::rust::interpreter::accounting::phlo_execution::PhloFailure;
        use rholang::rust::interpreter::errors::InterpreterError;
        use rholang::rust::interpreter::interpreter::EvaluateResult;
        assert!(!evaluation_failed(&EvaluateResult::default()));
        let errored = EvaluateResult {
            errors: vec![InterpreterError::ReduceError(
                "cost-accounting: a join must sign either every receive clause or none".to_string(),
            )],
            ..EvaluateResult::default()
        };
        let mut evaluations = Vec::with_capacity(3);
        evaluations.push(errored);
        for class in [PhloFailure::Unclassified, PhloFailure::Platform] {
            evaluations.push(EvaluateResult {
                economic_failures: EvaluationFailureSummary::single(class),
                ..EvaluateResult::default()
            });
        }
        for evaluation in &evaluations {
            assert!(evaluation_failed(evaluation));
            for source in [
                NativeBoundSource::Certificate,
                NativeBoundSource::SignedLimit,
            ] {
                let failure =
                    run_failure(false, source, false, false, evaluation_failed(evaluation));
                assert_eq!(failure, Some(RunFailure::User));
                assert_eq!(
                    outcome(true, failure, false, true),
                    EnvelopeOutcome::UserFailure
                );
            }
        }
    }

    #[test]
    fn the_outcome_follows_the_order_of_the_design() {
        assert_eq!(
            outcome(false, Some(RunFailure::User), true, true),
            EnvelopeOutcome::NotRun
        );
        assert_eq!(
            outcome(true, Some(RunFailure::Certificate), true, true),
            EnvelopeOutcome::CertificateOverrun
        );
        assert_eq!(
            outcome(true, Some(RunFailure::FiringExhausted), true, true),
            EnvelopeOutcome::FiringExhausted
        );
        assert_eq!(
            outcome(true, Some(RunFailure::SignedLimit), true, true),
            EnvelopeOutcome::Exhausted
        );
        assert_eq!(
            outcome(true, Some(RunFailure::User), true, true),
            EnvelopeOutcome::UserFailure
        );
        assert_eq!(outcome(true, None, true, true), EnvelopeOutcome::Overdrawn);
        assert_eq!(outcome(true, None, false, true), EnvelopeOutcome::Completed);
        assert_eq!(
            outcome(true, None, false, false),
            EnvelopeOutcome::Conflicted
        );
    }

    #[test]
    fn the_locator_gives_a_single_purse_and_a_compound_vault_with_its_atoms() {
        let (a_sig, a) = ground_owner(1);
        let (b_sig, b) = ground_owner(2);
        match v6_purse_of(&a_sig) {
            Some(OwnerPurseSet::Single(purse)) => {
                assert_eq!(purse.custody.to_vec(), wallet_channel_id(&a));
                assert_eq!(purse.signature, a_sig);
            }
            other => panic!("a single purse was expected, got {other:?}"),
        }
        let pair_sig = compound(vec![a_sig.clone(), b_sig.clone(), a_sig.clone()]);
        let vault =
            WalletOwner::compound(vec![a.clone(), b.clone(), a.clone()]).expect("a compound");
        match v6_purse_of(&pair_sig) {
            Some(OwnerPurseSet::Compound {
                vault: purse,
                atoms,
            }) => {
                assert_eq!(purse.custody.to_vec(), wallet_channel_id(&vault));
                assert_eq!(atoms.len(), 3);
                assert_eq!(atoms[0].custody.to_vec(), wallet_channel_id(&a));
                assert_eq!(atoms[1].custody.to_vec(), wallet_channel_id(&b));
                assert_eq!(atoms[2].signature, a_sig);
            }
            other => panic!("a compound purse was expected, got {other:?}"),
        }
        let unit = CostSignature {
            value: Some(CostSignatureValue::Unit(true)),
        };
        assert_eq!(v6_purse_of(&unit), None);
        assert_eq!(v6_purse_of(&compound(vec![a_sig.clone(), unit])), None);
        assert_eq!(
            v6_purse_of(&compound(vec![a_sig, compound(Vec::new())])),
            None
        );
    }

    struct EmptyWallets;

    impl crate::rust::v6::gate::WalletReader for EmptyWallets {
        fn balance(&self, _owner: &WalletOwner) -> Result<RevAmount, CasperError> {
            Ok(RevAmount::ZERO)
        }
    }

    #[test]
    fn the_close_binding_has_no_client_lane() {
        let purses = Arc::new(BlockPurses::new(
            Box::new(EmptyWallets),
            crate::rust::v6::gate::CommitmentTable::default(),
        ));
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 20; step 5, part 3c;
        // O-11, C2-2 option α): the close's binding is the one that its budgets build. It was:
        // let binding = close_binding(&purses);
        let budgets = CloseBudgets::new(BTreeMap::new(), purses);
        let binding = Arc::clone(budgets.binding());
        let (signature, _) = ground_owner(3);
        assert_eq!(binding.is_client_signature(&signature), Ok(false));
        let owner_region = CostRegion {
            signature: Some(signature),
            ..Default::default()
        };
        assert_eq!(binding.is_owner_region(&owner_region), Ok(true));
        let unit_region = CostRegion {
            signature: Some(CostSignature {
                value: Some(CostSignatureValue::Unit(true)),
            }),
            ..Default::default()
        };
        assert_eq!(binding.is_owner_region(&unit_region), Ok(false));
        assert!(binding.table().is_empty());
        assert!(!binding.table().has_room());
    }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 20; step 5, part 3c; O-11 with
    // C2-2 option α; s5c-part3b-decisions.md, R-11): the wallets of the close budget test, with a
    // balance for each listed owner and a wallet whose read fails.
    struct ListedWallets {
        balances: Vec<(WalletOwner, RevAmount)>,
        unreadable: WalletOwner,
    }

    impl crate::rust::v6::gate::WalletReader for ListedWallets {
        fn balance(&self, owner: &WalletOwner) -> Result<RevAmount, CasperError> {
            match self.balances.iter().find(|(listed, _)| listed == owner) {
                Some((_, balance)) => Ok(*balance),
                None if *owner == self.unreadable => Err(CasperError::RuntimeError(
                    "the wallet's cell does not read".to_string(),
                )),
                None => Ok(RevAmount::ZERO),
            }
        }
    }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 20; step 5, part 3c; O-11 with
    // C2-2 option α; s5c-part3b-decisions.md, R-11): the closePre budget that the close's binding
    // reads for an owner, against which model 6.5 `CloseVerdictOrderFree` checks each close charge
    // alone, is the owner's close hold: its close room when the room lists it, and otherwise its
    // free balance at the block's pre-state. A failed read is an error of the source, and the hold
    // puts it in the fault slot of the close's binding.
    #[test]
    fn the_close_budget_of_an_owner_is_its_close_hold() {
        let single = |signature: &CostSignature| match v6_purse_of(signature) {
            Some(OwnerPurseSet::Single(purse)) => purse,
            other => panic!("a single purse was expected, got {other:?}"),
        };
        let (listed_signature, listed) = ground_owner(4);
        let (free_signature, free) = ground_owner(5);
        let (unreadable_signature, unreadable) = ground_owner(6);
        let purses = Arc::new(BlockPurses::new(
            Box::new(ListedWallets {
                balances: vec![
                    (listed.clone(), RevAmount::from_u64(700)),
                    (free.clone(), RevAmount::from_u64(300)),
                ],
                unreadable: unreadable.clone(),
            }),
            crate::rust::v6::gate::CommitmentTable::default(),
        ));
        let listed_purse = single(&listed_signature);
        let room = BTreeMap::from([(listed_purse.custody, U256::from_u64(40))]);
        let budgets = CloseBudgets::new(room.clone(), Arc::clone(&purses));
        let source = CloseHoldSource { room, purses };
        for (owner, purse, budget) in [
            (&listed, listed_purse, 40),
            (&free, single(&free_signature), 300),
        ] {
            assert_eq!(
                source.close_budget(&purse).expect("a readable hold"),
                U256::from_u64(budget),
                "the close budget of {owner:?}"
            );
            assert_eq!(
                budgets.hold(owner),
                Ok(U256::from_u64(budget)),
                "the close hold of {owner:?} is its close budget"
            );
        }
        assert!(
            source.close_budget(&single(&unreadable_signature)).is_err(),
            "a failed read is an error of the source"
        );
        check_pre_state_funding(budgets.binding()).expect("no read has failed in the holds");
        assert_eq!(budgets.hold(&unreadable), Ok(RevAmount::ZERO));
        assert!(
            check_pre_state_funding(budgets.binding()).is_err(),
            "the failed read of a hold is in the fault slot of the close's binding"
        );
    }
}
