//! Added by the ca-canary merge of 2026-11-28 (M10; coordinator decision 1 of 07:50 UTC): an
//! allocation failure in replay's refusal check is Differs (rev1 :37, :211 and :225; lane K
//! section 6.1). Play treats the same failure as a node fault.

use super::*;
use crate::rust::interpreter::accounting::owner_funding::allocation_hook;

/// M10 (rev1 :962, NC): replay checks the refusal of T13 with the charge of the refused tuple
/// (check (b)). When the owner-units walk of that charge fails to allocate, replay rejects the
/// journal as an unjustified refusal (`NativeReplayError::Refusal`, Differs), not as a fault of
/// the node. The same journal replays when the walk allocates.
#[tokio::test]
async fn replay_allocation_failure_in_refusal_check_is_differs() {
    let binding = t13_binding();
    let played = play(T13_STORE, T13_RUN, b"m10", &binding).await;
    assert!(played.outcome.0.is_ok(), "{:?}", played.outcome.0);
    let consume = refused_consume(&played.operations);
    assert_eq!(played.operations[consume].refusals.len(), 1);
    let honest = replay(
        &played,
        &played.recording,
        Arc::clone(&played.operations),
        &binding,
        &T13_NAMES,
    )
    .await;
    assert_replays(&played, honest, &T13_NAMES, "the walk allocates").await;

    allocation_hook::arm(true);
    let replayed = replay(
        &played,
        &played.recording,
        Arc::clone(&played.operations),
        &binding,
        &T13_NAMES,
    )
    .await;
    allocation_hook::arm(false);
    let replayed =
        replayed.unwrap_or_else(|error| panic!("rejected before the evaluation: {error}"));
    assert!(
        replayed.outcome.0.is_err() || replayed.complete.is_err(),
        "replay accepted the journal"
    );
    let errors = format!("{:?} {:?}", replayed.outcome.0, replayed.complete);
    assert!(
        errors.contains("native replay refusal is absent, out of order, or unjustified"),
        "{errors}"
    );
}
