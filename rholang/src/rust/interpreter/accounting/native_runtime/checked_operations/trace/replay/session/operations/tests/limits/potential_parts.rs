// Added by the ca-canary merge of 2026-11-28 (coordinator 12:45 UTC, item 1; step 5; S5a, round 3
// arbitration F1, F2): the potential parts of an attempt (its regions, its encoded authority bytes,
// and the purse bindings and binding bytes of its client regions) under the measured limits of
// production (production_limits.rs:152-159). Play refuses the event that would cross a limit, the
// run is a user failure, and replay accepts the refusal. A run just under a limit completes. The
// region demand and the purse location of casper then pass on every record that play makes.
use std::collections::BTreeMap;

use models::rhoapi::{CostAuthority, CostRegion};
use prost::Message;

use super::*;
use crate::rust::interpreter::accounting::authority::{cost_region, sig_to_cost_signature};
use crate::rust::interpreter::accounting::byte_receipts::ByteObservationSnapshot;
use crate::rust::interpreter::accounting::economic_failure::{
    classify_errors, EvaluationFailureSummary,
};
use crate::rust::interpreter::accounting::native_phlo_rules::{
    NativePhloPurseError, NativePhloPurseLimits, NativePhloRegionError, NativePhloRules,
};
use crate::rust::interpreter::accounting::native_runtime::tests::native_schedule;
use crate::rust::interpreter::accounting::phlo_execution::PhloFailure;
use crate::rust::interpreter::accounting::Sig;
use crate::rust::interpreter::errors::InterpreterError;

const PRODUCTION_REGIONS: NativePhloRegionLimits = NativePhloRegionLimits {
    regions: 4_096,
    encoded_authority_bytes: 262_144,
};

fn seal(index: u32, keyed: bool) -> Sig {
    match keyed {
        true => {
            let mut key = Vec::with_capacity(65);
            key.extend(index.to_le_bytes().iter().copied().cycle().take(65));
            Sig::Ground(key)
        }
        false => Sig::Unit,
    }
}

fn regions(first: u32, count: u32, keyed: bool) -> CostAuthority {
    let mut regions: Vec<CostRegion> =
        Vec::with_capacity(usize::try_from(count).expect("a small count"));
    regions.extend((first..first + count).map(|index| {
        let signature = sig_to_cost_signature(&seal(index, keyed)).expect("a canonical seal");
        cost_region(&signature, b"potential parts", index).expect("a region")
    }));
    regions.sort_by(|left, right| left.instance_id.cmp(&right.instance_id));
    CostAuthority { regions }
}

fn send_with(channel: &str, value: u8, cost_authority: CostAuthority) -> Op {
    let mut data = datum(value, 1);
    data.cost_authority = Some(cost_authority);
    Op::Send {
        channel: name(channel),
        data,
    }
}

fn receive_with(channel: &str, cost_authority: CostAuthority) -> Op {
    match receive(&[channel]) {
        Op::Receive {
            channels,
            patterns,
            mut continuation,
        } => {
            continuation.cost_authority = Some(cost_authority);
            Op::Receive {
                channels,
                patterns,
                continuation,
            }
        }
        send @ Op::Send { .. } => send,
    }
}

/// A send of the regions 0..count on "a", then a receive on "a" of the next `count` regions: two
/// introductions with disjoint regions, then their COMM, which holds the regions of both.
fn crossing_ops(count: u32, keyed: bool) -> Vec<Op> {
    vec![
        send_with("a", 1, regions(0, count, keyed)),
        receive_with("a", regions(count, count, keyed)),
    ]
}

/// The configuration with the measured region limits of production. Its default evidence limits
/// take the region limits (`default_evidence_limits`), as casper's meter does today.
fn production() -> NativeRuntimeConfig {
    let mut settings = config(PHLO, WEIGHTS);
    settings.limits.regions = PRODUCTION_REGIONS;
    settings
}

