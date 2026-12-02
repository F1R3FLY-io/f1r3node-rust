//! Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 1, Point 1 (b);
//! revision 2, Point 1 (c); model NativeFiringRecord, part Scope): native replay follows the
//! verdicts that the fold gives the recorded scope steps of a firing, in whatever order the
//! operations of the firing run in play and in replay.

use super::*;

const SV_RUN: &str = r#"@"sv-svc"!(0)"#;
const SV_NAMES: [&str; 2] = ["sv-svc", "sv-out"];

/// The service of `owner`, sealed with the firing limit `bound`. Its body sends three data of one
/// size on "sv-out".
fn sv_store(bound: u64) -> String {
    format!(
        r#"{{% contract @"sv-svc"(_) = {{ @"sv-out"!(1) | @"sv-out"!(2) | @"sv-out"!(3) }} %}}[ owner ; {bound} ]"#
    )
}

/// The scope steps of the fold of `played` in attempt order: the attempt, the usage and the verdict
/// of each step.
fn scope_steps(played: &Played, binding: &OwnerFundingBinding) -> Vec<(usize, u64, bool)> {
    with_priced_contract(LIMIT, WEIGHTS, FIRE_PRICE, |contract| {
        let checked = contract
            .check_operation_journal_with_owners(
                played.recording.session,
                &played.recording,
                Arc::clone(&played.operations),
                journal_limits(),
                Some(binding),
            )
            .expect("the journal checks");
        let fold = checked
            .budget_evidence()
            .owner()
            .expect("the fold has owner funding");
        let mut steps = Vec::with_capacity(played.recording.attempts.len());
        steps.extend((0..played.recording.attempts.len()).filter_map(|index| {
            fold.scope_step(index)
                .map(|step| (index, step.usage, step.accepted))
        }));
        steps
    })
}

/// Revision 1 Point 1 (b), revision 2 Point 1 (c) (`ScopeVerdictsFollowed`): the bound of the
/// firing holds exactly two of the three precharges of its body, which are equal. The fold accepts
/// the first two scope steps in attempt order and rejects the third, which exhausts the firing, so
/// the run fails with `FiringExhausted`. Which send each step belongs to is the order in which play
/// ran the body. Over 8 seeds, on the current thread and on 2 and 8 workers, replay reproduces
/// play: each replayed operation receives the fold's verdict for its recorded attempt, in whatever
/// order replay runs the body, and the live verdict of the firing equals the fold's at its end.
#[test]
fn replay_follows_recorded_scope_verdicts() {
    let covered = runtime(0).block_on(async {
        let funded = binding(&[]);
        let played = play(&sv_store(100_000), SV_RUN, b"sv-covered", &funded).await;
        assert!(
            played.outcome.0.is_ok(),
            "the covered firing runs: {:?}",
            played.outcome.0
        );
        scope_steps(&played, &funded)
    });
    assert_eq!(
        covered.len(),
        3,
        "each send of the body is a step: {covered:?}"
    );
    assert!(
        covered
            .iter()
            .all(|&(_, usage, accepted)| accepted && usage == covered[0].1),
        "three equal accepted precharges: {covered:?}"
    );
    let bound = 2 * covered[0].1;
    for workers in [0, 2, 8] {
        let runtime = runtime(workers);
        for seed in 0..8_u8 {
            let context = format!("workers {workers}, seed {seed}");
            runtime.block_on(async {
                let funded = binding(&[]);
                let played = play(&sv_store(bound), SV_RUN, &[b's', b'v', seed], &funded).await;
                assert!(
                    format!("{:?}", played.outcome.0).contains("FiringExhausted"),
                    "{context}: {:?}",
                    played.outcome.0
                );
                let steps = scope_steps(&played, &funded);
                assert_eq!(
                    steps
                        .iter()
                        .map(|&(_, _, accepted)| accepted)
                        .collect::<Vec<_>>(),
                    vec![true, true, false],
                    "{context}: {steps:?}"
                );
                let replayed = replay(
                    &played,
                    &played.recording,
                    Arc::clone(&played.operations),
                    &funded,
                    &SV_NAMES,
                )
                .await;
                assert_replays(&played, replayed, &SV_NAMES, &context).await;
            });
        }
    }
}
