//! Added by the ca-canary merge of 2026-11-25 (DR-139 item 18; step 6, part 2 items 7 and 8; F8;
//! lanes/S5R/requests-for-S6.md, "Tests that S6 owns"): the stored bytes of stack payments (S1a
//! N1-N4). A stack payment is a move of NativeCellStorage: it pays one native-store produce
//! introduction for each datum of its journal-closed effect before it writes, on both journal
//! paths, and native replay runs the same payment on the session's cell view
//! (lanes/I/recfmt-design.md 9.7).

use super::*;
// Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 1).
use crate::rust::interpreter::accounting::native_runtime::{
    CheckedNativeOperationJournal, NativeObservationLink, NativeReplayError,
};
use crate::rust::interpreter::accounting::rev_stack::region::signature_owner;
use crate::rust::interpreter::accounting::rev_stack::store_meter::native_store_source;

/// The payment of one unit from the payer's wallet to the slot's wallet: the stack `s :: ()`
/// under the payer's seal.
const STACK_PAYMENT: &str =
    "new x(`rho:system:deployerId`), s(`rho:test:slot`) in { {% s :: () %}[ x ] }";

/// The payment of two units to the slot's wallet, which a wallet of one unit cannot make.
const OVERDRAWN_PAYMENT: &str =
    "new x(`rho:system:deployerId`), s(`rho:test:slot`) in { {% s :: s :: () %}[ x ] }";

/// The start of the error of a refused REV stack payment (reduce.rs `pay_stacks_from`).
const PAYMENT_REFUSED: &str = "a token stack cannot be paid";

/// `written(move)` of the payment over a payer's wallet of 1000, built by `make_cell`. The move
/// spends and then deposits (`transfer_keeping`), so the payer's remainder is the first written
/// datum and the slot's deposit the second.
fn written() -> [WrittenDatum; 2] { [cell(&payer(), 999), cell(&slot_wallet(), 1)] }

/// The produce hashes of the sources of `written()` (N4): the i-th datum's pars with the random
/// state `rand ‖ i`. The payment runs with the deploy's random state: its term is the only term
/// of each `Par` on the way, which `evaluation_random` passes on unchanged, and the `new` binds
/// URNs only, which take no random name.
fn written_sources() -> Vec<[u8; 32]> {
    let state = rand().to_bytes();
    let written = written();
    let mut sources = Vec::with_capacity(written.len());
    for (index, (channel, datum)) in written.iter().enumerate() {
        let source = native_store_source(&state, index, &datum.a);
        sources.push(
            Produce::create(channel, &source, false)
                .hash
                .0
                .as_slice()
                .try_into()
                .expect("a produce digest has 32 bytes"),
        );
    }
    sources.sort_unstable();
    sources
}

/// The produce hashes of the sources of the native-store rows of `operations`.
fn recorded_sources(operations: &[NativeOperationRecord]) -> Vec<[u8; 32]> {
    let rows = native_store_rows(operations);
    let mut sources = Vec::with_capacity(rows.len());
    for row in rows {
        sources.push(produce_source(row).hash);
    }
    sources.sort_unstable();
    sources
}

/// The number of journal entries, and the balances of the payer and the slot, in play's store.
fn wallet_state(played: &Played) -> (usize, [RevAmount; 2]) {
    let cells: Arc<dyn CellStore> = Arc::new(HotStoreCells(played.store.clone()));
    let journaled = entries(cells.as_ref()).expect("the journal reads").len();
    let stacks = RevStacks::new(cells);
    let balances =
        [payer(), slot_wallet()].map(|wallet| stacks.balance(&wallet).expect("a balance"));
    (journaled, balances)
}

fn assert_refused(result: &Result<(), InterpreterError>) {
    match result {
        Err(InterpreterError::ReduceError(message)) => {
            assert!(message.starts_with(PAYMENT_REFUSED), "{message}")
        }
        other => panic!("the payment is refused: {other:?}"),
    }
}

