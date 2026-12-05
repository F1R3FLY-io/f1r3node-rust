//! P9 step 2: the merge of native space state across blocks, and the event coverage of space
//! writes (P9 design v2, section 5, amendments A4, A6 and A7).
//!
//! Block 1 creates a space and draws four names `a` to `d` from it. A second deploy of block 1
//! stores a record on `a`, parks a persistent waiter on `b` and a linear waiter on `c`, and
//! writes and takes one record on `d`, so the collection of `d` exists and is empty. The chain
//! checkpoints the root R1. Two branches then play one deploy each on R1, as two sibling
//! blocks do. Every deploy runs in native execution (decision 69).
//!
//! The rig builds the merge index of each branch as Casper builds it for a block
//! (`casper/src/rust/merging/block_index.rs`, `create_event_log_index`). It calls the merger
//! functions `conflicts`, `conflict_reason` and `depends` of rspace++, and it computes the
//! conflict-free merged state as `dag_merger.rs` computes it (`support::merge`). The rig does
//! not reproduce Casper's rejection choice, its dedup or its edges between the deploys of one
//! block (amendment A7).
//!
//! | Test | Row | Expected |
//! |---|---|---|
//! | `space_cross_block_merge_unordered_writes` | Both branches write one slot of a bag, a set or a VectorDB space. | No conflict. The merged root is the root of both serial orders. Block 3 takes both records, and the set holds one class. |
//! | `space_cross_block_merge_ordered_operations_race_on_the_counter` | Both branches write one slot of a queue, a stack, a cell or a priority queue. In a second pair, the left branch also takes its own record. | The branches race on the counter of the slot (M-1). Without the counter events, they merge. |
//! | `space_cross_block_merge_persistent_waiter_fired_on_both_branches` | Both branches fire the persistent waiter of block 1. | The ordered families race on the counter (decision 31). The unordered families merge. |
//! | `space_cross_block_merge_linear_waiter_fired_on_both_branches` | Both branches fire the linear waiter of block 1. | Every family races on the waiter in merge check #1. The ordered families also race on the counter. |
//! | `space_cross_block_merge_new_in_use_races_on_the_allocator` | Both branches run `new` inside `use` of one Array or Vector space. | The branches race on the allocator. Without the allocator events, they merge. |
//! | `space_cross_block_merge_pathmap_writes_race_on_the_token` | The branches write two names of one PathMap space. | The branches race on the space token. Without the token events, they merge. |
//! | `space_cross_block_merge_distinct_spaces` | Each branch writes a slot of another queue space of block 1. | No conflict. The merged root is the root of both serial orders. |
//! | `space_cross_block_merge_own_spaces` | Each branch creates a queue space and writes it. | No conflict. The merged root is the root of both serial orders. |
//! | `space_cross_block_merge_agent_calls_race_on_its_state` | Both branches call the reference agent of block 1. | The branches race on ordinary channels only, as two calls of a contract with a state cell do. |
//! | `space_event_coverage_debug_assert` | The 24 family programs with `default` and with `temp`, the six HashSet families with `seq`, the stored families of P7 across two deploys, and the conformance kit of the reference agent. | The merge of the log of each deploy over its pre-state gives its post-state (A4). |
//! | `space_event_coverage_names_dropped_channels` | A queue branch without its counter events, and a PathMap branch without its token events. | The coverage check fails, and it names the dropped channels. |
//!
//! Each branch succeeds and delivers its values. Its log touches the counter, the token or the
//! allocator of its row, or no counter for an unordered family, and its merge index holds its
//! space events. No mergeable channel of a deploy is a Reified channel (item 19 of the consensus
//! checklist). For a conflict-free row, block 3 runs on the merged root in a restarted runtime,
//! and native replay reproduces it. Block 3 on the root of a serial order certifies and delivers
//! the same labels. It gives the same root and phlo when it logs the events of block 3 on the
//! merged root in any order (decision 93). For a conflict row, block 3 runs on the root of the left
//! branch, and native replay reproduces it. Every deploy of every row also passes the coverage
//! check of A4. The check runs in every build profile, and the test name keeps the word of the
//! plan.

