use casper::rust::util::{construct_deploy, proto_util};
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::Par;
use num_bigint::BigInt;

use crate::helper::test_node::TestNode;
use crate::util::genesis_builder::GenesisBuilder;

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): on protocol 6 the
// facade refuses a vault transfer, so the deployer moves REV with `rho:rev:wallet` at the top level
// of its own deploy (decision 70). The target is the wallet of the fresh name `target`, as design
// 5.5 uses the wallet of a name for the vault of that name. A wallet needs no registration, and
// `w!("find", ...)` is the lookup that the facade's `findOrCreate` makes. The lines were:
// fn single_transfer_source(register_target: bool) -> String {
//     let transfer = r#"@SystemVault!("findOrCreate", me, *myVaultCh) |
//         @SystemVault!("deployerAuthKey", *deployerId, *keyCh) |
//         for (@(true, myVault) <- myVaultCh & key <- keyCh) {
//           @myVault!("transfer", target, 1, *key, *transferRet) |
//           for (@transferResult <- transferRet) {
//             @SystemVault!("findOrCreate", target, *targetVaultCh) |
//             for (@(true, targetVault) <- targetVaultCh) {
//               @targetVault!("balance", *balCh) |
//               for (@bal <- balCh) {
//                 return!([transferResult, bal])
//               }
//             }
//           }
//         }"#;
//     let body = if register_target {
//         format!(
//             r#"@SystemVault!("findOrCreate", target, *preTargetCh) |
//         for (@(true, _) <- preTargetCh) {{ {transfer} }}"#
//         )
//     } else {
//         transfer.to_string()
//     };
//     format!(
//         r#"
// new return, rl(`rho:registry:lookup`), deployerId(`rho:system:deployerId`),
//     VaultAddress(`rho:vault:address`), seed, svCh, targetCh, meCh, myVaultCh,
//     preTargetCh, targetVaultCh, keyCh, transferRet, balCh in {{
//   rl!(`rho:vault:system`, *svCh) |
//   VaultAddress!("fromUnforgeable", *seed, *targetCh) |
//   VaultAddress!("fromDeployerId", *deployerId, *meCh) |
//   for (@(_, SystemVault) <- svCh & @target <- targetCh & @me <- meCh) {{
//     {body}
//   }}
// }}
// "#
//     )
// }
fn single_transfer_source(register_target: bool) -> String {
    let transfer = r#"w!("transfer", (*deployerId, *target, 1), *transferRet) |
    for (@transferResult <- transferRet) {
      w!("balance", *target, *balanceCh) |
      for (@balance <- balanceCh) {
        return!([transferResult, balance])
      }
    }"#;
    let body = if register_target {
        format!(
            r#"w!("find", *target, *preTargetCh) |
  for (@(true, _) <- preTargetCh) {{ {transfer} }}"#
        )
    } else {
        transfer.to_string()
    };
    format!(
        r#"
new return, w(`rho:rev:wallet`), deployerId(`rho:system:deployerId`), target, preTargetCh,
    transferRet, balanceCh in {{
  {body}
}}
"#
    )
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): the two transfers move
// REV with `rho:rev:wallet` to the wallet of one fresh name, as in `single_transfer_source`. The
// lines were:
// fn two_transfers_source() -> String {
//     r#"
// new return, rl(`rho:registry:lookup`), deployerId(`rho:system:deployerId`),
//     VaultAddress(`rho:vault:address`), seed, svCh, targetCh, meCh, myVaultCh,
//     targetVaultCh, keyCh, firstRet, secondRet, balCh in {
//   rl!(`rho:vault:system`, *svCh) |
//   VaultAddress!("fromUnforgeable", *seed, *targetCh) |
//   VaultAddress!("fromDeployerId", *deployerId, *meCh) |
//   for (@(_, SystemVault) <- svCh & @target <- targetCh & @me <- meCh) {
//     @SystemVault!("findOrCreate", me, *myVaultCh) |
//     @SystemVault!("deployerAuthKey", *deployerId, *keyCh) |
//     for (@(true, myVault) <- myVaultCh & key <- keyCh) {
//       @myVault!("transfer", target, 1, *key, *firstRet) |
//       @myVault!("transfer", target, 2, *key, *secondRet) |
//       for (@firstResult <- firstRet; @secondResult <- secondRet) {
//         @SystemVault!("findOrCreate", target, *targetVaultCh) |
//         for (@(true, targetVault) <- targetVaultCh) {
//           @targetVault!("balance", *balCh) |
//           for (@bal <- balCh) {
//             return!([firstResult, secondResult, bal])
//           }
//         }
//       }
//     }
//   }
// }
// "#
//     .to_string()
// }
fn two_transfers_source() -> String {
    r#"
new return, w(`rho:rev:wallet`), deployerId(`rho:system:deployerId`), target, firstRet,
    secondRet, balanceCh in {
  w!("transfer", (*deployerId, *target, 1), *firstRet) |
  w!("transfer", (*deployerId, *target, 2), *secondRet) |
  for (@firstResult <- firstRet; @secondResult <- secondRet) {
    w!("balance", *target, *balanceCh) |
    for (@balance <- balanceCh) {
      return!([firstResult, secondResult, balance])
    }
  }
}
"#
    .to_string()
}