/// `replay`, with a hold of `held` on the payer's wallet written into the session's cells before
/// the evaluation, as `rev_cells::play_and_replay` writes its `HoldStore::Session` hold.
async fn replay_holding(played: &Played, run: &Run, held: u64) -> Replayed {
    let trace = bind(played, run, Arc::clone(&played.operations)).expect("a bound trace");
    let mut environment = create_native_replay_env(
        trace,
        played.history.clone(),
        Arc::new(Box::new(Matcher)),
        Arc::new(RwLock::new(HashMap::new())),
        Arc::new(default_mergeable_tags()),
        &mut vec![(run.replay_wallet)()],
        budget_for(run.limit, run.binding.as_ref()),
        ExternalServices::noop(),
    )
    .await
    .expect("a replay environment");
    environment.block_data.write().await.block_number = BLOCK_NUMBER;
    let cells = environment.cells().expect("the session's cells");
    if run.journal {
        open_journal(cells.as_ref()).expect("the replay's journal opens");
    }
    set_reservation(cells.as_ref(), &payer(), Reservation {
        visible: RevAmount::ZERO,
        held: RevAmount::from_u64(held),
    })
    .expect("the replay's hold");
    let (result, _) = tokio::time::timeout(
        Duration::from_secs(30),
        environment.evaluate_raw(played.parsed.clone(), rand()),
    )
    .await
    .expect("the replay completes");
    let complete = environment.check_complete().await;
    let usage = environment.completed_usage().await.ok();
    let root = environment
        .changes()
        .await
        .ok()
        .map(|actions| merged_root(&played.history, actions));
    let observations = {
        let budget = environment.accounting_budget();
        let _scope = budget.enter_comm_accounting_scope();
        budget.byte_observations()
    };
    Replayed {
        result,
        complete,
        usage,
        root,
        observations,
    }
}

/// F8 (S1a N1, N2, N4; NativeCellStorage `StoredBytesPaid`, `ChargeIsWrittenContent` and
/// `ChargedToResolvedRegion`; Rocq `native_charge_is_canonical_introduction`): with the journal
/// open and with it closed, a stack payment pays exactly one native-store produce introduction for
/// each datum of its journal-closed effect: `produce_introduction_charge` of the datums that
/// `make_cell` builds, with the sources `rand ‖ i`. One authority, which carries the payer's
/// region, pays both. The region is the one that the seal `[ x ]` opens, so its signature is the
/// payer's deployer id as a name, which names the payer's wallet (`signature_owner`), as the
/// reducer reads it. With the journal open the move is one journal entry and the cells stay; with
/// it closed the cells move.
#[tokio::test]
async fn a_stack_payment_charges_the_produce_introductions_of_its_written_cells() {
    for journal in [true, false] {
        let played = play(&Run {
            journal,
            ..Run::new(STACK_PAYMENT.to_owned())
        })
        .await;
        assert!(
            played.result.is_ok(),
            "journal open {journal}: {:?}",
            played.result
        );
        assert_charged(&played.observations, &played.operations, &written());
        assert_eq!(
            recorded_sources(&played.operations),
            written_sources(),
            "journal open {journal}: the source of the i-th written datum is rand ‖ i"
        );
        let rows = native_store_rows(&played.operations);
        let authority = &observation(&played.observations, rows[0]).authority;
        for row in &rows {
            assert_eq!(
                &observation(&played.observations, row).authority,
                authority,
                "journal open {journal}: one authority pays every written datum"
            );
        }
        assert!(
            authority.regions.iter().any(|region| {
                region
                    .signature
                    .as_ref()
                    .is_some_and(|signature| signature_owner(signature).ok() == Some(payer()))
            }),
            "journal open {journal}: the payer's region pays: {authority:?}"
        );
        let expected = match journal {
            true => (1, [RevAmount::from_u64(1000), RevAmount::ZERO]),
            false => (0, [RevAmount::from_u64(999), RevAmount::from_u64(1)]),
        };
        assert_eq!(wallet_state(&played), expected, "journal open {journal}");
    }
}

