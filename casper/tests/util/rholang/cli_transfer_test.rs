use std::time::{SystemTime, UNIX_EPOCH};

use casper::rust::rholang::runtime::RuntimeOps;
use casper::rust::util::comm::deploy_runtime::{DeployParams, DeployRuntime};
use casper::rust::util::construct_deploy::DEFAULT_SEC;
use casper::rust::util::proto_util;
// Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 4, plan E.1): the CLI signs an
// owner-direct v6.1 offer, the test evaluates the decoded offer, and amounts are U256. The
// imports of `Tools`, `DeployEnvelope`, `normalizer_env_from_envelope`, `Cost`, `EvaluateResult`,
// `SystemProcessDeployData` and `U256` are new.
use casper::rust::util::rholang::tools::Tools;
// Added by the ca-canary merge of 2026-11-30 (DR-139 item 3; DR-134): the payer's key of `offer`.
use crypto::rust::private_key::PrivateKey;
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::{GDeployId, GUnforgeable, Par};
use models::rust::deploy_envelope::DeployEnvelope;
use models::rust::normalizer_env::normalizer_env_from_envelope;
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::accounting::rev_stack::{native, RevStacks, WalletOwner};
use rholang::rust::interpreter::interpreter::EvaluateResult;
use rholang::rust::interpreter::rho_runtime::RhoRuntime;
use rholang::rust::interpreter::rho_type::{RhoBoolean, RhoString, RhoTuple2};
use rholang::rust::interpreter::system_processes::DeployData as SystemProcessDeployData;
use rholang::rust::interpreter::util::vault_address::VaultAddress;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use shared::rust::u256::U256;

use crate::helper::test_node::TestNode;
use crate::util::genesis_builder::GenesisBuilder;

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