/// `production` with no evidence limit, so that every event is admitted, as before S5a counted
/// the potential parts. Each observation still meets the region limits on its own.
fn unlimited() -> NativeRuntimeConfig { production().with_evidence_limits(EvidenceUse::UNBOUNDED) }

fn granted_rows(recording: &NativeBudgetRecording) -> ByteObservationSnapshot {
    let mut rows = Vec::with_capacity(recording.attempts.len());
    rows.extend(
        recording
            .attempts
            .iter()
            .filter(|attempt| attempt.granted)
            .map(|attempt| Arc::clone(&attempt.observation)),
    );
    ByteObservationSnapshot {
        rows,
        metered_context: true,
        history_lost: false,
    }
}

/// The region demand of casper (`region_demands`) on the granted rows of a record, under the
/// region limits `limits`.
fn region_demand(
    recording: &NativeBudgetRecording,
    limits: NativePhloRegionLimits,
) -> Result<(), NativePhloRegionError> {
    let schedule = native_schedule(WEIGHTS, 0);
    let rules = NativePhloRules::resolve(&schedule).expect("the schedule resolves");
    let snapshot = granted_rows(recording);
    let measured = rules
        .measure(&snapshot, usize::MAX)
        .expect("the granted rows measure");
    measured.region_demands(limits).map(|_| ())
}

/// The purse location of casper (`locate_purses`) on the granted rows of a record, under `limits`.
fn purse_demand(
    recording: &NativeBudgetRecording,
    limits: NativePhloPurseLimits,
) -> Result<(), NativePhloPurseError> {
    let schedule = native_schedule(WEIGHTS, 0);
    let rules = NativePhloRules::resolve(&schedule).expect("the schedule resolves");
    let snapshot = granted_rows(recording);
    let measured = rules
        .measure(&snapshot, usize::MAX)
        .expect("the granted rows measure");
    let demands = measured
        .region_demands(PRODUCTION_REGIONS)
        .expect("the regions fit");
    demands.locate_purses(limits).map(|_| ())
}

/// The sums of the region demand over the granted rows of a record: the regions and the encoded
/// authority bytes.
fn demand_sums(recording: &NativeBudgetRecording) -> (usize, usize) {
    recording
        .attempts
        .iter()
        .filter(|attempt| attempt.granted)
        .fold((0, 0), |(regions, bytes), attempt| {
            (
                regions + attempt.observation.authority.regions.len(),
                bytes + attempt.observation.authority.encoded_len(),
            )
        })
}

/// The binding bytes of the distinct regions of the granted rows of a record.
fn binding_bytes(recording: &NativeBudgetRecording) -> usize {
    let mut signatures = BTreeMap::new();
    for attempt in recording.attempts.iter().filter(|attempt| attempt.granted) {
        for region in &attempt.observation.authority.regions {
            signatures
                .entry(region.instance_id.clone())
                .or_insert_with(|| region.signature.clone().expect("a sealed region"));
        }
    }
    signatures.values().fold(0, |total, signature| {
        total + NativePhloPurseLimits::binding_bytes(signature).expect("a supported seal")
    })
}

async fn sums_at(count: u32, keyed: bool) -> (usize, usize) {
    let played = play(&crossing_ops(count, keyed), &[0, 1], unlimited()).await;
    assert_eq!(values(&played.outcomes), [Ok(false), Ok(true)]);
    demand_sums(&played.recording)
}

/// The largest region count n whose run keeps `pick` of its sums within `limit`: the sums are
/// affine in n, so the line through n = 1 and n = 2 gives n, which is checked at n and n + 1.
async fn largest_fitting(keyed: bool, limit: usize, pick: fn((usize, usize)) -> usize) -> u32 {
    let one = pick(sums_at(1, keyed).await);
    let two = pick(sums_at(2, keyed).await);
    let step = two
        .checked_sub(one)
        .filter(|step| *step > 0)
        .expect("the sums grow with the regions");
    let fixed = one.checked_sub(step).expect("the sums are affine");
    let count = u32::try_from((limit - fixed) / step).expect("a small count");
    assert!(pick(sums_at(count, keyed).await) <= limit);
    assert!(pick(sums_at(count + 1, keyed).await) > limit);
    count
}