#[path = "support/mod.rs"]
mod support;

use std::collections::{BTreeSet, HashMap};

use models::rhoapi::Par;
use models::rust::space_factory_urn::SpaceQualifier;
use rholang::rust::interpreter::spaces::{allocator, namespace};
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::hashing::stable_hash_provider::hash;
use rspace_plus_plus::rspace::merger::event_log_index::EventLogIndex;
use rspace_plus_plus::rspace::merger::merging_logic::{conflict_reason, conflicts};
use support::coverage::coverage;
use support::family_programs::{
    kit_deploys, reference_agent_creation, with_kit_names, KindProfile, Profiles, KIT_NAMES,
};
use support::kind_kit::{
    assert_merge_row, assert_race_row, check_branch, check_event_coverage,
    check_merge_ordered_race, check_merge_persistent_waiter, check_merge_unordered_writes, expect,
    index_touches, labels, merge_rig, out, play_checked, Rig, SLOT_C, SLOT_D,
};
use support::merge::{index, touching, without_channels};
use support::native::{assert_reproduces, certify, footprint_channels, NativeChain, AMPLE_LIMIT};

// ─── Programs ──────────────────────────────────────────────────────────────────────────────────

/// The phlo limit of the deploys of the rows.
const LIMIT: u64 = AMPLE_LIMIT;

/// The public channel of the names that the branches of the own-spaces row make.
const OWN: &str = "rrs-p9-own";

/// The public channel of the names that a `new` inside `use` makes.
const MINTED: &str = "rrs-p9-minted";

/// The families of the rows of the disciplines, with the HashMap outer store. Changed by
/// decision 146: the profiles give them. The families whose discipline uses no counter come
/// first, then the ordered families, each group in the order of the discipline rows.
fn discipline_rows() -> Vec<KindProfile> {
    let (ordered, unordered): (Vec<KindProfile>, Vec<KindProfile>) = Profiles::built_in()
        .on_store("hashmap")
        .into_iter()
        .partition(|profile| profile.discipline.ordered);
    unordered.into_iter().chain(ordered).collect()
}

// The rig, its rows and the checks of a deploy moved to `support::kind_kit` (decision 146), so a
// kind runs the merge rows with one line.

// ─── The rows of the disciplines ───────────────────────────────────────────────────────────────

/// Both branches write the empty slot `d` of a bag, a set or a VectorDB space. The families use
/// no counter, so the branches merge, and the merged root is the root of both serial orders.
/// Block 3 takes the records of both branches. The two members of the set are equal, so the
/// set holds one class: its first take retires both members, and its second take waits.
/// Changed by decision 146: the kind kit holds the row
/// (`kind_kit::check_merge_unordered_writes`).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn space_cross_block_merge_unordered_writes() {
    for profile in discipline_rows()
        .iter()
        .filter(|profile| !profile.discipline.ordered)
    {
        check_merge_unordered_writes(profile).await;
    }
}

/// Both branches write the empty slot `d` of a queue, a stack, a cell or a priority queue. Each
/// write bumps the counter of `d`, so the branches race on it (M-1). In a second pair, the left
/// branch takes its own record after the write, which changes no record of the pre-state, and the
/// branches still race on the counter. Without the counter events, both pairs merge. Changed by
/// decision 146: the kind kit holds the row (`kind_kit::check_merge_ordered_race`).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn space_cross_block_merge_ordered_operations_race_on_the_counter() {
    for profile in discipline_rows()
        .iter()
        .filter(|profile| profile.discipline.ordered)
    {
        check_merge_ordered_race(profile).await;
    }
}

