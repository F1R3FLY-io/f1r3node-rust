//! Added by the ca-canary merge of 2026-11-28 (coordinator follow-up of 19:47 UTC, item 3a; lane
//! K3 handback task 4, K3-1 "Tests"): the controls of the potential parts of lane K's model 6.1
//! (NativeAttemptReplay, `SpecPot`) that no test bound. Each test binds one control or invariant:
//!
//! - `a_denied_attempt_binds_no_bytes_toward_a_later_limit` binds the control `PotentialOnDenial`
//!   (configuration NativeAttemptReplayPotentialOnDenialUnsafe), which refutes
//!   `HonestLimitAccepted`. Play adds the potential parts of a granted attempt only
//!   (recording.rs, the match on the decision after the push).
//! - `replay_judges_a_refusal_with_the_bindings_in_record_order` binds the control
//!   `BindingsOutOfOrder` (configuration NativeAttemptReplayBindingsOutOfOrderUnsafe), which
//!   refutes `HonestLimitAccepted`. Replay sums the potential parts of the grants in record order
//!   (evidence.rs `recorded_use`).
//! - `a_forged_limit_on_an_attempt_that_the_bound_prefix_lets_fit_is_rejected` binds the invariant
//!   `ForgedLimitRejected` with potential parts. In the model, only `BindingsOutOfOrder` refutes it
//!   (lane K3, single-target check).
//!
//! The fixtures follow `potential_parts.rs` (the tests of the regions, the authority bytes, and the
//! purse bindings and binding bytes) and `tests/evidence.rs`
//! (`potential_parts_bind_each_client_region_once`). Each fixture limits the binding bytes of the
//! purses only. Without owner funding, every region is a client region.
//!
//! The model gives a region two seal lengths. The code has the same case: the identity of a region
//! hashes the identity encoding of its seal, which clears `locally_free` (authority.rs
//! `signature_identity_encoding`, R-6). A seal kept with `locally_free` bytes therefore opens the
//! same region as the seal without them, but its binding bytes are larger. Only the first grant
//! that binds a region counts its binding bytes, so the order of two such grants changes the sum.
//!
//! Defect copies, under lanes/S6 (the copies are not part of the change):
//! - recording.rs, `(false, _) => self.add_evidence(&tested)`: a denial also adds its potential
//!   parts. The first test fails, and the other two pass.
//! - evidence.rs `recorded_use`, the potential parts of the grants summed in reverse record
//!   order. The second and third tests fail, and the first passes.

use models::rhoapi::cost_signature::Value;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::{CostAuthority, CostRegion, GPrivate, GUnforgeable};

use super::*;
use crate::rust::interpreter::accounting::authority::cost_region;
use crate::rust::interpreter::accounting::native_phlo_rules::NativePhloPurseLimits;

/// The entropy of the regions of these tests.
const ENTROPY: &[u8] = b"potential part controls";

/// The `locally_free` bytes of the long seal of a region.
const LONG_FREE: usize = 8;

/// The payload of the send that the phlo limit denies.
const DENIED_PAYLOAD: usize = 4_096;

/// A seal that names the unforgeable name of `id`, kept with `free` bytes of `locally_free`.
fn named_seal(id: u8, free: usize) -> CostSignature {
    CostSignature {
        value: Some(Value::Name(Par {
            unforgeables: vec![GUnforgeable {
                unf_instance: Some(UnfInstance::GPrivateBody(GPrivate { id: vec![id; 32] })),
            }],
            locally_free: vec![0xff; free],
            ..Default::default()
        })),
    }
}

/// The region that the seal `named_seal(id, free)` opens at `discriminator`.
fn region(id: u8, free: usize, discriminator: u32) -> CostRegion {
    cost_region(&named_seal(id, free), ENTROPY, discriminator).expect("a canonical seal")
}

/// The binding bytes of the seal of `region` (`locate_purses`).
fn binding_bytes(region: &CostRegion) -> u64 {
    let signature = region.signature.as_ref().expect("a sealed region");
    let bytes = NativePhloPurseLimits::binding_bytes(signature).expect("a supported seal");
    u64::try_from(bytes).expect("a small size")
}

/// A send of `value` on `channel` with `payload` bytes of text, whose datum carries `region` only.
fn sealed_send(channel: &str, value: u8, payload: usize, region: CostRegion) -> Op {
    let mut data = datum(value, 1);
    if payload > 0 {
        data.pars.push(models::rust::utils::new_gstring_par(
            "p".repeat(payload),
            Vec::new(),
            false,
        ));
    }
    data.cost_authority = Some(CostAuthority {
        regions: vec![region],
    });
    Op::Send {
        channel: name(channel),
        data,
    }
}