/// F8, negative control (S1a N3, R8; NativeCellStorage `CallTimeCharges`, control configuration
/// NativeCellStorageChargeAtSettlementUnsafe): at a limit one below the cost of the run, the bound
/// refuses the payment's last native-store charge. The payment fails and writes no journal entry
/// and no cell, because its charges come before its writes. The payment is the last step of the
/// run, so the least limit at which the run succeeds is found by bisection on its result.
#[tokio::test]
async fn a_stack_payment_whose_stored_bytes_the_bound_refuses_writes_nothing() {
    let run = |limit: u64| Run {
        limit,
        ..Run::new(STACK_PAYMENT.to_owned())
    };
    let full = play(&Run::new(STACK_PAYMENT.to_owned())).await;
    assert!(full.result.is_ok(), "{:?}", full.result);
    let (mut low, mut high) = (1, full.recording.used);
    assert!(play(&run(high)).await.result.is_ok());
    assert!(play(&run(low)).await.result.is_err());
    while low + 1 < high {
        let middle = low + (high - low) / 2;
        match play(&run(middle)).await.result.is_ok() {
            true => high = middle,
            false => low = middle,
        }
    }
    let played = play(&run(high - 1)).await;
    assert!(played.result.is_err(), "{:?}", played.result);
    assert_eq!(
        native_store_rows(&played.operations).len(),
        1,
        "the first written datum is paid"
    );
    assert!(
        played.operations.iter().any(|row| {
            row.completion == RSpaceOperationCompletion::Rejected
                && is_on(row, &wallet_channel_of(&slot_wallet(), &TokenKind::rev()))
        }),
        "the bound refuses the charge of the slot's deposit"
    );
    assert_eq!(
        wallet_state(&played),
        (0, [RevAmount::from_u64(1000), RevAmount::ZERO])
    );
}

/// F8, negative control (S1a N3; NativeCellStorage `ChargeIsWrittenContent`): a payment that its
/// dry run refuses writes nothing, so it pays for no datum. A wallet of one unit cannot pay a
/// stack of two: the run fails with the payment's refusal, with no native-store row, no journal
/// entry and no move.
#[tokio::test]
async fn an_overdrawn_stack_payment_pays_no_stored_bytes() {
    let played = play(&Run {
        deposits: vec![(payer(), 1)],
        ..Run::new(OVERDRAWN_PAYMENT.to_owned())
    })
    .await;
    assert_refused(&played.result);
    assert!(native_store_rows(&played.operations).is_empty());
    assert_eq!(
        wallet_state(&played),
        (0, [RevAmount::from_u64(1), RevAmount::ZERO])
    );
}

/// recfmt-design 9.7 (NativeCellStorage `ReplayMatchesPlay`; Rocq
/// `native_charge_is_a_function_of_the_call`): with the journal open and with it closed, a stack
/// payment replays in the native session. The replay's payment reads and writes the session's
/// cell view and pays the same native-store charges under the same authority, and the replay
/// gives play's completed usage and root.
#[tokio::test]
async fn pay_stacks_from_replays_in_native_session() {
    for journal in [true, false] {
        let run = Run {
            journal,
            ..Run::new(STACK_PAYMENT.to_owned())
        };
        let played = play(&run).await;
        assert!(
            played.result.is_ok(),
            "journal open {journal}: {:?}",
            played.result
        );
        let replayed = replay(&played, &run).await;
        assert!(
            replayed.as_played(&played),
            "journal open {journal}: {:?} {:?}",
            replayed.result,
            replayed.complete
        );
        assert_charged(&replayed.observations, &played.operations, &written());
        for row in native_store_rows(&played.operations) {
            let (play_charge, replay_charge) = (
                observation(&played.observations, row),
                observation(&replayed.observations, row),
            );
            assert_eq!(play_charge.authority, replay_charge.authority);
            assert_eq!(play_charge.measurement, replay_charge.measurement);
        }
    }
}

/// recfmt-design 9.7, negative control: the replayed payment reads its wallets through the
/// session's cell view. A hold on the payer's whole balance, written into the session's cells
/// before the replay, makes the replayed payment refuse, so the replay fails where play paid, and
/// it differs from play.
#[tokio::test]
async fn a_hold_in_the_session_cells_refuses_the_replayed_stack_payment() {
    let run = Run::new(STACK_PAYMENT.to_owned());
    let played = play(&run).await;
    assert!(played.result.is_ok(), "{:?}", played.result);
    let replayed = replay_holding(&played, &run, 1000).await;
    assert_refused(&replayed.result);
    assert!(!replayed.as_played(&played));
}

// Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 1 (a), (b),
// (c) and (e), Part 4, step 6; model NativeFiringRecord, part Scope): the two rows of revision 2
// for a stack payment inside a firing scope, which waited on B2.

/// The key of the owner of the firing in which the payment runs. Its seal is the name of its
/// deployer id, which names its wallet, so the payment in its body draws on that wallet.
const FIRING_OWNER_KEY: [u8; 65] = OTHER_KEY;

/// A firing limit that covers the whole body of the firing (about 1,000 units). It encodes in two
/// varint bytes, as the bounds that the exhausted row derives from the measured charges do.
const COVERING_BOUND: u64 = 10_000;

/// The payer's call of the firing owner's service, with the slot as the payee.
const SCOPE_CALL: &str = "new s(`rho:test:slot`) in { @\"scope-pay\"!(*s) }";

fn firing_owner_id() -> Par {
    Par::default().with_unforgeables(vec![GUnforgeable {
        unf_instance: Some(UnfInstance::GPrincipalIdBody(GPrincipalId {
            key_family: 1,
            public_key: FIRING_OWNER_KEY.to_vec(),
        })),
    }])
}

/// The signature of the seal `[ x ]` of the firing owner: the name of its deployer id.
fn firing_owner_seal() -> CostSignature {
    CostSignature {
        value: Some(models::rhoapi::cost_signature::Value::Name(
            firing_owner_id(),
        )),
    }
}

/// The wallet that the seal names (`signature_owner`), as `payer()` is the payer's.
fn firing_owner_wallet() -> WalletOwner {
    WalletOwner::from_ground(&principal_ground_v61(&FIRING_OWNER_KEY))
        .expect("a key ground names a wallet")
}

/// The ground signature of the firing owner's key, which signs its store deployment.
fn firing_owner_ground() -> CostSignature {
    sig_to_cost_signature(&Sig::Ground(principal_ground_v61(&FIRING_OWNER_KEY)))
        .expect("a ground signature")
}

/// The firing owner's service, sealed with the firing limit `bound`. Its body pays one unit from
/// the owner's wallet to the payee and then sends on "scope-after". A Par runs its stack terms
/// before its other terms (reduce.rs `eval_inner`), so the payment's store charges come before the
/// precharge of the deferred send, and all of them are charges of the firing's scope. The `new`
/// keeps the body from being solely one signed term, so the firing takes the limit of the
/// service's seal: a body that is solely one signed term takes the limit of that term
/// (firing.rs `own_seal`), and `[ x ]` declares none, which opens no firing (`firing_plan`).
fn scope_service(bound: u64) -> String {
    format!(
        r#"new x(`rho:system:deployerId`) in {{
            {{% contract @"scope-pay"(slot) = {{
                new scoped in {{ {{% slot :: () | @"scope-after"!(1) %}}[ x ] }}
            }} %}}[ x ; {bound} ]
        }}"#
    )
}

/// The owner funding of the payer's run: the payer's lane is the client, and the table funds the
/// firing owner, by its seal and by its key ground, and the payer.
fn scope_binding() -> Arc<OwnerFundingBinding> {
    let mut entries: Vec<([u8; 32], OwnerTableEntry)> = [
        firing_owner_seal(),
        firing_owner_ground(),
        payer_signature(),
    ]
    .into_iter()
    .map(|signature| {
        let custody = cost_signature_to_sig(&signature)
            .expect("a canonical signature")
            .lane_hash();
        (custody, OwnerTableEntry {
            budget: U256::from_u64(FUNDED),
            funded: false,
        })
    })
    .collect();
    entries.sort_by_key(|(custody, _)| *custody);
    let room = entries.len();
    Arc::new(OwnerFundingBinding::new(
        [Sig::Ground(principal_ground_v61(&PAYER_KEY)).lane_hash()]
            .into_iter()
            .collect(),
        test_purse,
        OwnerTable::new(entries, room).expect("distinct custody keys"),
    ))
}

fn scope_run(journal: bool) -> Run {
    Run {
        deposits: vec![(payer(), 1000), (firing_owner_wallet(), 1000)],
        binding: Some(scope_binding()),
        journal,
        ..Run::new(SCOPE_CALL.to_owned())
    }
}