/// Play refuses the COMM of `ops` under `settings`, the run is a user failure, the region demand
/// of casper under the region limits of `settings` passes on the record, and replay reproduces the
/// run and accepts the refusal.
async fn refused_at_the_comm(ops: &[Op], settings: impl Fn() -> NativeRuntimeConfig) {
    let played = play(ops, &[0, 1], settings()).await;
    assert_eq!(
        played.recording.limit,
        Some(RefusedEvent::Attempt {
            row: 1,
            stage: NativeAttemptStage::Comm,
        })
    );
    assert_eq!(values(&played.outcomes), [Ok(false), refused()]);
    let refusal = played.outcomes[1]
        .1
        .clone()
        .expect_err("the COMM is refused");
    assert_eq!(
        classify_errors(&[InterpreterError::from(refusal)]).expect("classification allocates"),
        EvaluationFailureSummary::single(PhloFailure::User)
    );
    assert_eq!(
        region_demand(&played.recording, settings().limits.regions),
        Ok(())
    );
    let (session, budget) = bind_played(&played, settings());
    let replayed = replay_in_order(&session, &budget, ops, &[0, 1]).await;
    assert_eq!(replayed, played.outcomes);
    session
        .check_complete()
        .await
        .expect("replay accepts the refused COMM");
}

/// `ops` complete under `settings`, the region demand of casper passes on the record, and replay
/// reproduces the run.
async fn completes(ops: &[Op], settings: impl Fn() -> NativeRuntimeConfig) {
    let played = play(ops, &[0, 1], settings()).await;
    assert_eq!(played.recording.limit, None);
    assert_eq!(values(&played.outcomes), [Ok(false), Ok(true)]);
    assert_eq!(
        region_demand(&played.recording, settings().limits.regions),
        Ok(())
    );
    let (session, budget) = bind_played(&played, settings());
    let replayed = replay_in_order(&session, &budget, ops, &[0, 1]).await;
    assert_eq!(replayed, played.outcomes);
    session
        .check_complete()
        .await
        .expect("the run just under the limit replays");
}

/// Coordinator 12:45 UTC, item 1 (lane K 6.1 `HonestLimitAccepted`; R1D proposal 10.3, JP-4):
/// granted rows whose encoded authority bytes cross 262,144 are refused at the crossing COMM. Without
/// the admission of the potential parts, the same run completes and the region demand of casper
/// fails with `AuthorityByteLimit`, which fails the block. With it, the run is a user failure,
/// replay accepts the refusal, and the region demand passes. A run just under the limit completes.
#[tokio::test]
async fn authority_bytes_crossing_the_measured_limit_are_refused_at_the_comm() {
    let fitting = largest_fitting(
        true,
        PRODUCTION_REGIONS.encoded_authority_bytes,
        |(_, bytes)| bytes,
    )
    .await;
    let crossing = crossing_ops(fitting + 1, true);
    let before = play(&crossing, &[0, 1], unlimited()).await;
    let (regions, bytes) = demand_sums(&before.recording);
    assert!(regions <= PRODUCTION_REGIONS.regions);
    assert!(bytes > PRODUCTION_REGIONS.encoded_authority_bytes);
    assert_eq!(
        region_demand(&before.recording, PRODUCTION_REGIONS),
        Err(NativePhloRegionError::AuthorityByteLimit)
    );
    refused_at_the_comm(&crossing, production).await;
    completes(&crossing_ops(fitting, true), production).await;
}

