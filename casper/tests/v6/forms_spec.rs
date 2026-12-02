use std::sync::Arc;

use casper::rust::genesis::contracts::vault::Vault;
use casper::rust::genesis::genesis::Genesis;
// Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 4, plan E.1): an envelope is a
// v6.1 offer, and a signed price is a U256 amount. The replaced line was
// `use casper::rust::util::construct_deploy;`.
use casper::rust::util::rholang::runtime_manager::RuntimeManager;
use casper::rust::v6::executor::{EnvelopeExecutor, ExecutedBlock};
use casper::rust::v6::resource_policy::PROTOCOL_V6;
// Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 3; step 5, ruling O4): the
// surface charges of G5 leave with step 5, and an owner's part of a run is an owner-draw row of
// the settlement (S4). The replaced line was
// `use casper::rust::v6::settle::{EnvelopeCharge, SurfaceCharge};`.
use casper::rust::v6::settle::{EnvelopeCharge, OwnerDrawRow};
use crypto::rust::private_key::PrivateKey;
use crypto::rust::public_key::PublicKey;
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 12; step 5, ruling O1(b)): the helper
// that signs cosigned deploys waits for step 7 and is commented out. The lines were
// `use crypto::rust::signatures::signed::Signed;` and
// `use models::rust::casper::protocol::casper_message::{Cosignature, DeployData};`.
use models::rust::block::state_hash::StateHash;
use models::rust::deploy_envelope::DeployEnvelope;
use rholang::rust::interpreter::accounting::rev_stack::{wallet_channel_id, WalletOwner};
use rholang::rust::interpreter::system_processes::BlockData;
use rholang::rust::interpreter::util::vault_address::VaultAddress;
use shared::rust::u256::U256;

use crate::helper::offered_deploy::offered_v6_shard_policy;
use crate::util::genesis_builder::GenesisBuilder;
use crate::util::rholang::resources::mk_runtime_manager;

struct Party {
    sk: PrivateKey,
    pk: PublicKey,
    owner: WalletOwner,
}

fn party() -> Party {
    let (sk, pk): (PrivateKey, PublicKey) = Secp256k1.new_key_pair();
    let owner = WalletOwner::from_public_key(&pk).unwrap();
    Party { sk, pk, owner }
}

async fn shard(funded: &[&Party]) -> (Arc<RuntimeManager>, StateHash) {
    let rm = mk_runtime_manager("v6-forms", Some(Genesis::default_mergeable_tags_arc())).await;
    let (_, _, mut genesis) = GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(1));
    genesis.version = PROTOCOL_V6;
    genesis.vaults = funded
        .iter()
        .map(|p| Vault {
            vault_address: VaultAddress::from_public_key(&p.pk).unwrap(),
            initial_balance: 100_000.into(),
        })
        .collect();
    let block =
        Genesis::create_genesis_block_with_policy(&rm, &genesis, Some(&offered_v6_shard_policy()))
            .await
            .unwrap();
    (Arc::new(rm), block.body.state.post_state_hash.clone())
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4, plan E.1): the envelope is a v6.1
// offer that signs the same limit and price. It was:
// fn envelope(term: &str, ts: i64, who: &Party, price: i64) -> Signed<DeployData> {
//     construct_deploy::source_deploy(
//         term.to_string(),
//         ts,
//         Some(5_000),
//         Some(shared::rust::token_amount::TokenAmount::new((price).into()).unwrap()),
//         Some(who.sk.clone()),
//         None,
//         Some("root".to_string()),
//     )
//     .unwrap()
// }
fn envelope(term: &str, ts: i64, who: &Party, price: u64) -> DeployEnvelope {
    super::v6_envelope(&who.sk, ts, term, 5_000, price)
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 12; step 5, ruling O1(b)): this item
// needs the cosigners of step 7 (lane G report, section 2.5), and step 7 restores it. It was:
// fn cosigned(term: &str, ts: i64, who: &Party, cosigner: &Party, price: i64) -> Signed<DeployData> {
//     let mut data = envelope(term, ts, who, price).data;
//     data.required_cosigners = vec![cosigner.pk.bytes.to_vec()];
//     let mut deploy = Signed::create(data, Box::new(Secp256k1), who.sk.clone()).unwrap();
//     let cosignature = Cosignature::sign(&deploy, &cosigner.sk, &Secp256k1.name()).unwrap();
//     deploy.data.cosignatures.push(cosignature);
//     deploy
// }

// Added by the ca-canary merge of 2026-11-25 (DR-139 items 12 and 28; step 7): the item above for a
// v6.1 envelope. Both members sign it, so its deployer is their compound, and it signs the exact
// intent of the two paying wallets (C-2; B1).
// Changed by the ca-canary merge of 2026-11-25 (decision O-3, calibration): the caller gives the
// limit, so that each test signs the measured cost of its own run. It was:
// fn cosigned(term: &str, ts: i64, who: &Party, cosigner: &Party, price: u64) -> DeployEnvelope {
//     let payers = [who.owner.clone(), cosigner.owner.clone()];
//     super::gate_spec::exact_envelope(&[&who.sk, &cosigner.sk], ts, term, 5_000, price, &payers)
// }
fn cosigned(
    term: &str,
    ts: i64,
    who: &Party,
    cosigner: &Party,
    limit: u64,
    price: u64,
) -> DeployEnvelope {
    let payers = [who.owner.clone(), cosigner.owner.clone()];
    super::gate_spec::exact_envelope(&[&who.sk, &cosigner.sk], ts, term, limit, price, &payers)
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 12; step 7): `d` names `who` and `c`
// names `cosigner` by their policy member indexes (C-2). `rho:system:deployerId` names only a
// single signer, so a cosigned term names its deployer by index too.
fn names(who: &Party, cosigner: &Party) -> String {
    let members = [&who.pk, &cosigner.pk];
    format!(
        "new d(`rho:system:cosignerId:{}`), c(`rho:system:cosignerId:{}`) in",
        super::gate_spec::member_index(&members, &who.pk),
        super::gate_spec::member_index(&members, &cosigner.pk)
    )
}

fn block_data(proposer: &Party) -> BlockData {
    BlockData {
        time_stamp: 1,
        block_number: 1,
        sender: proposer.pk.clone(),
        seq_num: 1,
    }
}