/// Stores `term` for the firing owner, as `run_owner_store` stores for `owner`.
async fn run_firing_owner_store(space: &RhoSpace, term: &str) {
    let budget = RuntimeBudget::new(Cost::unsafe_max());
    budget.set_deploy_signature_funded(
        b"firing owner store",
        Sig::Ground(principal_ground_v61(&FIRING_OWNER_KEY)),
    );
    budget
        .reset_for_native_execution(priced_config(LIMIT, WEIGHTS, PRICE))
        .expect("the store run starts");
    let (reducer, _, _, _) = create_rho_env(
        space.clone(),
        Arc::new(RwLock::new(HashMap::new())),
        Arc::new(default_mergeable_tags()),
        &mut vec![rev_wallet_definition()],
        budget.clone(),
        ExternalServices::noop(),
        crate::rust::interpreter::io::handle_table::FileHandleTable::new(),
    )
    .await
    .expect("a store environment");
    let parsed = Compiler::source_to_adt_with_normalizer_env(
        term,
        HashMap::from([("rho:system:deployerId".to_owned(), firing_owner_id())]),
    )
    .expect("the store term compiles");
    let scope = budget.enter_comm_accounting_scope();
    let (result, _) = reducer
        .inj_with_observation(
            parsed,
            Blake2b512Random::create_from_bytes(b"firing owner store"),
        )
        .await;
    drop(scope);
    result.expect("the store runs");
}

/// The number of journal entries, and the balances of the firing owner and the slot, in `cells`.
fn scope_wallet_state(cells: Arc<dyn CellStore>) -> (usize, [RevAmount; 2]) {
    let journaled = entries(cells.as_ref()).expect("the journal reads").len();
    let stacks = RevStacks::new(cells);
    let balances = [firing_owner_wallet(), slot_wallet()]
        .map(|wallet| stacks.balance(&wallet).expect("a balance"));
    (journaled, balances)
}

/// A played run of the payer that fires the firing owner's service.
struct ScopePlayed {
    played: Played,
    /// The wallet state at the end of the evaluation.
    moved: (usize, [RevAmount; 2]),
    /// The wallet state after the caller's step: casper keeps a run that succeeds, and reverts a
    /// run that fails to the soft checkpoint taken before its evaluation (v6/meter.rs :1220 and
    /// :1271-1277).
    settled: (usize, [RevAmount; 2]),
}

/// `play` with the firing owner's service of firing limit `bound` in the pre-state.
async fn play_in_scope(run: &Run, bound: u64) -> ScopePlayed {
    let mut stores = InMemoryStoreManager::new();
    let (space, _) = RSpace::create_with_replay(
        stores.r_space_stores().await.expect("in-memory stores"),
        Arc::new(Box::new(Matcher)),
    )
    .expect("a play space");
    let deposits = RevStacks::over_hot_store(space.get_store());
    for (owner, amount) in &run.deposits {
        deposits
            .deposit(owner, RevAmount::from_u64(*amount))
            .expect("a deposit");
    }
    run_firing_owner_store(&space, &scope_service(bound)).await;
    space.create_checkpoint().await.expect("the pre-state");
    let history = space.get_history_repository();
    let parsed = deploy_term(&run.term);
    let budget = budget_for(run.limit, run.binding.as_ref());
    let (reducer, block_data, _, _) = create_rho_env(
        space.clone(),
        Arc::new(RwLock::new(HashMap::new())),
        Arc::new(default_mergeable_tags()),
        &mut vec![rev_wallet_definition()],
        budget.clone(),
        ExternalServices::noop(),
        crate::rust::interpreter::io::handle_table::FileHandleTable::new(),
    )
    .await
    .expect("a play environment");
    block_data.write().await.block_number = BLOCK_NUMBER;
    let checkpoint = space.create_soft_checkpoint().await;
    if run.journal {
        open_journal(&HotStoreCells(space.get_store())).expect("play's journal opens");
    }
    let scope = budget.enter_comm_accounting_scope();
    let (result, _) = reducer.inj_with_observation(parsed.clone(), rand()).await;
    let observations = budget.byte_observations();
    drop(scope);
    let store = space.get_store();
    let root = merged_root(&history, store.changes());
    let recording = budget
        .native_budget_recording()
        .expect("a budget recording")
        .expect("a native run");
    let operations = budget
        .native_operation_recording()
        .expect("an operation recording")
        .expect("a native run");
    let moved = scope_wallet_state(Arc::new(HotStoreCells(store.clone())));
    let log = space.create_soft_checkpoint().await.log;
    let settled = match &result {
        Ok(()) => moved,
        Err(_) => {
            space
                .revert_to_soft_checkpoint(checkpoint)
                .await
                .expect("the failed run reverts");
            scope_wallet_state(Arc::new(HotStoreCells(space.get_store())))
        }
    };
    ScopePlayed {
        played: Played {
            result,
            store,
            history,
            parsed,
            recording,
            operations,
            observations,
            log,
            root,
        },
        moved,
        settled,
    }
}

