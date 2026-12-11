//! The scope of the deploy-end volatile sweep of P7 (consensus checklist item 20, design v3 VR-5).
//!
//! The sweep removes only the records of the volatile channels of the deploy. Ordinary channels
//! keep every record and every waiting continuation. Every deploy plays and certifies through
//! rigged replay (`support::certify`).
//!
//! Changed by the base change to ca-canary (owner ruling B10): the sweep is the data-only sweep
//! of ca-canary. The waiting continuations and the join entries of a `temp` space stay in the
//! post-state. So a deploy with a `temp` space that ends with a waiter reaches another root than
//! the same deploy without the space.
//!
//! | Test | Property |
//! |---|---|
//! | `reified_volatile_sweep_skips_ordinary_channels` | A deploy with ordinary records, a persistent record, a persistent waiter and a `temp` space with records and a waiter leaves the ordinary channels as the same deploy without the space does. The waiter of the `temp` space stays, so the root differs. The control with `default` leaves durable space state, so its root differs too. |

#[path = "support/mod.rs"]
mod support;

use models::rust::utils::new_gstring_par;
use rspace_plus_plus::rspace::hashing::stable_hash_provider::{hash, hash_from_vec};
use support::certify::{assert_reproduces, certify, fresh_play, Played, AMPLE_LIMIT};

/// The ordinary part of each deploy: a record, a persistent record and a persistent waiter on
/// public channels. The terms of the part come first in the evaluation order of the deploy, so
/// their random states do not depend on the rest of the deploy.
const ORDINARY: &str = r#"@"rrs-p7-ordinary"!(1) | @"rrs-p7-ordinary"!!(2) |
for (@x <= @"rrs-p7-ordinary-wait") { Nil }"#;

/// A deploy of the ordinary part and a space of the qualifier `qualifier` whose collection keeps
/// two records and a waiter at the end of the deploy.
fn with_space(qualifier: &str) -> String {
    format!(
        r#"{ORDINARY} |
new factory(`rho:space:hashmap:bag`) in {{
  for (space <- factory!?("{qualifier}")) {{
    use space {{ new x in {{ x!(1) | x!(2) | for (@"never" <- x) {{ Nil }} }} }}
  }}
}}"#
    )
}

/// The same deploy without the space: the factory binder stays, so the ordinary terms keep
/// their positions in the evaluation order.
fn without_space() -> String { format!("{ORDINARY} |\nnew factory in {{ Nil }}") }

/// Plays `term` and certifies it.
async fn play_and_certify(label: &str, term: &str) -> Played {
    let played = fresh_play(term, AMPLE_LIMIT).await;
    assert!(
        played.result.errors.is_empty(),
        "{label}: {:?}",
        played.result.errors
    );
    assert!(
        played.residue.is_empty(),
        "{label}: the sweep leaves no volatile record: {:?}",
        played.residue
    );
    let certification = certify(&played, term, AMPLE_LIMIT).await;
    assert_reproduces(label, &played, &certification);
    played
}

/// The stored records of the ordinary record channel and the stored waiters of the ordinary
/// waiter channel in the post-state of `played`, as their stored bytes.
fn ordinary_state(played: &Played) -> [Vec<Vec<u8>>; 2] {
    let reader = played
        .history
        .get_history_reader(&played.root)
        .expect("read the post-state");
    let records = new_gstring_par("rrs-p7-ordinary".to_string(), Vec::new(), false);
    let waiter = new_gstring_par("rrs-p7-ordinary-wait".to_string(), Vec::new(), false);
    [
        reader
            .get_data_proj_binary(&hash(&records))
            .expect("read the ordinary records"),
        reader
            .get_continuations_proj_binary(&hash_from_vec(&vec![waiter]))
            .expect("read the ordinary waiter"),
    ]
}

/// The `temp` deploy leaves the ordinary channels as the deploy without the space does. The
/// `default` control keeps durable space state and reaches another root.
///
/// Changed by the base change to ca-canary (owner ruling B10): the data-only sweep keeps the
/// waiter of the `temp` collection and its join entry, so the `temp` deploy reaches another
/// root than the deploy without the space.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reified_volatile_sweep_skips_ordinary_channels() {
    let plain = play_and_certify("without a space", &without_space()).await;
    let ordinary = ordinary_state(&plain);
    assert_eq!(
        ordinary.iter().map(Vec::len).collect::<Vec<_>>(),
        vec![2, 1],
        "the ordinary part stores two records and one waiter"
    );
    let ephemeral = play_and_certify("temp space", &with_space("temp")).await;
    assert!(ephemeral.durable.is_empty(), "{:?}", ephemeral.durable);
    assert_eq!(
        ordinary_state(&ephemeral),
        ordinary,
        "the sweep leaves the ordinary channels of the deploy without the space"
    );
    assert_ne!(
        ephemeral.root, plain.root,
        "the waiter of the temp space stays in the post-state"
    );
    let durable = play_and_certify("default space", &with_space("default")).await;
    assert!(
        !durable.durable.is_empty(),
        "the control keeps durable space state"
    );
    assert_eq!(ordinary_state(&durable), ordinary);
    assert_ne!(durable.root, plain.root, "the control reaches another root");
    assert_ne!(
        durable.root, ephemeral.root,
        "the control keeps the records of its space"
    );
}