/// The configuration with the phlo limit `phlo`, and the evidence limit `binding_bytes` on the
/// binding bytes of the purses only.
fn binding_bytes_limited(phlo: u64, binding_bytes: u64) -> NativeRuntimeConfig {
    config(phlo, WEIGHTS).with_evidence_limits(EvidenceUse {
        purse_bytes: binding_bytes,
        ..EvidenceUse::UNBOUNDED
    })
}

/// The phlo that `op` uses when it runs alone with no limit.
async fn phlo_of(op: &Op) -> u64 {
    let played = play(
        std::slice::from_ref(op),
        &[0],
        limited(EvidenceUse::UNBOUNDED),
    )
    .await;
    assert_eq!(values(&played.outcomes), [Ok(false)]);
    played.recording.used
}

/// `bind_played` with the phlo limit `phlo`, which the journal check needs for a record with a
/// denial.
fn bind_at_phlo(
    played: &Played,
    phlo: u64,
    settings: NativeRuntimeConfig,
) -> (Arc<Session>, RuntimeBudget) {
    let trace = with_contract(phlo, WEIGHTS, |contract| {
        contract
            .check_operation_journal(
                played.recording.session,
                &played.recording,
                Arc::clone(&played.rows),
                journal_limits(),
            )
            .expect("the journal checks")
    })
    .bind_trace(played.log.clone().into(), trace_limits())
    .expect("the trace binds");
    let budget = RuntimeBudget::new(Cost::unsafe_max());
    budget
        .reset_for_native_execution(settings)
        .expect("native execution starts");
    let session = trace
        .into_runtime_session_with_logger(
            Arc::clone(&played.history),
            Arc::new(Box::new(Matcher)),
            Vec::<(Vec<Par>, Install<BindPattern, TaggedContinuation>)>::new(),
            budget.clone(),
            None,
        )
        .expect("check 2 accepts the record");
    (Arc::new(session), budget)
}

/// The regions of the order tests: one region with a long seal and a short seal, and another
/// region with a short seal.
struct OrderRegions {
    long: CostRegion,
    short: CostRegion,
    other: CostRegion,
}

fn order_regions() -> OrderRegions {
    let regions = OrderRegions {
        long: region(7, LONG_FREE, 0),
        short: region(7, 0, 0),
        other: region(8, 0, 1),
    };
    assert_eq!(regions.long.instance_id, regions.short.instance_id);
    assert_ne!(regions.long.instance_id, regions.other.instance_id);
    assert!(binding_bytes(&regions.long) > binding_bytes(&regions.short));
    regions
}

/// Control `PotentialOnDenial` (lane K 6.1, `SpecPot`; invariant `HonestLimitAccepted`): the phlo
/// limit denies the first send, whose region fits the binding-byte limit by itself. The second
/// send, with another region of the same binding bytes, is granted, because the denial added no
/// potential parts. The sum of both would cross the limit. The record names no limit, its sum
/// counts the granted region only, and replay accepts it. Under the defect, play refuses the
/// second send.
#[tokio::test]
async fn a_denied_attempt_binds_no_bytes_toward_a_later_limit() {
    let denied = region(1, 0, 0);
    let granted = region(2, 0, 1);
    let limit = binding_bytes(&denied).max(binding_bytes(&granted));
    assert!(binding_bytes(&denied) + binding_bytes(&granted) > limit);
    let granted_bytes = binding_bytes(&granted);
    let ops = vec![
        sealed_send("a", 1, DENIED_PAYLOAD, denied),
        sealed_send("b", 2, 0, granted),
    ];
    let phlo = phlo_of(&ops[1]).await;
    let denied_phlo = phlo_of(&ops[0]).await;
    assert!(
        denied_phlo > phlo,
        "the phlo limit {phlo} denies the first send: {denied_phlo}"
    );
    let settings = || binding_bytes_limited(phlo, limit);
    let played = play(&ops, &[0, 1], settings()).await;
    assert_eq!(values(&played.outcomes), [
        Err(RSpaceError::OutOfPhlogistons),
        Ok(false)
    ]);
    assert_eq!(played.recording.limit, None);
    let mut decisions = Vec::with_capacity(played.recording.attempts.len());
    decisions.extend(
        played
            .recording
            .attempts
            .iter()
            .map(|attempt| (attempt.occurrence.stage, attempt.granted)),
    );
    assert_eq!(decisions, [
        (NativeAttemptStage::ProduceIntroduction, false),
        (NativeAttemptStage::ProduceIntroduction, true),
    ]);
    let (session, budget) = bind_at_phlo(&played, phlo, settings());
    let replayed = replay_in_order(&session, &budget, &ops, &[0, 1]).await;
    assert_eq!(replayed, played.outcomes);
    session
        .check_complete()
        .await
        .expect("replay accepts the record with the denial");
    let (used, _) = recorded_use(&played.recording, &played.rows, None).expect("the record sums");
    assert_eq!(used.purse_bytes, granted_bytes);
}