/// The journal check of `played` with the owner funding of `run`: the fold of its recording.
fn scope_fold(played: &Played, run: &Run) -> CheckedNativeOperationJournal {
    with_priced_contract(run.limit, WEIGHTS, PRICE, |contract| {
        contract.check_operation_journal_with_owners(
            played.recording.session,
            &played.recording,
            Arc::clone(&played.operations),
            journal_limits(),
            run.binding.as_deref(),
        )
    })
    .expect("the journal checks")
}

/// The index of the COMM attempt that opened the one firing of `played`.
fn firing_opener(played: &Played) -> usize {
    let mut openers = played
        .recording
        .attempts
        .iter()
        .enumerate()
        .filter(|(_, attempt)| attempt.firing.is_some())
        .map(|(index, _)| index);
    let opener = openers.next().expect("a COMM attempt opens a firing");
    assert!(openers.next().is_none(), "one COMM attempt opens a firing");
    opener
}

/// The attempt that holds the granted introduction of `row`.
fn introduction_attempt(row: &NativeOperationRecord) -> usize {
    match row.introduction {
        Some(NativeObservationLink::Attempt(index)) => index,
        ref other => panic!("the row links its introduction to an attempt: {other:?}"),
    }
}

/// The attempts of the store charges of the payment: the introductions of the native-store rows,
/// in attempt order.
fn payment_attempts(played: &Played) -> Vec<usize> {
    let rows = native_store_rows(&played.operations);
    let mut attempts = Vec::with_capacity(rows.len());
    attempts.extend(rows.into_iter().map(introduction_attempt));
    attempts.sort_unstable();
    attempts
}

/// The attempt of the precharge of the one deferral row, the send on "scope-after". The deferral
/// row completes as recorded also when the scope rejects its precharge (reduce.rs, the deferred
/// produce).
fn precharge_attempt(played: &Played) -> usize {
    let mut deferrals = played
        .operations
        .iter()
        .filter(|row| matches!(row.completion, RSpaceOperationCompletion::Deferred { .. }));
    let row = deferrals.next().expect("the send is deferred");
    assert!(deferrals.next().is_none(), "one deferral row");
    introduction_attempt(row)
}

/// The scope steps of the fold of `checked` in attempt order: the attempt, the firing, the usage
/// and the verdict of each step.
fn scope_steps(
    checked: &CheckedNativeOperationJournal,
    attempts: usize,
) -> Vec<(usize, usize, u64, bool)> {
    let fold = checked
        .budget_evidence()
        .owner()
        .expect("the fold has owner funding");
    let mut steps = Vec::with_capacity(attempts);
    steps.extend((0..attempts).filter_map(|index| {
        fold.scope_step(index)
            .map(|step| (index, step.firing, step.usage, step.accepted))
    }));
    steps
}

/// The charge and the verdict of each firing of `checked`.
fn firing_usages(checked: &CheckedNativeOperationJournal) -> Vec<(u64, bool)> {
    checked
        .firings()
        .iter()
        .map(|firing| (firing.charged, firing.exhausted))
        .collect()
}