/// Both branches fire the persistent waiter of block 1 on `b`. The fire of an ordered family
/// bumps the counter of `b` (decision 31), so the branches race on it. An unordered family has no
/// counter, and a persistent waiter stays, so the branches merge, and block 3 fires the waiter
/// again. Changed by decision 146: the kind kit holds the row
/// (`kind_kit::check_merge_persistent_waiter`).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn space_cross_block_merge_persistent_waiter_fired_on_both_branches() {
    for profile in &discipline_rows() {
        check_merge_persistent_waiter(profile).await;
    }
}

/// Both branches fire the linear waiter of block 1 on `c`, so both consume it, and the branches
/// race on it in merge check #1, as two fires of one waiting continuation of a host channel do.
/// An ordered family also races on the counter of `c`. Block 3 sends again on `c` on the root of
/// the left branch, where the waiter is gone.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn space_cross_block_merge_linear_waiter_fired_on_both_branches() {
    for profile in &discipline_rows() {
        let discipline = profile.discipline;
        let label = format!("rrs-p9-linear-{}", discipline.name);
        let mut rig = merge_rig(profile, &label).await;
        let left_body = format!("c!({})", discipline.values[0]);
        let right_body = format!("c!({})", discipline.values[1]);
        let mut expected = BTreeSet::from([rig.data(0, SLOT_C)]);
        if discipline.ordered {
            expected.insert(rig.counter(0, SLOT_C));
        }
        let (left, right) = assert_race_row(
            &mut rig,
            (&left_body, &right_body),
            expected,
            &[],
            &right_body,
            &label,
        )
        .await;
        for (branch, side) in [(&left, "left"), (&right, "right")] {
            check_branch(
                &rig,
                branch,
                SLOT_C,
                discipline.ordered,
                &format!("{label}-{side}"),
            );
            assert_eq!(
                labels(branch),
                expect(&["once"]),
                "{label}-{side}: the waiter fires"
            );
        }
    }
}

// ─── The rows of the outer stores ──────────────────────────────────────────────────────────────