/// Control `BindingsOutOfOrder` (lane K 6.1, `SpecPot`; invariant `HonestLimitAccepted`): two
/// sends with one region are granted, the first with the long seal and the second with the short
/// seal, so the region binds the bytes of the long seal. The third send, with another region,
/// would fit after the short seal only, and play refuses it. Replay recomputes the potential parts
/// over the grants in record order, finds that the named attempt does not fit, and accepts the
/// refusal. Under the defect, replay finds that the attempt fits and rejects the honest record.
#[tokio::test]
async fn replay_judges_a_refusal_with_the_bindings_in_record_order() {
    let OrderRegions { long, short, other } = order_regions();
    let (long_bytes, short_bytes, other_bytes) = (
        binding_bytes(&long),
        binding_bytes(&short),
        binding_bytes(&other),
    );
    let limit = short_bytes + other_bytes;
    assert!(long_bytes <= limit);
    assert!(long_bytes + other_bytes > limit);
    let ops = vec![
        sealed_send("a", 1, 0, long),
        sealed_send("b", 2, 0, short),
        sealed_send("c", 3, 0, other),
    ];
    let settings = || binding_bytes_limited(PHLO, limit);
    let played = play(&ops, &[0, 1, 2], settings()).await;
    assert_eq!(
        played.recording.limit,
        Some(RefusedEvent::Attempt {
            row: 2,
            stage: NativeAttemptStage::ProduceIntroduction,
        })
    );
    assert_eq!(values(&played.outcomes), [Ok(false), Ok(false), refused()]);
    let (session, budget) = bind_played(&played, settings());
    let replayed = replay_in_order(&session, &budget, &ops, &[0, 1, 2]).await;
    assert_eq!(replayed, played.outcomes);
    session
        .check_complete()
        .await
        .expect("replay accepts the refusal in record order");
    let (used, _) = recorded_use(&played.recording, &played.rows, None).expect("the record sums");
    assert_eq!(used.purse_bytes, long_bytes);
}

/// Invariant `ForgedLimitRejected` with potential parts (lane K 6.1, `SpecPot`; control
/// `BindingsOutOfOrder`): the first two sends have one region, the first with the short seal and
/// the second with the long seal, and the third send has another region. Under a binding-byte limit
/// equal to the short seal, play refuses the third send. Replay under a limit that the third send
/// fits after the short seal, as a forged refusal would claim, rejects the named limit at the third
/// send (`NativeReplayError::Limit`), and the session does not complete, as in
/// `replay_rejects_a_limit_whose_named_event_fits`. The bound prefix decides it: the attempt does
/// not fit after the long seal, nor when the second grant binds the region again. Replay under
/// play's limit accepts the same record.
#[tokio::test]
async fn a_forged_limit_on_an_attempt_that_the_bound_prefix_lets_fit_is_rejected() {
    let OrderRegions { long, short, other } = order_regions();
    let (long_bytes, short_bytes, other_bytes) = (
        binding_bytes(&long),
        binding_bytes(&short),
        binding_bytes(&other),
    );
    let play_limit = short_bytes;
    let forged_limit = short_bytes + other_bytes;
    assert!(long_bytes + other_bytes > forged_limit);
    assert!(short_bytes + long_bytes + other_bytes > forged_limit);
    let ops = vec![
        sealed_send("a", 1, 0, short),
        sealed_send("b", 2, 0, long),
        sealed_send("c", 3, 0, other),
    ];
    let played = play(&ops, &[0, 1, 2], binding_bytes_limited(PHLO, play_limit)).await;
    assert_eq!(
        played.recording.limit,
        Some(RefusedEvent::Attempt {
            row: 2,
            stage: NativeAttemptStage::ProduceIntroduction,
        })
    );
    assert_eq!(values(&played.outcomes), [Ok(false), Ok(false), refused()]);

    let (session, budget) = bind_played(&played, binding_bytes_limited(PHLO, forged_limit));
    let replayed = replay_in_order(&session, &budget, &ops, &[0, 1, 2]).await;
    assert_eq!(values(&replayed), [Ok(false), Ok(false), differs()]);
    assert!(session.check_complete().await.is_err());
    assert!(session.completed_evidence().await.is_err());

    let (session, budget) = bind_played(&played, binding_bytes_limited(PHLO, play_limit));
    let replayed = replay_in_order(&session, &budget, &ops, &[0, 1, 2]).await;
    assert_eq!(replayed, played.outcomes);
    session
        .check_complete()
        .await
        .expect("replay accepts the refusal under play's limit");
    let (used, _) = recorded_use(&played.recording, &played.rows, None).expect("the record sums");
    assert_eq!(used.purse_bytes, short_bytes);
}