/// Revision 2 Point 1 (a), (b) and (c) (`stack_payment_in_scope_records_its_firing`, Part 4, step
/// 6; model NativeFiringRecord `InScopeChargesFoldToHolds` and `ScopeTiedToLive`, controls
/// `ScopeFlagMissing` and `ScopeFlagUnchecked`): with the journal open and with it closed, the
/// body of a firing pays a stack inside the firing's scope. Each store charge of the payment
/// records the scope flag of the firing, the index of the COMM attempt that opened it, and that
/// COMM attempt carries none. The fold makes each charge an accepted step of the firing over its
/// holds, and the firing, which ends within its bound, is charged the payment and the precharge of
/// the deferred send. Replay reproduces play. Control: the same record without the payment's flags
/// folds the payment onto the run ledger, so the firing loses the payment's charges, and replay
/// rejects the record (`NativeReplayError::Scope`).
#[tokio::test]
async fn stack_payment_in_scope_records_its_firing() {
    for journal in [true, false] {
        let run = scope_run(journal);
        let mut scoped = play_in_scope(&run, COVERING_BOUND).await;
        let played = &scoped.played;
        assert!(
            played.result.is_ok(),
            "journal open {journal}: {:?}",
            played.result
        );
        let firing = firing_opener(played);
        assert_eq!(played.recording.attempts[firing].scope, None);
        let paid = payment_attempts(played);
        assert_eq!(paid.len(), 2, "journal open {journal}: two written datums");
        for &attempt in &paid {
            assert_eq!(
                played.recording.attempts[attempt].scope,
                Some(firing),
                "journal open {journal}: the store charge {attempt} records its firing"
            );
        }
        let precharge = precharge_attempt(played);
        let checked = scope_fold(played, &run);
        let steps = scope_steps(&checked, played.recording.attempts.len());
        let mut stepped: Vec<usize> = steps.iter().map(|&(index, ..)| index).collect();
        stepped.sort_unstable();
        let mut expected = paid.clone();
        expected.push(precharge);
        expected.sort_unstable();
        assert_eq!(stepped, expected, "journal open {journal}: {steps:?}");
        assert!(
            steps
                .iter()
                .all(|&(_, opener, usage, accepted)| opener == firing && usage > 0 && accepted),
            "journal open {journal}: {steps:?}"
        );
        let charged: u64 = steps.iter().map(|&(_, _, usage, _)| usage).sum();
        let payment: u64 = steps
            .iter()
            .filter(|(index, ..)| paid.contains(index))
            .map(|&(_, _, usage, _)| usage)
            .sum();
        assert_eq!(firing_usages(&checked), vec![(charged, false)]);
        let replayed = replay(played, &run).await;
        assert!(
            replayed.as_played(played),
            "journal open {journal}: {:?} {:?}",
            replayed.result,
            replayed.complete
        );

        let mut attempts = scoped.played.recording.attempts.to_vec();
        for &attempt in &paid {
            attempts[attempt].scope = None;
        }
        scoped.played.recording.attempts = attempts.into();
        let unflagged = scope_fold(&scoped.played, &run);
        let unflagged_steps = scope_steps(&unflagged, scoped.played.recording.attempts.len());
        assert!(
            unflagged_steps
                .iter()
                .all(|(index, ..)| !paid.contains(index)),
            "journal open {journal}: without its flags the payment is no step: {unflagged_steps:?}"
        );
        assert_eq!(
            firing_usages(&unflagged),
            vec![(charged - payment, false)],
            "journal open {journal}: the firing loses the payment's charges"
        );
        let rejected = replay(&scoped.played, &run).await;
        let scope_error = NativeReplayError::Scope.to_string();
        assert!(
            format!("{:?}", rejected.result).contains(&scope_error)
                || format!("{:?}", rejected.complete).contains(&scope_error),
            "journal open {journal}: {:?} {:?}",
            rejected.result,
            rejected.complete
        );
    }
}