/// Both branches run `new` inside `use` of one Array or Vector space. Each allocation takes the
/// allocator `A(sid)`, so the branches race on it. Block 1 drew the indices 0 to 3, so each
/// branch makes the index name 4. Without the allocator events, the branches merge.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn space_cross_block_merge_new_in_use_races_on_the_allocator() {
    let body = format!(
        "new out in {{ use space {{ new n in {{ out!(*n) }} }} | for (@n <- out) {{ @\"{MINTED}\"!(n) }} }}"
    );
    for (store, urn, ctor) in [
        ("array", "rho:space:array:queue", r#""default"; size=8"#),
        ("vector", "rho:space:vector:queue", r#""default""#),
    ] {
        let label = format!("rrs-p9-allocator-{store}");
        let mut rig = Rig::new(&label, &[(urn, ctor)], "").await;
        let allocator = rig.allocator(0);
        let (left, right) = assert_race_row(
            &mut rig,
            (&body, &body),
            BTreeSet::from([allocator.clone()]),
            std::slice::from_ref(&allocator),
            &body,
            &label,
        )
        .await;
        let fourth = allocator::index_name(rig.spaces[0].0, 4);
        for (branch, side) in [(&left, "left"), (&right, "right")] {
            assert!(
                touching(&branch.log, &allocator) > 0,
                "{label}-{side}: the log touches the allocator"
            );
            assert!(
                index_touches(&rig.index(&branch.log), &allocator),
                "{label}-{side}: the merge index holds the allocation"
            );
            rig.chain.reset(&branch.root).await;
            assert_eq!(
                rig.chain.values(MINTED).await,
                vec![vec![fourth.clone()]],
                "{label}-{side}: the branch makes the index name 4"
            );
        }
    }
}

/// The branches write the names `a` and `b` of one PathMap space. Each write bumps the space
/// token `S(sid)`, so the branches race on it, as the P5 rig shows in the legacy model. Without
/// the token events, the branches merge.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn space_cross_block_merge_pathmap_writes_race_on_the_token() {
    let label = "rrs-p9-pathmap-token";
    let mut rig = Rig::new(
        label,
        &[("rho:space:pathmap:bag", r#""default""#)],
        "a!(10)",
    )
    .await;
    let token = rig.token(0);
    let (left, right) = assert_race_row(
        &mut rig,
        ("a!(1)", "b!(2)"),
        BTreeSet::from([token.clone()]),
        std::slice::from_ref(&token),
        &format!("for (@x <- a) {{ {} }}", out("take", "x")),
        label,
    )
    .await;
    for (branch, side) in [(&left, "left"), (&right, "right")] {
        assert!(
            touching(&branch.log, &token) > 0,
            "{label}-{side}: the log touches the token"
        );
        assert!(
            index_touches(&rig.index(&branch.log), &token),
            "{label}-{side}: the merge index holds the token events"
        );
    }
}

/// Each branch writes the slot `d` of another queue space of block 1. The branches touch two
/// counters, so they merge, and the merged root is the root of both serial orders. Block 3
/// takes both records.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn space_cross_block_merge_distinct_spaces() {
    let label = "rrs-p9-distinct-spaces";
    let queue = ("rho:space:hashmap:queue", r#""default""#);
    let mut rig = Rig::new(label, &[queue, queue], "").await;
    let block3 = format!(
        "for (@x <- d) {{ {} }} | for (@y <- d2) {{ {} }}",
        out("first", "x"),
        out("second", "y")
    );
    let (left, right) = assert_merge_row(
        &mut rig,
        ("d!(1)", "d2!(2)"),
        &block3,
        &["first", "second"],
        label,
    )
    .await;
    assert!(
        touching(&left.log, &rig.counter(0, SLOT_D)) > 0
            && touching(&left.log, &rig.counter(1, SLOT_D)) == 0,
        "{label}: the left branch touches the counter of its own space only"
    );
    assert!(
        touching(&right.log, &rig.counter(1, SLOT_D)) > 0
            && touching(&right.log, &rig.counter(0, SLOT_D)) == 0,
        "{label}: the right branch touches the counter of its own space only"
    );
}

/// Each branch creates a queue space, writes one of its names, and publishes the name. The two
/// spaces have distinct ids, because the random states of the branches differ, so the branches
/// merge, and the merged root is the root of both serial orders. Block 3 takes the record of
/// each published name.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn space_cross_block_merge_own_spaces() {
    let label = "rrs-p9-own-spaces";
    let mut rig = Rig::new(label, &[("rho:space:hashmap:queue", r#""default""#)], "").await;
    let body = format!(
        r#"new factory(`rho:space:hashmap:queue`) in {{
  for (s <- factory!?("default")) {{
    for (n <- s!?("gensym")) {{ n!(1) | @"{OWN}"!(*n) }}
  }}
}}"#
    );
    let block3 = format!(
        "for (n <= @\"{OWN}\") {{ for (@x <- n) {{ {} }} }}",
        out("take", "x")
    );
    let (left, right) =
        assert_merge_row(&mut rig, (&body, &body), &block3, &["take", "take"], label).await;
    for counter in rig.counters() {
        assert_eq!(
            touching(&left.log, &counter) + touching(&right.log, &counter),
            0,
            "{label}: the branches touch no counter of block 1"
        );
    }
}

// ─── The row of the reference agent ────────────────────────────────────────────────────────────

// The reference agent, its kit names and `with_kit_names` moved to `support::family_programs`
// (P9 step 3), so the P9 suites share them.

/// Both branches call the reference agent of block 1 with a send on `x`. The agent keeps its
/// messages in a state cell, an ordinary channel that each call consumes and produces again, so
/// the branches race on it in merge check #1, as two calls of a contract with a state cell do.
/// No conflict channel is a Reified channel. Block 3 takes the message of the left branch.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn space_cross_block_merge_agent_calls_race_on_its_state() {
    let label = "rrs-p9-agent";
    let mut chain = NativeChain::new().await;
    play_checked(
        &mut chain,
        &reference_agent_creation(),
        &format!("{label}-creation"),
        LIMIT,
    )
    .await;
    let root = play_checked(&mut chain, KIT_NAMES, &format!("{label}-names"), LIMIT)
        .await
        .root;
    let mut branches = Vec::with_capacity(2);
    for (side, value) in [("left", 1), ("right", 2)] {
        chain.reset(&root).await;
        let term = with_kit_names(&format!("@x!({value})"));
        branches.push(play_checked(&mut chain, &term, &format!("{label}-{side}"), LIMIT).await);
    }
    let history = chain.history();
    let indices: Vec<EventLogIndex> = branches
        .iter()
        .map(|branch| index(&history, &root, &branch.log))
        .collect();
    let raced: BTreeSet<Blake2b256Hash> =
        conflicts(&indices[0], &indices[1]).0.into_iter().collect();
    assert!(!raced.is_empty(), "{label}: two calls of the agent race");
    let reason = conflict_reason(&indices[0], &indices[1]);
    assert!(
        reason
            .as_deref()
            .is_some_and(|reason| reason.starts_with("racesForSameIOEvent")),
        "{label}: merge check #1 finds the race: {reason:?}"
    );
    let mut channels: HashMap<Blake2b256Hash, Par> = HashMap::new();
    for branch in &branches {
        let journal = branch
            .result
            .native_operation_recording
            .as_ref()
            .expect("native play records its operations");
        for row in journal.iter() {
            for channel in footprint_channels(row) {
                channels.insert(hash(&channel), channel);
            }
        }
    }
    for conflict in &raced {
        let channel = channels
            .get(conflict)
            .unwrap_or_else(|| panic!("{label}: a conflict channel is in no footprint"));
        assert!(
            namespace::reified_id_of(channel).is_none(),
            "{label}: the race is on a Reified channel: {channel:?}"
        );
    }
    chain.reset(&branches[0].root).await;
    let block3 = with_kit_names(&format!("for (@v <- @x) {{ {} }}", out("took", "v")));
    let played = play_checked(&mut chain, &block3, &format!("{label}-block3"), LIMIT).await;
    assert_eq!(
        labels(&played),
        expect(&["took"]),
        "{label}: block 3 takes the message"
    );
    let certification = certify(&played, &block3, LIMIT).await;
    assert_reproduces(&format!("{label}-block3"), &played, &certification);
}

// ─── Event coverage (A4) ───────────────────────────────────────────────────────────────────────

// The programs of the unit families come from the profiles of `support::family_programs`
// (decision 146), so the P9 suites share them.

/// The merge of the log of each deploy over its pre-state gives its post-state (A4): the 24
/// family programs with the qualifiers `default` and `temp`, the six HashSet families with
/// `seq`, the stored families of P7 across two deploys, and the conformance kit of the
/// reference agent. Peeks are in the family programs and in each deploy that reads a stash.
/// The roots of the merge trace of the specification (section 11, Determinism): R1, the left
/// branch, the right branch and the merge.
const MERGE_TRACE_ROOTS: [&str; 4] = [
    "23f3bef617558e0271677109023fc2eb3d9b8f16cc4270459ab9e88d095d2300",
    "3b2074213e0ee26f24c049990ebd9c5401e7291029eeb4f464b6356a043bcc01",
    "4b0df8853f40f33b839884bcaed13ce209f78452d32b2380cf2ddd04ddf24c1d",
    "c74fc252fbb9692596c7cd0bd9667971b6eca981dccbd31eb02d82f5bd1c5413",
];

/// The merge trace of the specification (section 11, Determinism). Block 1 creates a bag space
/// and draws the names `a` to `d` from it, and the chain checkpoints R1. Two branches each store
/// one record on `d` from R1. They do not conflict, and the merged root is the root of both
/// serial orders. The test pins the four roots that the specification records, so a change of
/// one of them changes the trace of the specification too.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn space_determinism_merge_trace_roots_are_pinned() {
    let mut rig = Rig::new(
        "rrs-spec-merge",
        &[("rho:space:hashmap:bag", r#""default""#)],
        "",
    )
    .await;
    let (left_body, left_label) = ("d!(1)", "rrs-spec-merge-left");
    let (right_body, right_label) = ("d!(2)", "rrs-spec-merge-right");
    let left = rig.branch(left_body, left_label).await;
    let right = rig.branch(right_body, right_label).await;
    assert!(
        rig.conflicts(&left.log, &right.log).is_empty(),
        "the branches of the merge trace conflict: {:?}",
        rig.reason(&left.log, &right.log)
    );
    let merged = rig.merged(&left, &right);
    let serial = rig
        .serial(&[(left_body, left_label), (right_body, right_label)])
        .await;
    let reversed = rig
        .serial(&[(right_body, right_label), (left_body, left_label)])
        .await;
    assert_eq!(merged, serial, "the merge is the serial state");
    assert_eq!(merged, reversed, "the merge is the reversed serial state");
    let roots = [&rig.root, &left.root, &right.root, &merged].map(|root| hex::encode(root.bytes()));
    assert_eq!(
        roots, MERGE_TRACE_ROOTS,
        "the roots of the merge trace of specification section 11"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn space_event_coverage_debug_assert() {
    // Changed by decision 146: the kind kit holds the check of one family program
    // (`kind_kit::check_event_coverage`), and the profiles give the families.
    let profiles = Profiles::built_in();
    for qualifier in [SpaceQualifier::Default, SpaceQualifier::Temp] {
        for profile in profiles.plain() {
            check_event_coverage(&profile, qualifier).await;
        }
    }
    for profile in profiles.units() {
        check_event_coverage(&profile, SpaceQualifier::Seq).await;
    }
    let mut chain = NativeChain::new().await;
    for family in profiles.stored() {
        play_checked(
            &mut chain,
            &family.creation(),
            &format!("stored-{}-creation", family.label),
            LIMIT,
        )
        .await;
        play_checked(
            &mut chain,
            &family.touching(),
            &format!("stored-{}-touch", family.label),
            LIMIT,
        )
        .await;
    }
    let mut chain = NativeChain::new().await;
    let kit = kit_deploys();
    for (step, term) in kit.iter().enumerate() {
        play_checked(&mut chain, term, &format!("kit-step-{step}"), LIMIT).await;
    }
}

/// The negative control of the coverage check: a branch log without its counter events, or
/// without its token events. The merge of the log over the pre-state then misses the change of
/// the dropped channel, so the reproduction fails, and the diagnostic names the channel.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn space_event_coverage_names_dropped_channels() {
    let queue = discipline_rows()
        .into_iter()
        .find(|profile| profile.discipline.name == "queue")
        .expect("the queue family");
    let label = "rrs-p9-coverage-queue";
    let mut rig = merge_rig(&queue, label).await;
    let branch = rig.branch("d!(1)", &format!("{label}-branch")).await;
    let counter = rig.counter(0, SLOT_D);
    let label = "rrs-p9-coverage-pathmap";
    let mut pathmap = Rig::new(
        label,
        &[("rho:space:pathmap:bag", r#""default""#)],
        "a!(10)",
    )
    .await;
    let write = pathmap.branch("a!(1)", &format!("{label}-branch")).await;
    let token = pathmap.token(0);
    for (rig, branch, dropped, what) in [
        (&rig, &branch, counter, "the counter"),
        (&pathmap, &write, token, "the token"),
    ] {
        let stripped = without_channels(&branch.log, std::slice::from_ref(&dropped));
        assert!(
            stripped.len() < branch.log.len(),
            "the control drops the events of {what}"
        );
        let outcome = coverage(
            &rig.chain.history(),
            &branch.pre_root,
            &branch.root,
            &stripped,
            &branch.snapshot_keys,
        );
        assert!(
            !outcome.reproduced,
            "the log without the events of {what} does not reproduce the post-state"
        );
        assert!(
            outcome.uncovered.data.contains(&dropped),
            "the diagnostic names {what}: {:?}",
            outcome.uncovered
        );
    }
}