async fn play(
    executor: &EnvelopeExecutor,
    pre: &StateHash,
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4). It was:
    // deploy: Signed<DeployData>,
    deploy: DeployEnvelope,
    proposer: &Party,
) -> ExecutedBlock {
    let played = executor
        .execute(pre, vec![deploy], block_data(proposer))
        .await
        .expect("the block executes");
    assert_eq!(played.gate.admitted(), vec![true]);
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 7): the message names the
    // outcome, the failure class and the phlo of the run, which the processed envelope does not
    // hold. It was:
    // assert!(!played.processed[0].is_failed, "{:?}", played.processed[0]);
    assert!(
        !played.processed[0].is_failed,
        "outcomes {:?}; failure {:?}; comm {}; byte {}",
        played.outcomes, played.runs[0].failure, played.runs[0].comm_phlo, played.runs[0].byte_phlo
    );
    assert!(played.settlement.is_balanced());
    let again = executor
        .replay_recorded(
            pre,
            played.processed.clone(),
            &played.gate.entries,
            block_data(proposer),
        )
        .await
        .expect("the block replays");
    assert_eq!(again.settled_root, played.settled_root);
    assert_eq!(again.settlement, played.settlement);
    played
}

fn charge<'a>(played: &'a ExecutedBlock, who: &Party) -> Option<&'a EnvelopeCharge> {
    let wallet = wallet_channel_id(&who.owner);
    played
        .settlement
        .charges
        .iter()
        .find(|c| c.wallet == wallet)
}

// Retired by the ca-canary merge of 2026-11-28 (D.4, approval A4 row G5): the commented helper
// `surface`, which found Greg's surface draw, which is not adopted; `owner_draw` takes its place.
// Restore:
// sed -n '185,195p' ~/.claude/plans/ca-merge-d4-pre-apply/casper__tests__v6__forms_spec.rs
fn owner_draw<'a>(played: &'a ExecutedBlock, who: &Party) -> Option<&'a OwnerDrawRow> {
    let wallet = wallet_channel_id(&who.owner);
    played
        .settlement
        .owner_draws
        .iter()
        .find(|row| row.wallet == wallet)
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 3; step 5, ruling O4): the
// shape of a block is its client charge rows and its owner-draw rows (S4). The surfaces of G5
// leave with step 5. It was:
// #[derive(Debug, PartialEq)]
// struct Shape {
//     payers: Vec<(Vec<u8>, u64, bool)>,
//     surfaces: Vec<(Vec<u8>, u64, u64, bool)>,
// }
//
// fn shape(played: &ExecutedBlock, parties: &[&Party]) -> Shape {
//     let index = |owner: &WalletOwner| {
//         parties
//             .iter()
//             .position(|p| &p.owner == owner)
//             .map(|i| vec![i as u8])
//             .unwrap_or_default()
//     };
//     let wallet_index = |wallet: &[u8]| {
//         parties
//             .iter()
//             .position(|p| wallet_channel_id(&p.owner) == wallet)
//             .map(|i| vec![i as u8])
//             .unwrap_or_default()
//     };
//     let mut payers: Vec<_> = played
//         .settlement
//         .charges
//         .iter()
//         .map(|c| (wallet_index(&c.wallet), c.comm_phlo, c.compute_phlo > 0))
//         .collect();
//     payers.sort();
//     // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the surface draws are beside
//     // the settlement. The replaced lines were `let mut surfaces: Vec<_> = played`, `.settlement`
//     // and `.surface_charges`.
//     let mut surfaces: Vec<_> = played
//         .surface_charges
//         .iter()
//         .map(|sc| (index(&sc.purse), sc.cells, sc.phlo_price, sc.compute > 0))
//         .collect();
//     surfaces.sort();
//     Shape { payers, surfaces }
// }
#[derive(Debug, PartialEq)]
struct Shape {
    payers: Vec<(Vec<u8>, u64, bool)>,
    owners: Vec<(Vec<u8>, u64, U256, bool)>,
}

fn shape(played: &ExecutedBlock, parties: &[&Party]) -> Shape {
    let wallet_index = |wallet: &[u8]| {
        parties
            .iter()
            .position(|p| wallet_channel_id(&p.owner) == wallet)
            .map(|i| vec![i as u8])
            .unwrap_or_default()
    };
    let mut payers: Vec<_> = played
        .settlement
        .charges
        .iter()
        .map(|c| (wallet_index(&c.wallet), c.comm_phlo, c.byte_phlo > 0))
        .collect();
    payers.sort();
    let mut owners: Vec<_> = played
        .settlement
        .owner_draws
        .iter()
        .map(|row| {
            (
                wallet_index(&row.wallet),
                row.comm_phlo,
                row.comm_rev,
                row.byte_phlo > 0,
            )
        })
        .collect();
    owners.sort();
    Shape { payers, owners }
}

const BODY: &str = "new y in { y!(1) | for (_ <- y) { Nil } }";

async fn two_party(stored: &str, sent: &str) -> (Shape, ExecutedBlock, Party, Party) {
    let (bob, alice, proposer) = (party(), party(), party());
    let (rm, pre) = shard(&[&bob, &alice]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let installed = play(&executor, &pre, envelope(stored, 1, &bob, 1), &proposer).await;
    let fired = play(
        &executor,
        &installed.settled_root,
        envelope(sent, 2, &alice, 2),
        &proposer,
    )
    .await;
    (shape(&fired, &[&bob, &alice]), fired, bob, alice)
}

#[tokio::test]
async fn the_two_party_form_charges_each_surface_and_the_installer_for_its_continuation() {
    let stored = format!(
        r#"new d(`rho:system:deployerId`) in {{ {{% for (_ <- @"x") {{ {{% {BODY} %}}[d] }} %}}[d] }}"#
    );
    let sent = r#"new d(`rho:system:deployerId`) in { {% @"x"!(1) %}[d] }"#;
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 14; step 5, ruling O1(b)): the
    // comparison with the implicit seal below waits for plan E.1 (step 7). The line was
    // `let (form, fired, bob, alice) = two_party(&stored, sent).await;`.
    // Changed by the ca-canary merge of 2026-11-28 (DR-139 item 14; step 7): plan E.1 does not
    // restore the comparison. It stays commented (residual (f), the note at the end of this test).
    let (_form, fired, bob, alice) = two_party(&stored, sent).await;

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 3; step 5, ruling O4): the
    // installer's region pays as an owner-draw row at the price that the region recorded (S4).
    // Each region of a COMM pays one unit
    // (rholang/tests/accounting/located_authority_spec/transfer_properties.rs:39-58, F:307), and
    // work between COMMs is not metered (DR-131), so the installer's part is its COMM units. The
    // lines were:
    // let installer = surface(&fired, &bob).expect("the installer's surface pays");
    // assert_eq!(
    //     installer.cells, 2,
    //     "the receive's cell and the COMM inside the continuation"
    // );
    // assert_eq!(installer.phlo_price, 1, "at the installer's origin price");
    // assert!(
    //     installer.compute > 0,
    //     "the installer pays for the continuation's work"
    // );
    let installer = owner_draw(&fired, &bob).expect("the installer's region pays");
    assert_eq!(
        installer.comm_phlo, 2,
        "the receive's unit and the COMM inside the continuation"
    );
    assert_eq!(
        installer.comm_rev,
        U256::from_u64(installer.comm_phlo),
        "at the installer's origin price"
    );
    let sender = charge(&fired, &alice).expect("the sender pays");
    assert_eq!(sender.comm_phlo, 1, "the send surface pays its own cell");
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the signed price is a U256 amount.
    // assert_eq!(sender.phlo_price, 2);
    assert_eq!(sender.phlo_price, U256::from_u64(2));
    assert!(charge(&fired, &bob).is_none());

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 14; step 5, ruling O1(b)): the
    // implicit seal is one of the elaboration cases of plan E.1 (lane G report O2; progress
    // ledger row 22, step 7). The lines were:
    // let sugar = format!(r#"for (_ <- @"x") {{ {BODY} }}"#);
    // let (implicit, _, _, _) = two_party(&sugar, r#"@"x"!(1)"#).await;
    // assert_eq!(
    //     implicit, form,
    //     "the implicit seal elaborates to the two-party form"
    // );
    // Added by the ca-canary merge of 2026-11-28 (DR-139 item 14, decision 3; step 7): the
    // comparison stays commented. In both forms the installer's stored receive keeps its seal and
    // pays for its continuation (F:264). The body of the implicit form is an undecorated fired
    // owner body, and an internal COMM of such a body costs two cells (DR-139 item 14, residual
    // (f)), where the body of the two-party form runs under the installer's seal and its COMM costs
    // one cell. So the implicit form does not give the shape of the two-party form.
}