async fn run_deploy(source: String) -> Vec<Par> {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(None)
        .await
        .unwrap();
    let node = TestNode::standalone(genesis).await.unwrap();
    let deploy = construct_deploy::source_deploy_now_full(
        source,
        Some(5_000_000),
        None,
        Some(construct_deploy::DEFAULT_SEC.clone()),
        None,
        Some(node.genesis.shard_id.clone()),
    )
    .unwrap();
    // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the
    // exploratory dry run of the deploy's term, signer key and parameters, which the retired
    // wrapper `capture_results` ran. It was:
    // git show 14b867d52:casper/tests/util/rholang/vault_transfer_target_test.rs | sed -n '53,60p'
    node.runtime_manager
        .play_exploratory_dry_run(
            deploy.data.term.clone(),
            &proto_util::post_state_hash(&node.genesis),
            Some(deploy.pk.clone()),
            node.adopted_policy(),
            deploy.data.parameters.clone(),
        )
        .await
        .expect("the dry run of the transfer runs")
        .0
}

fn is_true_nil_tuple(par: &Par) -> bool {
    match par.exprs.first().and_then(|e| e.expr_instance.as_ref()) {
        Some(ExprInstance::ETupleBody(tuple)) if tuple.ps.len() == 2 => {
            let first_true = matches!(
                tuple.ps[0]
                    .exprs
                    .first()
                    .and_then(|e| e.expr_instance.as_ref()),
                Some(ExprInstance::GBool(true))
            );
            let second_nil = tuple.ps[1].exprs.is_empty();
            first_true && second_nil
        }
        _ => false,
    }
}

fn big_int(par: &Par) -> BigInt {
    match par.exprs.first().and_then(|e| e.expr_instance.as_ref()) {
        Some(ExprInstance::GBigInt(bytes)) => BigInt::from_signed_bytes_be(bytes),
        other => panic!("expected BigInt, got {other:?}"),
    }
}

fn list_items(par: &Par) -> &[Par] {
    match par.exprs.first().and_then(|e| e.expr_instance.as_ref()) {
        Some(ExprInstance::EListBody(list)) => &list.ps,
        other => panic!("expected list, got {other:?}"),
    }
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): the wallet answers a
// balance query with `(true, amount)`.
fn wallet_balance(par: &Par) -> BigInt {
    match par.exprs.first().and_then(|e| e.expr_instance.as_ref()) {
        Some(ExprInstance::ETupleBody(tuple)) if tuple.ps.len() == 2 => {
            assert!(
                matches!(
                    tuple.ps[0]
                        .exprs
                        .first()
                        .and_then(|e| e.expr_instance.as_ref()),
                    Some(ExprInstance::GBool(true))
                ),
                "the wallet refused the balance query: {par:?}"
            );
            big_int(&tuple.ps[1])
        }
        other => panic!("expected the wallet's (ok, amount) answer, got {other:?}"),
    }
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): the test checks the
// wallet's answers. A wallet needs no registration, so the new name says what the test checks. The
// lines were:
// /// `_transferTemplate` calls `findOrCreate` on the target before `_deposit`, so
// /// a transfer to a fresh address registers that address and completes inside
// /// the sender's deploy. The target's balance after the transfer must equal the
// /// amount sent — asserting only the reply tuple hides the race where the
// /// deposit lands on a vault that `findOrCreate` doesn't return.
// async fn a_transfer_to_an_unregistered_vault_registers_it_and_credits_the_target() {
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_transfer_to_a_new_wallet_credits_the_target() {
    let results = run_deploy(single_transfer_source(false)).await;
    assert_eq!(results.len(), 1);
    let items = list_items(&results[0]);
    assert_eq!(items.len(), 2);
    assert!(
        is_true_nil_tuple(&items[0]),
        "transfer reply: {:?}",
        items[0]
    );
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): the wallet answers
    // a balance query with `(true, amount)`. It was:
    // assert_eq!(big_int(&items[1]), BigInt::from(1));
    assert_eq!(wallet_balance(&items[1]), BigInt::from(1));
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): the deploy looks the
// target up with the wallet's `find` before the transfer, and the test checks the wallet's answers.
// It was:
// async fn a_transfer_to_a_registered_vault_credits_the_target() {
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_transfer_to_a_found_wallet_credits_the_target() {
    let results = run_deploy(single_transfer_source(true)).await;
    assert_eq!(results.len(), 1);
    let items = list_items(&results[0]);
    assert_eq!(items.len(), 2);
    assert!(
        is_true_nil_tuple(&items[0]),
        "transfer reply: {:?}",
        items[0]
    );
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): the wallet answers
    // a balance query with `(true, amount)`. It was:
    // assert_eq!(big_int(&items[1]), BigInt::from(1));
    assert_eq!(wallet_balance(&items[1]), BigInt::from(1));
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): two parallel wallet
// transfers to one new wallet must both reach it, and the test checks the wallet's answers. The
// lines were:
// /// Two parallel transfers to the same fresh address must share one vault. Before
// /// `findOrCreate` became atomic, both `_transferTemplate` paths read Nil from the
// /// vault map, both created a vault and installed a `_deposit` listener, and only
// /// the last `set` stayed in the map — deposits to the loser's purse were
// /// stranded and the read-back balance was 0, 1, or 2 instead of 3.
// async fn two_transfers_to_the_same_fresh_address_accumulate() {
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_transfers_to_the_same_new_wallet_accumulate() {
    let results = run_deploy(two_transfers_source()).await;
    assert_eq!(results.len(), 1);
    let items = list_items(&results[0]);
    assert_eq!(items.len(), 3);
    assert!(is_true_nil_tuple(&items[0]), "first reply: {:?}", items[0]);
    assert!(is_true_nil_tuple(&items[1]), "second reply: {:?}", items[1]);
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): the wallet answers
    // a balance query with `(true, amount)`. It was:
    // assert_eq!(big_int(&items[2]), BigInt::from(3));
    assert_eq!(wallet_balance(&items[2]), BigInt::from(3));
}