fn either(par: &Par) -> (bool, Par) {
    let (flag, value) = RhoTuple2::unapply(par).unwrap();
    (RhoBoolean::unapply(&flag).unwrap(), value)
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 4, plan E.1): DR-134 deleted the legacy
// `RuntimeOps::evaluate`. This decodes the CLI's offer as a node admits it.
// Changed by the ca-canary merge of 2026-11-30 (DR-139 item 3; DR-134): the caller gives the
// payer's key, because the protocol-6 test genesis funds the vault of `DEFAULT_SEC`'s key. It was:
// fn offer(to: &str, amount: i64, params: &DeployParams, time_stamp: i64) -> DeployEnvelope {
//     DeployEnvelope::decode_offered_submission(
//         DeployRuntime::transfer_deploy(to, amount, params, &DEFAULT_SEC, time_stamp).unwrap(),
//     )
//     .expect("the CLI offer decodes")
// }
fn offer(
    to: &str,
    amount: i64,
    params: &DeployParams,
    payer: &PrivateKey,
    time_stamp: i64,
) -> DeployEnvelope {
    DeployEnvelope::decode_offered_submission(
        DeployRuntime::transfer_deploy(to, amount, params, payer, time_stamp)
            .expect("the CLI signs the transfer"),
    )
    .expect("the CLI offer decodes")
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 4, plan E.1): as the deleted
// `RuntimeOps::evaluate` did for a legacy deploy, this sets the deploy data and evaluates the term
// with the names that the offer binds and the signed phlo limit.
async fn evaluate(
    ops: &mut RuntimeOps,
    envelope: &DeployEnvelope,
    phlo_limit: i64,
) -> EvaluateResult {
    ops.runtime
        .set_deploy_data(SystemProcessDeployData::from_envelope(envelope))
        .await;
    // Added by the ca-canary merge of 2026-11-30 (DR-139 item 3, P2-03): the wallet moves funds
    // only for a signer of the deployment, so the helper binds the offer's signers by its
    // identity, as the node does before it evaluates an offer (`evaluate_native_envelope`).
    let models::rust::deploy_envelope::DeployEnvelopeRef::OfferedFunded(signed) = envelope.view()
    else {
        panic!("the CLI offer is an offered envelope");
    };
    let identity: [u8; 32] = envelope
        .identity()
        .as_bytes()
        .try_into()
        .expect("the offer identity is a Blake2b-256 hash");
    ops.runtime
        .cost
        .set_deploy_id_funded(
            identity,
            rholang::rust::interpreter::accounting::funding_sig(signed),
        )
        .expect("the offer binds its signers");
    ops.runtime
        .evaluate(
            &envelope.body().term,
            Cost::create(phlo_limit, "Evaluate deploy"),
            normalizer_env_from_envelope(envelope).expect("the offer binds its names"),
            Tools::user_envelope_rng(envelope),
        )
        .await
        .expect("the offer evaluates")
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 4): an offer's `deployId` is its
// DeployIdV6.
fn deploy_id_of(envelope: &DeployEnvelope) -> Par {
    Par::default().with_unforgeables(vec![GUnforgeable {
        unf_instance: Some(UnfInstance::GDeployIdBody(GDeployId {
            sig: envelope.identity().as_bytes().to_vec(),
        })),
    }])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cli_transfer_deploy_runs_on_the_node_runtime() {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(None)
        .await
        .unwrap();
    let node = TestNode::standalone(genesis).await.unwrap();

    // Changed by the ca-canary merge of 2026-11-30 (DR-139 item 3; DR-134): the protocol-6 test
    // genesis gives the vault of `DEFAULT_SEC`'s key `OFFERED_TEST_VAULT_BALANCE`
    // (genesis_builder.rs), so the payer is a new key without a genesis vault. It holds only the
    // test's deposit, as the payer of 3c5d4fe4c does on the legacy test genesis. It was:
    // let payer_pk = Secp256k1.to_public(&DEFAULT_SEC);
    let (payer_sec, payer_pk) = Secp256k1.new_key_pair();
    let payer = WalletOwner::from_public_key(&payer_pk).unwrap();
    let (_, payee_pk) = Secp256k1.new_key_pair();
    let payee = WalletOwner::from_public_key(&payee_pk).unwrap();
    let payee_address = VaultAddress::from_public_key(&payee_pk)
        .unwrap()
        .to_base58();

    let params = DeployParams {
        phlo_limit: 5_000_000,
        phlo_price: 1.into(),
        valid_after_block: 0,
        shard_id: node.genesis.shard_id.clone(),
    };
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 4, P2-03): the CLI signs an
    // owner-direct v6.1 offer, the native term takes a U256 amount, the `deployId` is the offer's
    // DeployIdV6, and the shard runs protocol 6, so the runtime registers `rho:rev:wallet`. The
    // replaced lines were:
    // let signed =
    //     DeployRuntime::transfer_deploy(&payee_address, 40, &params, &DEFAULT_SEC, now_ms())
    //         .unwrap();
    // assert_eq!(
    //     signed.data.term,
    //     native::transfer_term(&payee_address, 40).unwrap()
    // );
    // let deploy_id = Par::default().with_unforgeables(vec![GUnforgeable {
    //     unf_instance: Some(UnfInstance::GDeployIdBody(GDeployId {
    //         sig: signed.sig.to_vec(),
    //     })),
    // }]);
    // Changed by the ca-canary merge of 2026-11-30 (DR-139 item 3; DR-134): the payer signs. It was:
    // let signed = offer(&payee_address, 40, &params, now_ms());
    let signed = offer(&payee_address, 40, &params, &payer_sec, now_ms());
    assert_eq!(
        signed.body().term,
        native::transfer_term(&payee_address, U256::from_u64(40)).unwrap()
    );
    let deploy_id = deploy_id_of(&signed);

    node.runtime_manager.set_protocol_v6(true);
    let mut runtime = node.runtime_manager.spawn_runtime().await.unwrap();
    let start = proto_util::post_state_hash(&node.genesis);
    runtime
        .reset(&Blake2b256Hash::from_bytes_prost(&start))
        .await
        .unwrap();
    let stacks = RevStacks::over_hot_store(runtime.reducer.space.hot_store().unwrap());
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 4): amounts are U256, and
    // the test evaluates the decoded offers. The replaced lines were
    // `stacks.deposit(&payer, 100).unwrap();`, `let result = ops.evaluate(&signed).await.unwrap();`,
    // `assert_eq!(stacks.balance(&payer).unwrap(), 60);`,
    // `assert_eq!(stacks.balance(&payee).unwrap(), 40);`, `let again =`,
    // `DeployRuntime::transfer_deploy(&payee_address, 61, &params, &DEFAULT_SEC, now_ms() + 1)`,
    // `.unwrap();`, the `again_id` literal with `sig: again.sig.to_vec(),` and
    // `let result = ops.evaluate(&again).await.unwrap();`.
    stacks.deposit(&payer, U256::from_u64(100)).unwrap();

    let mut ops = RuntimeOps::new(runtime);
    let result = evaluate(&mut ops, &signed, params.phlo_limit).await;
    assert!(result.errors.is_empty(), "{:?}", result.errors);
    let reported = ops.get_data_par(&deploy_id).await;
    assert_eq!(reported.len(), 1);
    assert_eq!(either(&reported[0]), (true, Par::default()));
    assert_eq!(stacks.balance(&payer).unwrap(), U256::from_u64(60));
    assert_eq!(stacks.balance(&payee).unwrap(), U256::from_u64(40));

    // Changed by the ca-canary merge of 2026-11-30 (DR-139 item 3; DR-134): the payer signs. It was:
    // let again = offer(&payee_address, 61, &params, now_ms() + 1);
    let again = offer(&payee_address, 61, &params, &payer_sec, now_ms() + 1);
    let again_id = deploy_id_of(&again);
    let result = evaluate(&mut ops, &again, params.phlo_limit).await;
    assert!(result.errors.is_empty(), "{:?}", result.errors);
    assert_eq!(
        either(&ops.get_data_par(&again_id).await[0]),
        (
            false,
            RhoString::create_par("Insufficient funds".to_string())
        )
    );
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3). The replaced line was
    // `assert_eq!(stacks.balance(&payer).unwrap(), 60);`.
    assert_eq!(stacks.balance(&payer).unwrap(), U256::from_u64(60));
}

#[test]
fn the_cli_refuses_a_bad_transfer_before_signing() {
    let params = DeployParams {
        phlo_limit: 1,
        phlo_price: 1.into(),
        valid_after_block: 0,
        shard_id: String::new(),
    };
    assert!(DeployRuntime::transfer_deploy("lala", 1, &params, &DEFAULT_SEC, 0).is_err());
    let (_, pk) = Secp256k1.new_key_pair();
    let address = VaultAddress::from_public_key(&pk).unwrap().to_base58();
    assert!(DeployRuntime::transfer_deploy(&address, 0, &params, &DEFAULT_SEC, 0).is_err());
}