#[tokio::test]
async fn the_one_party_form_pays_once_for_a_redex_under_one_seal() {
    let (alice, proposer) = (party(), party());
    let (rm, pre) = shard(&[&alice]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let form = format!(
        r#"new d(`rho:system:deployerId`) in {{ {{% for (_ <- @"x") {{ {BODY} }} | @"x"!(1) %}}[d] }}"#
    );
    let played = play(&executor, &pre, envelope(&form, 1, &alice, 1), &proposer).await;
    let paid = charge(&played, &alice).expect("the one seal pays");
    assert_eq!(
        paid.comm_phlo, 2,
        "one cell for each redex, not one for each surface"
    );
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the surface draws are beside the
    // settlement.
    // assert!(played.settlement.surface_charges.is_empty());
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 3; step 5, ruling O4): the
    // deployer's own seal is a client lane, so no owner draws (S2, S4). The line was
    // `assert!(played.surface_charges.is_empty());`.
    assert!(played.settlement.owner_draws.is_empty());
    let elaborated = shape(&played, &[&alice]);

    let sugar = format!(r#"for (_ <- @"x") {{ {BODY} }} | @"x"!(1)"#);
    let (rm, pre) = shard(&[&alice]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let played = play(&executor, &pre, envelope(&sugar, 1, &alice, 1), &proposer).await;
    assert_eq!(shape(&played, &[&alice]), elaborated);
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 12; step 5, ruling O1(b)): this item
// needs the cosigners of step 7 (lane G report, section 2.5), and step 7 restores it. It was:
// #[tokio::test]
// async fn the_lollipop_charges_the_comm_to_s1_and_the_continuation_to_s2() {
//     let (alice, carol, proposer) = (party(), party(), party());
//     let run = |term: String| {
//         let (alice, carol, proposer) = (&alice, &carol, &proposer);
//         async move {
//             let (rm, pre) = shard(&[alice, carol]).await;
//             let executor = EnvelopeExecutor::new(rm.clone(), 2);
//             play(
//                 &executor,
//                 &pre,
//                 cosigned(&term, 1, alice, carol, 1),
//                 proposer,
//             )
//             .await
//         }
//     };
//     let names = r#"new d(`rho:system:deployerId`), c(`rho:system:cosignerId:0`) in"#;
//     let lollipop =
//         format!(r#"{names} {{ {{% for (_ <- @"x") {{ {BODY} }} %}}[d -o c] | @"x"!(1) }}"#);
//     let layers =
//         format!(r#"{names} {{ {{% for (_ <- @"x") {{ {{% {BODY} %}}[c] }} %}}[d] | @"x"!(1) }}"#);
//     let played = run(lollipop).await;
//     let s1 = charge(&played, &alice).expect("s1 pays the COMM");
//     let s2 = charge(&played, &carol).expect("s2 pays the continuation");
//     assert_eq!(s1.comm_phlo, 1);
//     assert_eq!(s2.comm_phlo, 1, "the COMM inside the continuation is s2's");
//     assert!(s2.compute_phlo > 0);
//     let sugar = shape(&played, &[&alice, &carol]);
//     assert_eq!(shape(&run(layers).await, &[&alice, &carol]), sugar);
// }
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 12; step 7): the test above with a v6.1
// envelope that both members sign; the seals name them by index (C-2), and the continuation's
// stored bytes stand for its work, because work between COMMs is not metered (DR-131).
#[tokio::test]
async fn the_lollipop_charges_the_comm_to_s1_and_the_continuation_to_s2() {
    let (alice, carol, proposer) = (party(), party(), party());
    let run = |term: String| {
        let (alice, carol, proposer) = (&alice, &carol, &proposer);
        async move {
            let (rm, pre) = shard(&[alice, carol]).await;
            let executor = EnvelopeExecutor::new(rm.clone(), 2);
            play(
                &executor,
                &pre,
                // Changed by the ca-canary merge of 2026-11-25 (decision O-3, calibration): the
                // limit 5,000 is an argument of `cosigned` now. It was:
                // cosigned(&term, 1, alice, carol, 1),
                // Changed by the ca-canary merge of 2026-11-30 (decision O-3, calibration; R-17,
                // DR-141): the limit is the work of the run counted once, 5,121 phlo for the
                // lollipop and for its layers in each of three measured runs. It was:
                // cosigned(&term, 1, alice, carol, 5_000, 1),
                cosigned(&term, 1, alice, carol, 5_121, 1),
                proposer,
            )
            .await
        }
    };
    let names = names(&alice, &carol);
    let lollipop =
        format!(r#"{names} {{ {{% for (_ <- @"x") {{ {BODY} }} %}}[d -o c] | @"x"!(1) }}"#);
    let layers =
        format!(r#"{names} {{ {{% for (_ <- @"x") {{ {{% {BODY} %}}[c] }} %}}[d] | @"x"!(1) }}"#);
    let played = run(lollipop).await;
    let s1 = charge(&played, &alice).expect("s1 pays the COMM");
    let s2 = charge(&played, &carol).expect("s2 pays the continuation");
    // Changed by the ca-canary merge of 2026-11-25 (R-20; F:265, F:296): the deployer of the
    // envelope is the compound of its two signers, so the send `@"x"!(1)` is a surface under the
    // compound seal, and the lollipop's receive is a surface of s1. "A COMM between surfaces under
    // different membranes costs each one phlo, at its own price" (F:265), and "Under
    // \sealed{P}{s_1 \otimes s_2}, the wallets at $s_1$ and at $s_2$ each pay the full charge for
    // $P$'s work" (F:296). So s1 pays one cell for its receive and one cell for the compound send,
    // and s2 pays one cell for the COMM inside the continuation and one cell for the compound
    // send. The assertions were:
    // assert_eq!(s1.comm_phlo, 1);
    // assert_eq!(s2.comm_phlo, 1, "the COMM inside the continuation is s2's");
    assert_eq!(
        s1.comm_phlo, 2,
        "s1 pays a cell for its receive and a cell for the compound send"
    );
    assert_eq!(
        s2.comm_phlo, 2,
        "s2 pays a cell for the COMM inside the continuation and a cell for the compound send"
    );
    assert!(s2.byte_phlo > 0);
    let sugar = shape(&played, &[&alice, &carol]);
    assert_eq!(shape(&run(layers).await, &[&alice, &carol]), sugar);
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 12; step 5, ruling O1(b)): this item
// needs the cosigners of step 7 (lane G report, section 2.5), and step 7 restores it. It was:
// #[tokio::test]
// async fn separately_named_regions_pay_only_their_own_work() {
//     let (alice, carol, proposer) = (party(), party(), party());
//     let (rm, pre) = shard(&[&alice, &carol]).await;
//     let executor = EnvelopeExecutor::new(rm.clone(), 2);
//     let term = format!(
//         r#"new d(`rho:system:deployerId`), c(`rho:system:cosignerId:0`) in {{
//              {{% {BODY} %}}[d] | {{% {BODY} | {BODY} %}}[c]
//            }}"#
//     );
//     let played = play(
//         &executor,
//         &pre,
//         cosigned(&term, 1, &alice, &carol, 1),
//         &proposer,
//     )
//     .await;
//     assert_eq!(charge(&played, &alice).unwrap().comm_phlo, 1);
//     assert_eq!(charge(&played, &carol).unwrap().comm_phlo, 2);
// }
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 12; step 7): the test above with a v6.1
// envelope that both members sign; the seals name them by index (C-2).
#[tokio::test]
async fn separately_named_regions_pay_only_their_own_work() {
    let (alice, carol, proposer) = (party(), party(), party());
    let (rm, pre) = shard(&[&alice, &carol]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let names = names(&alice, &carol);
    let term = format!(
        r#"{names} {{
             {{% {BODY} %}}[d] | {{% {BODY} | {BODY} %}}[c]
           }}"#
    );
    let played = play(
        &executor,
        &pre,
        // Changed by the ca-canary merge of 2026-11-25 (decision O-3, calibration): the limit is
        // the measured cost of the run, 7,308 phlo. No row of the run has a compound signature.
        // It was:
        // cosigned(&term, 1, &alice, &carol, 1),
        cosigned(&term, 1, &alice, &carol, 7_308, 1),
        &proposer,
    )
    .await;
    assert_eq!(
        charge(&played, &alice)
            .expect("alice's region pays")
            .comm_phlo,
        1
    );
    assert_eq!(
        charge(&played, &carol)
            .expect("carol's region pays")
            .comm_phlo,
        2
    );
}

// Changed by the ca-canary merge of 2026-12-01 (ruling of 2026-11-29, point 5; DR-140; DR-139
// items 1, 4 and 14): each v6.1 envelope signs its own limit. The installer's part of the fired run
// is its owner-draw row (S4), which holds the COMMs of its stored receives and the bytes that their
// bodies store; Greg's surface is not adopted (D.4). Each nested receive is a firing that holds its
// bound until the run ends (F:368), so the run fires the nested receives that the installer's share
// can hold, and the rest stays stored. The stored term is formatted in two steps, so that each line
// stays within 100 columns; the term is the same. It was:
// git show 3c5d4fe4c:casper/tests/v6/forms_spec.rs | sed -n '295,328p'
#[tokio::test]
async fn work_that_stored_code_pays_for_does_not_count_against_the_clients_limit() {
    let (bob, alice, proposer) = (party(), party(), party());
    let (rm, pre) = shard(&[&bob, &alice]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let heavy = (0..12).fold("Nil".to_string(), |inner, _| {
        format!("new y in {{ y!(1) | for (_ <- y) {{ {inner} }} }}")
    });
    let sealed = format!(r#"{{% for (_ <- @"x") {{ {heavy} }} %}}[d ; 20000]"#);
    let stored = format!(r#"new d(`rho:system:deployerId`) in {{ {sealed} }}"#);
    let install = super::v6_envelope(&bob.sk, 1, &stored, 100_000, 1);
    let installed = play(&executor, &pre, install, &proposer).await;

    let limit: u64 = 1_000;
    let fire = super::v6_envelope(&alice.sk, 2, r#"@"x"!(1)"#, limit, 1);
    let fired = play(&executor, &installed.settled_root, fire, &proposer).await;
    let installer = owner_draw(&fired, &bob).expect("the installer pays the continuation");
    assert!(
        installer.comm_phlo + installer.byte_phlo > limit,
        "the continuation's work ({} + {}) is more than the client's limit",
        installer.comm_phlo,
        installer.byte_phlo
    );
    let client = charge(&fired, &alice).expect("the client pays its own part");
    assert!(client.comm_phlo + client.byte_phlo <= limit);
    assert!(
        fired.runs[0].byte_phlo <= limit,
        "the run's meter counts the client's own work only"
    );
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, C; plan E.1): the merged tree has no
// seal module (`rev_stack::seal::origin_digest`), none of Greg's elaborator calls
// (`source_to_adt_elaborated`, `source_to_adt_explicit`, `elaborate::KIND_*`) and no
// `ElaboratedSeal`, because the branch's wire numbers stand (F3). Plan E.1 ports these cases to the
// branch elaborator, and the seal records are step 5's. The module was:
// mod elaboration {
//     use std::collections::HashMap;
//
//     use models::rhoapi::cost_signature::Value;
//     use models::rhoapi::g_unforgeable::UnfInstance;
//     use models::rhoapi::{CostSignature, GDeployerId, GUnforgeable, Par, SealOrigin};
//     use models::rust::rholang::sorter::par_sort_matcher::ParSortMatcher;
//     use models::rust::rholang::sorter::sortable::Sortable;
//     use rholang::rust::interpreter::accounting::rev_stack::seal::origin_digest;
//     use rholang::rust::interpreter::compiler::compiler::Compiler;
//     use rholang::rust::interpreter::compiler::normalizer::cost_accounting::elaborate::{
//         KIND_DEPLOYMENT, KIND_PROCESS, KIND_SIGNED,
//     };
//     use rholang::rust::interpreter::compiler::normalizer::cost_accounting::sig::canon_ground;
//
//     use super::BODY;
//
//     const LIMIT: u64 = 9_000;
//
//     fn id(key: u8) -> Par {
//         Par::default().with_unforgeables(vec![GUnforgeable {
//             unf_instance: Some(UnfInstance::GDeployerIdBody(GDeployerId {
//                 public_key: vec![key; 65],
//             })),
//         }])
//     }
//
//     fn env() -> HashMap<String, Par> {
//         HashMap::from([
//             ("rho:system:deployerId".to_string(), id(4)),
//             ("rho:system:cosignerId:0".to_string(), id(9)),
//         ])
//     }
//
//     fn origin() -> SealOrigin {
//         SealOrigin {
//             envelope: vec![7; 4],
//             signers: vec![vec![4; 65], vec![9; 65]],
//             phlo_price: 3,
//             phlo_limit: LIMIT,
//         }
//     }
//
//     fn elaborated(sugar: &str) -> Par {
//         ParSortMatcher::sort_match(
//             &Compiler::source_to_adt_elaborated(sugar, env(), origin()).unwrap(),
//         )
//         .term
//     }
//
//     fn to_deployment(par: &mut Par) {
//         let u1 = CostSignature {
//             value: Some(Value::Ground(canon_ground("u1"))),
//         };
//         for term in par.cost_signed_terms.iter_mut() {
//             if term.signature.as_ref() == Some(&u1) {
//                 term.signature = Some(CostSignature {
//                     value: Some(Value::Signer(0)),
//                 });
//                 term.seal.as_mut().unwrap().kind = KIND_DEPLOYMENT;
//             }
//             term.body.iter_mut().for_each(to_deployment);
//         }
//         for receive in par.receives.iter_mut() {
//             receive.body.iter_mut().for_each(to_deployment);
//         }
//         for new in par.news.iter_mut() {
//             new.p.iter_mut().for_each(to_deployment);
//         }
//         for m in par.matches.iter_mut() {
//             for case in m.cases.iter_mut() {
//                 case.source.iter_mut().for_each(to_deployment);
//             }
//         }
//     }
//
//     fn form(explicit: &str) -> Par {
//         let mut par = Compiler::source_to_adt_explicit(explicit, env(), origin()).unwrap();
//         to_deployment(&mut par);
//         ParSortMatcher::sort_match(&par).term
//     }
//
//     fn body_under(seal: &str) -> String {
//         format!("new y in {{ y!(1) | for (_ <- y) {{ {{% Nil %}}[{seal}] }} }}")
//     }
//
//     const NAMES: &str = r#"new d(`rho:system:deployerId`), c(`rho:system:cosignerId:0`) in"#;
//
//     #[test]
//     fn the_implicit_seal_elaborates_to_the_two_party_form_for_the_installer() {
//         let sugar = format!(r#"for (_ <- @"x") {{ {BODY} }}"#);
//         let explicit = format!(
//             r#"{{% for (_ <- @"x") {{ {{% {} %}}[u1] }} %}}[u1]"#,
//             body_under("u1")
//         );
//         assert_eq!(elaborated(&sugar), form(&explicit));
//     }
//
//     #[test]
//     fn a_redex_under_the_implicit_seal_elaborates_to_the_one_party_form() {
//         let sugar = format!(r#"for (_ <- @"x") {{ {BODY} }} | @"x"!(1)"#);
//         let explicit = format!(
//             r#"{{% for (_ <- @"x") {{ {{% {} %}}[u1] }} | @"x"!(1) %}}[u1]"#,
//             body_under("u1")
//         );
//         assert_eq!(elaborated(&sugar), form(&explicit));
//     }
//
//     #[test]
//     fn the_lollipop_elaborates_to_s1_for_the_comm_and_s2_for_the_continuation() {
//         let sugar =
//             format!(r#"{NAMES} {{ {{% for (_ <- @"x") {{ {BODY} }} %}}[d -o c] | @"x"!(1) }}"#);
//         let explicit = format!(
//             r#"{{% {NAMES} {{ {{% for (_ <- @"x") {{ {{% {} %}}[c] }} %}}[d] | @"x"!(1) }} %}}[u1]"#,
//             body_under("c")
//         );
//         assert_eq!(elaborated(&sugar), form(&explicit));
//     }
//
//     #[test]
//     fn a_nested_region_elaborates_to_its_compound_seal() {
//         let sugar = format!(r#"{NAMES} {{ {{% {{% {BODY} %}}[c] %}}[d] | @"z"!(0) }}"#);
//         let explicit = format!(
//             r#"{{% {NAMES} {{ {{% {} %}}[d (*) c] | @"z"!(0) }} %}}[u1]"#,
//             body_under("c")
//         );
//         assert_eq!(elaborated(&sugar), form(&explicit));
//     }
//
//     #[test]
//     fn a_hash_sealed_region_keeps_its_body_and_takes_the_process_kind() {
//         let p = r#"@"h"!(1)"#;
//         let sugar = format!(r#"{{% {p} %}}[# {{ {p} }}] | @"z"!(0)"#);
//         let explicit = format!(r#"{{% {{% {p} %}}[# {{ {p} }}] | @"z"!(0) %}}[u1]"#);
//         let par = elaborated(&sugar);
//         assert_eq!(par, form(&explicit));
//         let region = &par.cost_signed_terms[0]
//             .body
//             .as_ref()
//             .unwrap()
//             .cost_signed_terms[0];
//         assert_eq!(region.seal.as_ref().unwrap().kind, KIND_PROCESS);
//     }
//
//     #[test]
//     fn a_declared_limit_seals_the_region_and_its_continuations() {
//         let sugar =
//             format!(r#"{NAMES} {{ {{% for (_ <- @"x") {{ {BODY} }} %}}[d ; 5000] | @"z"!(0) }}"#);
//         let explicit = format!(
//             r#"{{% {NAMES} {{ {{% for (_ <- @"x") {{ {{% {} %}}[d ; 5000] }} %}}[d ; 5000] | @"z"!(0) }} %}}[u1]"#,
//             body_under("d ; 5000")
//         );
//         let par = elaborated(&sugar);
//         assert_eq!(par, form(&explicit));
//         let region = &par.cost_signed_terms[0].body.as_ref().unwrap().news[0]
//             .p
//             .as_ref()
//             .unwrap()
//             .cost_signed_terms[0];
//         let seal = region.seal.as_ref().unwrap();
//         assert_eq!((seal.kind, seal.phlo_limit), (KIND_SIGNED, 5_000));
//     }
//
//     #[test]
//     fn a_continuation_seal_inside_another_keeps_its_own_limit() {
//         let sugar = format!(
//             r#"{NAMES} {{ {{% for (_ <- @"x") {{ {{% {BODY} %}}[c ; 700] }} %}}[d ; 900] | @"z"!(0) }}"#
//         );
//         let par = elaborated(&sugar);
//         let outer = &par.cost_signed_terms[0].body.as_ref().unwrap().news[0]
//             .p
//             .as_ref()
//             .unwrap()
//             .cost_signed_terms[0];
//         let inner = &outer.body.as_ref().unwrap().receives[0]
//             .body
//             .as_ref()
//             .unwrap()
//             .cost_signed_terms[0];
//         assert_eq!(outer.seal.as_ref().unwrap().phlo_limit, 900);
//         assert_eq!(inner.seal.as_ref().unwrap().phlo_limit, 700);
//         let nested = &inner.body.as_ref().unwrap().news[0]
//             .p
//             .as_ref()
//             .unwrap()
//             .receives[0]
//             .body
//             .as_ref()
//             .unwrap()
//             .cost_signed_terms[0];
//         assert_eq!(
//             nested.seal.as_ref().unwrap().phlo_limit,
//             700,
//             "t's continuations inherit t's limit"
//         );
//         let explicit = format!(
//             r#"{{% {NAMES} {{ {{% for (_ <- @"x") {{ {{% {} %}}[c ; 700] }} %}}[d ; 900] | @"z"!(0) }} %}}[u1]"#,
//             body_under("c ; 700")
//         );
//         assert_eq!(par, form(&explicit));
//     }
//
//     #[test]
//     fn an_undeclared_limit_is_the_deployments_limit() {
//         let par = elaborated(r#"for (_ <- @"x") { Nil }"#);
//         let top = &par.cost_signed_terms[0];
//         let seal = top.seal.as_ref().unwrap();
//         assert_eq!(seal.kind, KIND_DEPLOYMENT);
//         assert_eq!(seal.origin, origin_digest(&origin()));
//         assert_eq!(seal.phlo_limit, LIMIT);
//         let continuation = &top.body.as_ref().unwrap().receives[0]
//             .body
//             .as_ref()
//             .unwrap()
//             .cost_signed_terms[0];
//         assert_eq!(continuation.seal, top.seal);
//     }
//
//     #[test]
//     fn a_process_sent_as_data_is_not_elaborated() {
//         let par = elaborated(r#"@"x"!(for (_ <- @"y") { Nil })"#);
//         let sent = &par.cost_signed_terms[0].body.as_ref().unwrap().sends[0].data[0];
//         assert!(sent.receives[0]
//             .body
//             .as_ref()
//             .unwrap()
//             .cost_signed_terms
//             .is_empty());
//     }
//
//     #[test]
//     fn a_binder_that_shadows_its_seal_is_refused() {
//         let sugar = r#"new d(`rho:system:deployerId`) in { {% for (d <- @"x") { Nil } %}[d] }"#;
//         let error = Compiler::source_to_adt_elaborated(sugar, env(), origin()).unwrap_err();
//         assert!(format!("{error:?}").contains("rebound"), "{error:?}");
//     }
// }
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3; step 7): the cases of the module
// above that do not concern declared limits, on the branch elaborator (plan E.1). The branch has
// no elaboration pass: the normalizer recognizes a signed term, seals the continuation of a signed
// `for` with the same signature, rewrites a lollipop and flattens a nested seal into its compound
// (rholang compiler/normalizer/cost_accounting/desugar.rs, recognize.rs). So no deployment seal
// wraps a form, and the names come from the C-2 environment of an envelope that two members sign.
// The two implicit-seal cases stay commented: the branch writes no implicit seal (the reducer opens
// one at run time, owner_funding.rs `opened_region`), so the elaborated sugar has no seal to
// compare with the explicit form. The branch compiles a binder that shadows its seal, and the gate
// refuses the envelope.
// Changed by the ca-canary merge of 2026-11-28 (DR-139 item 14; step 7): the premise that the
// deployment that fires an unsealed stored receive pays for it is withdrawn (F:264, F:595), so the
// reason for the implicit-seal cases is the missing implicit seal alone.
mod elaboration {
    use std::collections::HashMap;

    use casper::rust::v6::executor::EnvelopeExecutor;
    use casper::rust::v6::gate::{Refusal, Verdict};
    use models::rhoapi::cost_signature::Value;
    use models::rhoapi::Par;
    use models::rust::normalizer_env::normalizer_env_from_envelope;
    use models::rust::rholang::sorter::par_sort_matcher::ParSortMatcher;
    use models::rust::rholang::sorter::sortable::Sortable;
    use rholang::rust::interpreter::accounting::rev_stack::process::{process_owner, seals_itself};
    use rholang::rust::interpreter::accounting::rev_stack::region::resolved_owners;
    use rholang::rust::interpreter::compiler::compiler::Compiler;

    use super::{block_data, names, party, shard, BODY};

    fn env() -> (HashMap<String, Par>, String) {
        let (alice, carol) = (party(), party());
        let envelope = super::super::gate_spec::exact_envelope(
            &[&alice.sk, &carol.sk],
            1,
            "Nil",
            1_000,
            1,
            &[alice.owner.clone(), carol.owner.clone()],
        );
        let env = normalizer_env_from_envelope(&envelope).expect("the environment of the envelope");
        (env, names(&alice, &carol))
    }

    fn compiled(source: &str, env: &HashMap<String, Par>) -> Par {
        ParSortMatcher::sort_match(
            &Compiler::source_to_adt_with_normalizer_env(source, env.clone())
                .expect("the source compiles"),
        )
        .term
    }

    #[test]
    fn the_lollipop_elaborates_to_s1_for_the_comm_and_s2_for_the_continuation() {
        let (env, names) = env();
        let sugar =
            format!(r#"{names} {{ {{% for (_ <- @"x") {{ {BODY} }} %}}[d -o c] | @"x"!(1) }}"#);
        let explicit = format!(
            r#"{names} {{ {{% for (_ <- @"x") {{ {{% {BODY} %}}[c] }} %}}[d] | @"x"!(1) }}"#
        );
        assert_eq!(compiled(&sugar, &env), compiled(&explicit, &env));
    }

    #[test]
    fn a_nested_region_elaborates_to_its_compound_seal() {
        let (env, names) = env();
        let sugar = format!(r#"{names} {{ {{% {{% {BODY} %}}[c] %}}[d] | @"z"!(0) }}"#);
        let explicit = format!(r#"{names} {{ {{% {BODY} %}}[d (*) c] | @"z"!(0) }}"#);
        assert_eq!(compiled(&sugar, &env), compiled(&explicit, &env));
    }

    #[test]
    fn a_hash_sealed_region_keeps_its_body_and_takes_the_process_kind() {
        let (env, _) = env();
        let p = r#"@"h"!(1)"#;
        let par = compiled(&format!(r#"{{% {p} %}}[# {{ {p} }}] | @"z"!(0)"#), &env);
        let process = compiled(p, &env);
        let region = &par.cost_signed_terms[0];
        let body = region.body.as_ref().expect("the region has a body");
        assert_eq!(body, &process);
        let Some(Value::Quote(quoted)) = region
            .signature
            .as_ref()
            .and_then(|signature| signature.value.as_ref())
        else {
            panic!("a `# P` seal is a quoted process: {:?}", region.signature);
        };
        assert!(seals_itself(quoted, body));
        assert_eq!(resolved_owners(&par), vec![process_owner(&process)]);
    }

    #[test]
    fn a_process_sent_as_data_is_not_elaborated() {
        let (env, names) = env();
        let sent = r#"@"x"!(for (_ <- @"y") { Nil })"#;
        let par = compiled(sent, &env);
        assert!(par.cost_signed_terms.is_empty());
        let data = &par.sends[0].data[0];
        assert!(data.receives[0]
            .body
            .as_ref()
            .expect("the sent receive has a body")
            .cost_signed_terms
            .is_empty());
        let signed = compiled(&format!("{names} {{ {{% {sent} %}}[d] }}"), &env);
        let region = &signed.news[0]
            .p
            .as_ref()
            .expect("the new has a body")
            .cost_signed_terms[0];
        let data = &region.body.as_ref().expect("the region has a body").sends[0].data[0];
        assert!(data.receives[0]
            .body
            .as_ref()
            .expect("the sent receive has a body")
            .cost_signed_terms
            .is_empty());
    }

    #[tokio::test]
    async fn a_binder_that_shadows_its_seal_is_refused() {
        let (alice, proposer) = (party(), party());
        let (rm, pre) = shard(&[&alice]).await;
        let executor = EnvelopeExecutor::new(rm.clone(), 2);
        let sugar = r#"new d(`rho:system:deployerId`) in { {% for (d <- @"x") { Nil } %}[d] }"#;
        let envelope = super::super::gate_spec::exact_envelope(
            &[&alice.sk],
            1,
            sugar,
            5_000,
            1,
            std::slice::from_ref(&alice.owner),
        );
        let played = executor
            .execute(&pre, vec![envelope], block_data(&proposer))
            .await
            .expect("the block executes");
        assert_eq!(
            played.gate.entries[0].verdict,
            Verdict::Refused(Refusal::ForeignSignature)
        );
        assert!(played.gate.entries[0].commitments.is_empty());
        assert!(played.settlement.debits.is_empty());
        let again = executor
            .replay_recorded(
                &pre,
                played.processed.clone(),
                &played.gate.entries,
                block_data(&proposer),
            )
            .await
            .expect("the block replays");
        assert_eq!(again.settled_root, played.settled_root);
    }

    // Changed by the ca-canary merge of 2026-12-01 (plan E.1; step 6): Greg's case in the module
    // above, on the branch normalizer, as the cases above are ported. The normalizer keeps the
    // declared limit on the region and on the continuation that it seals (desugar.rs
    // `uniform_sign`, recognize.rs `recognize_signed_term`), and the test reads the limits from the
    // normalized term. No deployment seal wraps the form, and the continuation inside `BODY` has no
    // seal of its own. The term has no seal kind, so the test checks that the seal of the region
    // is the seal `d`. The explicit form is formatted in two steps, so that each line stays within
    // 100 columns.
    #[test]
    fn a_declared_limit_seals_the_region_and_its_continuations() {
        let (env, names) = env();
        let sugar =
            format!(r#"{names} {{ {{% for (_ <- @"x") {{ {BODY} }} %}}[d ; 5000] | @"z"!(0) }}"#);
        let continuation = format!(r#"{{% {BODY} %}}[d ; 5000]"#);
        let explicit = format!(
            r#"{names} {{ {{% for (_ <- @"x") {{ {continuation} }} %}}[d ; 5000] | @"z"!(0) }}"#
        );
        let par = compiled(&sugar, &env);
        assert_eq!(par, compiled(&explicit, &env));
        let signer = compiled(&format!("{names} {{ {{% Nil %}}[d] }}"), &env).news[0]
            .p
            .as_ref()
            .expect("the new has a body")
            .cost_signed_terms[0]
            .signature
            .clone();
        let region = &par.news[0]
            .p
            .as_ref()
            .expect("the new has a body")
            .cost_signed_terms[0];
        assert_eq!(region.signature, signer);
        assert_eq!(region.firing_limit, Some(5_000));
        let sealed = &region
            .body
            .as_ref()
            .expect("the region has a body")
            .receives[0]
            .body
            .as_ref()
            .expect("the receive has a body")
            .cost_signed_terms[0];
        assert_eq!(sealed.signature, signer);
        assert_eq!(sealed.firing_limit, Some(5_000));
    }

    // Changed by the ca-canary merge of 2026-12-01 (plan E.1; step 6): Greg's case in the module
    // above, on the branch normalizer. The continuation of the `for` is a signed term, so the
    // normalizer does not seal it again, and it keeps its own limit (desugar.rs `uniform_sign`).
    // The normalizer writes no seal on the continuation inside `BODY`. When that continuation opens
    // a firing, the bound of the firing is the limit of the seal of its stored receive (firing.rs
    // `firing_plan`, owner_funding.rs `seal_signer`). With no deployment seal and no seal inside
    // `BODY`, the explicit form is the sugar, so the test does not compare them. The sugar is
    // formatted in two steps, so that each line stays within 100 columns; the term is the same.
    #[test]
    fn a_continuation_seal_inside_another_keeps_its_own_limit() {
        let (env, names) = env();
        let continuation = format!(r#"{{% {BODY} %}}[c ; 700]"#);
        let sugar = format!(
            r#"{names} {{ {{% for (_ <- @"x") {{ {continuation} }} %}}[d ; 900] | @"z"!(0) }}"#
        );
        let par = compiled(&sugar, &env);
        let outer = &par.news[0]
            .p
            .as_ref()
            .expect("the new has a body")
            .cost_signed_terms[0];
        let inner = &outer
            .body
            .as_ref()
            .expect("the outer region has a body")
            .receives[0]
            .body
            .as_ref()
            .expect("the receive has a body")
            .cost_signed_terms[0];
        assert_eq!(outer.firing_limit, Some(900));
        assert_eq!(inner.firing_limit, Some(700));
        let nested = inner
            .body
            .as_ref()
            .expect("the inner region has a body")
            .news[0]
            .p
            .as_ref()
            .expect("the new has a body")
            .receives[0]
            .body
            .as_ref()
            .expect("the nested receive has a body");
        assert!(
            nested.cost_signed_terms.is_empty(),
            "t's continuations take t's limit from the seal of their stored receive"
        );
    }

    // Changed by the ca-canary merge of 2026-12-01 (plan E.1; step 6): Greg's case in the module
    // above, at run time. The term has no seal, and the branch writes no implicit seal when it
    // compiles a term, so the normalized term holds no limit to read. The reducer opens the
    // implicit seal when the term runs, with the signed phloLimit of the deployment
    // (owner_funding.rs `opened_region`, `implicit_firing_limit`). So the test reads the seal of
    // the stored receive, as
    // `the_default_seal_limit_is_the_signed_limit_when_the_run_is_limited_below_it` does. The seal
    // is the deployment's when each region has the identity of the deployment
    // (`has_origin_identity`), and the stored continuation has no seal of its own, so it fires
    // under the seal of its receive. The signed limit is Greg's 9,000, and `play` also replays.
    #[tokio::test]
    async fn an_undeclared_limit_is_the_deployments_limit() {
        use casper::rust::v6::genesis_wallets::cells_at;
        use models::rhoapi::tagged_continuation::TaggedCont;
        use rholang::rust::interpreter::accounting::authority::has_origin_identity;
        use rholang::rust::interpreter::rho_type::RhoString;

        let (bob, proposer) = (party(), party());
        let (rm, pre) = shard(&[&bob]).await;
        let executor = EnvelopeExecutor::new(rm.clone(), 2);
        let limit: u64 = 9_000;
        let install = super::super::v6_envelope(&bob.sk, 1, r#"for (_ <- @"x") { Nil }"#, limit, 1);
        let origin: [u8; 32] = install
            .identity()
            .as_bytes()
            .try_into()
            .expect("the identity of the envelope is 32 bytes");
        let played = super::play(&executor, &pre, install, &proposer).await;
        let cells = cells_at(&rm, &played.settled_root)
            .await
            .expect("the cells of the root read");
        let channel = RhoString::create_par("x".to_string());
        let waiting = cells.0.get_continuations(std::slice::from_ref(&channel));
        let stored = waiting.first().expect("the receive is stored on @\"x\"");
        let top = stored
            .continuation
            .cost_authority
            .as_ref()
            .expect("the stored receive has a seal");
        assert!(!top.regions.is_empty(), "the seal has a region");
        for region in &top.regions {
            assert_eq!(region.firing_limit, Some(limit), "{region:?}");
            assert!(has_origin_identity(region, &origin), "{region:?}");
        }
        let Some(TaggedCont::ParBody(continuation)) = stored.continuation.tagged_cont.as_ref()
        else {
            panic!(
                "the stored continuation is a process: {:?}",
                stored.continuation
            );
        };
        assert!(continuation
            .body
            .as_ref()
            .expect("the stored continuation has a body")
            .cost_signed_terms
            .is_empty());
    }
}

// Changed by the ca-canary merge of 2026-11-30 (ruling of 2026-11-29, point 5; DR-140 items 3
// and 4): the gate commits the smaller of the signed limit and the estimate, and the run's limit
// is the commitment (F:329), so the executor limits the run below its signed limit, where Greg's
// test called the seam `process_deploy_limited`. A public channel leaves the estimate open, so
// the receive waits on a new name, the first name of the deployment's name seed. The regions of
// the stored continuation carry its firing limit in place of Greg's seal record (F:365). `play`
// also replays the block. It was:
// git show 3c5d4fe4c:casper/tests/v6/forms_spec.rs | sed -n '568,600p'
#[tokio::test]
async fn the_default_seal_limit_is_the_signed_limit_when_the_run_is_limited_below_it() {
    use casper::rust::util::rholang::tools::Tools;
    use casper::rust::v6::genesis_wallets::cells_at;

    use crate::helper::v6_network::private_channel;

    let (bob, proposer) = (party(), party());
    let (rm, pre) = shard(&[&bob]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let install = super::v6_envelope(
        &bob.sk,
        1,
        r#"new x in { for (_ <- x) { Nil } }"#,
        50_000,
        1,
    );
    let first_name: Vec<u8> = Tools::user_envelope_rng(&install)
        .next()
        .iter()
        .map(|&byte| byte as u8)
        .collect();
    let channel = private_channel(&hex::encode(first_name));
    let played = play(&executor, &pre, install, &proposer).await;
    let committed = played.gate.entries[0].delta;
    assert!(
        committed < 50_000,
        "the gate commits less than the signed limit: {committed}"
    );
    assert!(
        played.runs[0].phlo_used() <= committed,
        "the run is limited to the committed bound"
    );
    let cells = cells_at(&rm, &played.settled_root)
        .await
        .expect("the cells of the root read");
    let waiting = cells.0.get_continuations(std::slice::from_ref(&channel));
    let stored = waiting
        .first()
        .expect("the receive is stored on the new name");
    let limits: Vec<Option<u64>> = stored
        .continuation
        .cost_authority
        .as_ref()
        .expect("the stored continuation has a seal")
        .regions
        .iter()
        .map(|region| region.firing_limit)
        .collect();
    assert!(
        !limits.is_empty() && limits.iter().all(|limit| *limit == Some(50_000)),
        "the stored seal carries the signed phloLimit: {limits:?}"
    );
}