/// Revision 2 Point 1 (e) (`exhausted_firing_with_a_stack_payment_fails_and_discards_its_moves`,
/// Part 4, step 6; model NativeFiringRecord `FiringExhaustedOutcome` and
/// `FiringBoundsOwnerCharges`, controls `ExhaustionFlagDropped` and `ScopeNeverCharged`): with the
/// journal open and with it closed, the body of a firing pays a stack inline and then defers a
/// send. Under a covering bound the firing ends within it, the run succeeds, and the payment's
/// moves stay. Under a bound equal to the sum of the payment's store charges and the precharge of
/// the send, the firing also ends within it and is charged exactly its bound. Under a bound one
/// below that sum, the payment fits and moves REV, and the precharge of the send exhausts the
/// firing. The precharge alone fits that bound, so the firing is exhausted only because the
/// payment's charges count against it. The fold finds the firing exhausted and charges it its
/// bound, and play and replay fail with `FiringExhausted` with the same changes. The caller reverts
/// the failed run, so the moves are discarded.
#[tokio::test]
async fn exhausted_firing_with_a_stack_payment_fails_and_discards_its_moves() {
    let untouched = (0, [RevAmount::from_u64(1000), RevAmount::ZERO]);
    for journal in [true, false] {
        let run = scope_run(journal);
        let moved = match journal {
            true => (1, [RevAmount::from_u64(1000), RevAmount::ZERO]),
            false => (0, [RevAmount::from_u64(999), RevAmount::from_u64(1)]),
        };
        let within = play_in_scope(&run, COVERING_BOUND).await;
        assert!(
            within.played.result.is_ok(),
            "journal open {journal}: {:?}",
            within.played.result
        );
        assert_eq!(within.moved, moved, "journal open {journal}");
        assert_eq!(
            within.settled, moved,
            "journal open {journal}: a run whose firing ends within its bound keeps the moves"
        );
        let checked = scope_fold(&within.played, &run);
        assert!(!checked.any_exhausted());
        let paid = payment_attempts(&within.played);
        let steps = scope_steps(&checked, within.played.recording.attempts.len());
        let payment: u64 = steps
            .iter()
            .filter(|(index, ..)| paid.contains(index))
            .map(|&(_, _, usage, _)| usage)
            .sum();
        let deferral = precharge_attempt(&within.played);
        let precharge = steps
            .iter()
            .find(|&&(index, ..)| index == deferral)
            .map(|&(_, _, usage, _)| usage)
            .expect("the precharge is a step of the firing");
        let total = payment + precharge;

        let exact = play_in_scope(&run, total).await;
        assert!(
            exact.played.result.is_ok(),
            "journal open {journal}: the firing reaches its bound {total}: {:?}",
            exact.played.result
        );
        assert_eq!(exact.settled, moved, "journal open {journal}");
        assert_eq!(
            firing_usages(&scope_fold(&exact.played, &run)),
            vec![(total, false)],
            "journal open {journal}: the firing is charged exactly its bound"
        );

        let bound = total - 1;
        assert!(
            precharge <= bound,
            "journal open {journal}: the precharge {precharge} alone fits the bound {bound}"
        );
        let exhausted = play_in_scope(&run, bound).await;
        let played = &exhausted.played;
        assert!(
            format!("{:?}", played.result).contains("FiringExhausted"),
            "journal open {journal}: {:?}",
            played.result
        );
        assert_eq!(
            exhausted.moved, moved,
            "journal open {journal}: the payment moved REV inline"
        );
        assert_eq!(
            exhausted.settled, untouched,
            "journal open {journal}: the failed run is reverted, so the moves are discarded"
        );
        let checked = scope_fold(played, &run);
        assert!(checked.any_exhausted(), "journal open {journal}");
        assert_eq!(firing_usages(&checked), vec![(bound, true)]);
        let paid = payment_attempts(played);
        let verdicts: Vec<(usize, bool)> = scope_steps(&checked, played.recording.attempts.len())
            .into_iter()
            .map(|(index, _, _, accepted)| (index, accepted))
            .collect();
        let mut expected: Vec<(usize, bool)> = paid.iter().map(|&index| (index, true)).collect();
        expected.push((precharge_attempt(played), false));
        expected.sort_unstable();
        assert_eq!(verdicts, expected, "journal open {journal}");
        let replayed = replay(played, &run).await;
        assert!(
            format!("{:?}", replayed.result).contains("FiringExhausted"),
            "journal open {journal}: {:?}",
            replayed.result
        );
        assert!(
            replayed.complete.is_ok(),
            "journal open {journal}: {:?}",
            replayed.complete
        );
        assert_eq!(replayed.usage, Some(played.recording.used));
        assert_eq!(replayed.root.as_ref(), Some(&played.root));
    }
}