/// Coordinator 12:45 UTC, item 1 (lane K 6.1 `HonestLimitAccepted`): granted rows whose regions
/// cross the region limit are refused at the crossing COMM. Without the admission, the region
/// demand of casper fails with `RegionLimit`. With it, the run is a user failure, replay accepts the
/// refusal, and the region demand passes. A run just under the limit completes. Under the limits
/// of production the byte limit binds first: a region that the runtime makes always writes its
/// 32-byte price, so 4,096 regions encode to more than 262,144 bytes. The test therefore runs
/// under the region limits of the shared test configuration (1,000 regions, 10,000,000 bytes),
/// where the region count binds first.
#[tokio::test]
async fn regions_crossing_the_measured_limit_are_refused_at_the_comm() {
    let one_region = regions(0, 1, false).regions[0].encoded_len();
    assert!(
        (one_region + 2) * PRODUCTION_REGIONS.regions > PRODUCTION_REGIONS.encoded_authority_bytes
    );
    let shared = || config(PHLO, WEIGHTS);
    let limits = shared().limits.regions;
    let fitting = largest_fitting(false, limits.regions, |(regions, _)| regions).await;
    let crossing = crossing_ops(fitting + 1, false);
    let before = play(&crossing, &[0, 1], unlimited()).await;
    let (regions, bytes) = demand_sums(&before.recording);
    assert!(regions > limits.regions);
    assert!(bytes <= limits.encoded_authority_bytes);
    assert_eq!(
        region_demand(&before.recording, limits),
        Err(NativePhloRegionError::RegionLimit)
    );
    refused_at_the_comm(&crossing, shared).await;
    completes(&crossing_ops(fitting, false), shared).await;
}

/// Coordinator 12:45 UTC, item 1: the purse bindings and their binding bytes count against the
/// purse limits that casper sets with `with_evidence_limits` (production_limits.rs:156-159). The
/// receive binds the second half of the regions at its introduction, and its COMM binds none, so
/// a limit one below the run's total refuses that introduction, and replay accepts the refusal.
/// The purse location of casper fails at the same totals, and a limit equal to the total
/// completes.
#[tokio::test]
async fn purse_bindings_and_binding_bytes_crossing_their_limits_are_refused() {
    let count = 8;
    let ops = crossing_ops(count, true);
    let before = play(&ops, &[0, 1], unlimited()).await;
    let bindings = 2 * usize::try_from(count).expect("a small count");
    let bytes = binding_bytes(&before.recording);
    let at = |bindings: usize, bytes: usize| NativePhloPurseLimits {
        bindings,
        encoded_binding_bytes: bytes,
    };
    assert_eq!(purse_demand(&before.recording, at(bindings, bytes)), Ok(()));
    assert_eq!(
        purse_demand(&before.recording, at(bindings - 1, bytes)),
        Err(NativePhloPurseError::BindingLimit)
    );
    assert_eq!(
        purse_demand(&before.recording, at(bindings, bytes - 1)),
        Err(NativePhloPurseError::BindingByteLimit)
    );
    let widen = |value: usize| u64::try_from(value).expect("a small value");
    let limited_to = |purse_bindings: usize, purse_bytes: usize| {
        move || {
            production().with_evidence_limits(EvidenceUse {
                regions: widen(PRODUCTION_REGIONS.regions),
                authority_bytes: widen(PRODUCTION_REGIONS.encoded_authority_bytes),
                purse_bindings: widen(purse_bindings),
                purse_bytes: widen(purse_bytes),
                ..EvidenceUse::UNBOUNDED
            })
        }
    };
    completes(&ops, limited_to(bindings, bytes)).await;
    for settings in [
        limited_to(bindings - 1, bytes),
        limited_to(bindings, bytes - 1),
    ] {
        let played = play(&ops, &[0, 1], settings()).await;
        assert_eq!(
            played.recording.limit,
            Some(RefusedEvent::Attempt {
                row: 1,
                stage: NativeAttemptStage::ConsumeIntroduction,
            })
        );
        assert_eq!(values(&played.outcomes), [Ok(false), refused()]);
        assert_eq!(
            purse_demand(&played.recording, at(bindings - 1, bytes - 1)),
            Ok(())
        );
        let (session, budget) = bind_played(&played, settings());
        let replayed = replay_in_order(&session, &budget, &ops, &[0, 1]).await;
        assert_eq!(replayed, played.outcomes);
        session
            .check_complete()
            .await
            .expect("replay accepts the refused introduction");
    }
}
