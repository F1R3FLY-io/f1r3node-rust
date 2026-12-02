// Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P9): the reads take
// the record roots, so the block's body state is not read. It was
// `use casper::rust::util::{construct_deploy, proto_util};`.
use casper::rust::util::construct_deploy;
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::{GDeployId, GUnforgeable, Par};
use num_bigint::BigInt;

// Added by DR-134 (DR-66 item 1): the deploy of a block is an offered deploy.
use crate::helper::offered_deploy;
use crate::helper::test_node::TestNode;
use crate::util::genesis_builder::GenesisBuilder;

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): the bridge registers
// no vault on protocol 6, so its source is the file as it is. The lines were:
// const VAULT_REGISTRATION: &str = r#"       new bridgeVaultRegisterCh in {
//         @SystemVault!("findOrCreate", bridgeVaultAddr, *bridgeVaultRegisterCh) |
//         for (@(true, _) <- bridgeVaultRegisterCh) {
//          stdout!(["bridge vault registered", bridgeVaultAddr])
//         }
//        } |
// "#;
//
// fn bridge_source(register_vault: bool) -> String {
//     let source = std::fs::read_to_string(
//         std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/resources/bridge-v2.rho"),
//     )
//     .unwrap();
//     assert_eq!(source.matches(VAULT_REGISTRATION).count(), 1);
//     if register_vault {
//         source
//     } else {
//         source.replace(VAULT_REGISTRATION, "")
//     }
// }
fn bridge_source() -> String {
    std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/resources/bridge-v2.rho"),
    )
    .expect("the bridge source reads")
}

fn lock_uri(deploy_id_data: &[Par]) -> String {
    deploy_id_data
        .iter()
        .find_map(|par| match &par.exprs.first()?.expr_instance {
            Some(ExprInstance::EListBody(list)) if list.ps.len() == 3 => {
                match &list.ps[1].exprs.first()?.expr_instance {
                    Some(ExprInstance::GUri(uri)) => Some(uri.clone()),
                    _ => None,
                }
            }
            _ => None,
        })
        .expect("the bridge publishes its three contract URIs on deployId")
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): the URI of the query
// contract, the first of the three URIs that the bridge publishes.
fn query_uri(deploy_id_data: &[Par]) -> String {
    deploy_id_data
        .iter()
        .find_map(|par| match &par.exprs.first()?.expr_instance {
            Some(ExprInstance::EListBody(list)) if list.ps.len() == 3 => {
                match &list.ps[0].exprs.first()?.expr_instance {
                    Some(ExprInstance::GUri(uri)) => Some(uri.clone()),
                    _ => None,
                }
            }
            _ => None,
        })
        .expect("the bridge publishes its three contract URIs on deployId")
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): the bridge publishes no
// vault address on protocol 6. The lines were:
// fn bridge_vault_addr(deploy_id_data: &[Par]) -> String {
//     deploy_id_data
//         .iter()
//         .find_map(|par| match &par.exprs.first()?.expr_instance {
//             Some(ExprInstance::EListBody(list)) if list.ps.len() == 2 => {
//                 let is_address_tag = matches!(
//                     list.ps[0].exprs.first().and_then(|e| e.expr_instance.as_ref()),
//                     Some(ExprInstance::GString(s)) if s == "address"
//                 );
//                 if !is_address_tag {
//                     return None;
//                 }
//                 match &list.ps[1].exprs.first()?.expr_instance {
//                     Some(ExprInstance::GString(addr)) => Some(addr.clone()),
//                     _ => None,
//                 }
//             }
//             _ => None,
//         })
//         .expect("the bridge publishes [\"address\", bridgeVaultAddr] on deployId")
// }

struct LockOutcome {
    marker: String,
    balance: BigInt,
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): protocol 6 has no vault
// transfer or authorization key, so a lock takes two phases in two blocks (below). The lines were:
// async fn lock_outcome(register_vault: bool) -> LockOutcome {
//     let genesis = GenesisBuilder::new()
//         .build_genesis_with_parameters(None)
//         .await
//         .unwrap();
//     let mut node = TestNode::standalone(genesis).await.unwrap();
//     let shard_id = node.genesis.shard_id.clone();
//
//     // Changed by DR-134 (DR-66 item 1): the deploy of the block is an offered
//     // deploy. Its `sig` is the deploy id that `rho:system:deployId` binds. The
//     // exploratory `lock` read below keeps a legacy deploy.
//     // let bridge = construct_deploy::source_deploy_now_full(
//     let bridge = offered_deploy::source_deploy_now_full(
//         bridge_source(register_vault),
//         Some(5_000_000),
//         None,
//         Some(construct_deploy::DEFAULT_SEC.clone()),
//         None,
//         Some(shard_id.clone()),
//     )
//     .unwrap();
//     let block = node
//         .add_block_from_deploys(std::slice::from_ref(&bridge))
//         .await
//         .unwrap();
//     assert!(block.body.deploys.iter().all(|deploy| !deploy.is_failed()));
//     let post_state = proto_util::post_state_hash(&block);
//
//     let deploy_id = Par::default().with_unforgeables(vec![GUnforgeable {
//         unf_instance: Some(UnfInstance::GDeployIdBody(GDeployId {
//             sig: bridge.sig.to_vec(),
//         })),
//     }]);
//     let published = node
//         .runtime_manager
//         .get_data(post_state.clone(), &deploy_id)
//         .await
//         .unwrap();
//     let lock_uri = lock_uri(&published);
//     let bridge_addr = bridge_vault_addr(&published);
//
//     let lock = construct_deploy::source_deploy_now_full(
//         format!(
//             r#"
// new return, rl(`rho:registry:lookup`), deployerId(`rho:system:deployerId`),
//     VaultAddress(`rho:vault:address`), lockCh, meCh, svCh, keyCh,
//     lockRet, bridgeVaultCh, balCh in {{
//   rl!(`{lock_uri}`, *lockCh) |
//   rl!(`rho:vault:system`, *svCh) |
//   VaultAddress!("fromDeployerId", *deployerId, *meCh) |
//   for (lock <- lockCh & @(_, SystemVault) <- svCh & @me <- meCh) {{
//     @SystemVault!("deployerAuthKey", *deployerId, *keyCh) |
//     for (key <- keyCh) {{
//       lock!(100, "0x0000000000000000000000000000000000000001", me, *key, *lockRet) |
//       for (@lockResult <- lockRet) {{
//         @SystemVault!("findOrCreate", "{bridge_addr}", *bridgeVaultCh) |
//         for (@(true, bridgeVault) <- bridgeVaultCh) {{
//           @bridgeVault!("balance", *balCh) |
//           for (@bal <- balCh) {{
//             return!([lockResult, bal])
//           }}
//         }}
//       }}
//     }}
//   }}
// }}
// "#
//         ),
//         Some(5_000_000),
//         None,
//         Some(construct_deploy::DEFAULT_SEC2.clone()),
//         None,
//         Some(shard_id),
//     )
//     .unwrap();
//     let results = node
//         .runtime_manager
//         .capture_results(&post_state, &lock, node.adopted_policy())
//         .await
//         .unwrap();
//     assert_eq!(results.len(), 1, "{results:?}");
//
//     let list = match results[0]
//         .exprs
//         .first()
//         .and_then(|e| e.expr_instance.as_ref())
//     {
//         Some(ExprInstance::EListBody(list)) => list,
//         other => panic!("expected list return value, got {other:?}"),
//     };
//     assert_eq!(list.ps.len(), 2, "{:?}", list.ps);
//     let marker = match list.ps[0]
//         .exprs
//         .first()
//         .and_then(|e| e.expr_instance.as_ref())
//     {
//         Some(ExprInstance::EListBody(inner)) => {
//             match inner
//                 .ps
//                 .first()
//                 .and_then(|p| p.exprs.first())
//                 .and_then(|e| e.expr_instance.as_ref())
//             {
//                 Some(ExprInstance::GString(s)) => s.clone(),
//                 other => panic!("expected lock marker string, got {other:?}"),
//             }
//         }
//         other => panic!("expected lock result list, got {other:?}"),
//     };
//     let balance = match list.ps[1]
//         .exprs
//         .first()
//         .and_then(|e| e.expr_instance.as_ref())
//     {
//         Some(ExprInstance::GBigInt(bytes)) => BigInt::from_signed_bytes_be(bytes),
//         other => panic!("expected balance bigint, got {other:?}"),
//     };
//     LockOutcome { marker, balance }
// }

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): the name that
// `rho:system:deployId` binds for an offered deploy.
fn deploy_id_par(deploy: &offered_deploy::OfferedDeploy) -> Par {
    Par::default().with_unforgeables(vec![GUnforgeable {
        unf_instance: Some(UnfInstance::GDeployIdBody(GDeployId {
            sig: deploy.sig.to_vec(),
        })),
    }])
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port).
fn list_items(par: &Par) -> &[Par] {
    match par.exprs.first().and_then(|e| e.expr_instance.as_ref()) {
        Some(ExprInstance::EListBody(list)) => &list.ps,
        other => panic!("expected a list, got {other:?}"),
    }
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port).
fn string_of(par: &Par) -> String {
    match par.exprs.first().and_then(|e| e.expr_instance.as_ref()) {
        Some(ExprInstance::GString(text)) => text.clone(),
        other => panic!("expected a string, got {other:?}"),
    }
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): the two phases of a lock
// (lane J design section 5.5). Block 1 installs the bridge. In block 2 the depositor moves 100 into
// a fresh slot with rho:rev:wallet at the top level of its deployment and requests the lock. In
// block 3 the depositor settles, which moves the 100 from the slot into the bridge. The outcome is
// the first result of the settle and the balance of the bridge after block 3.
async fn lock_funded_in_an_earlier_block() -> LockOutcome {
    // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P9): the effects of
    // the three blocks are at the post-state roots of their records, and the node alone fixes a
    // record only when the genesis bonds one validator (window fix F22). It was
    // `.build_genesis_with_parameters(None)`.
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(
            GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(1)),
        ))
        .await
        .expect("the genesis builds");
    let mut node = TestNode::standalone(genesis)
        .await
        .expect("the node starts");
    let shard_id = node.genesis.shard_id.clone();
    let offer = |source: String, sec: crypto::rust::private_key::PrivateKey| {
        offered_deploy::source_deploy_now_full(
            source,
            Some(5_000_000),
            None,
            Some(sec),
            None,
            Some(shard_id.clone()),
        )
        .expect("the offer signs")
    };

    let bridge = offer(bridge_source(), construct_deploy::DEFAULT_SEC.clone());
    let installed = node
        .add_block_from_deploys(std::slice::from_ref(&bridge))
        .await
        .expect("the bridge block is added");
    assert!(installed
        .body
        .deploys
        .iter()
        .all(|deploy| !deploy.is_failed()));
    // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P9): the body of a
    // protocol-6 block holds the root that it attests, the state before its own deploys, so the
    // bridge publishes its URIs at the post-state root of the record of its block. The root argument
    // was `proto_util::post_state_hash(&installed),`.
    let installed_root = crate::helper::v6_network::record_post_root(
        std::slice::from_mut(&mut node),
        &installed.block_hash,
    )
    .await;
    let published = node
        .runtime_manager
        .get_data(installed_root, &deploy_id_par(&bridge))
        .await
        .expect("the bridge data reads");
    let (query_uri, lock_uri) = (query_uri(&published), lock_uri(&published));

    let deposit = offer(
        format!(
            r#"
new w(`rho:rev:wallet`), deployerId(`rho:system:deployerId`), rl(`rho:registry:lookup`),
    depositSlot, deposited, lockCh, requested in {{
  w!("transfer", (*deployerId, *depositSlot, 100), *deposited) |
  rl!(`{lock_uri}`, *lockCh) |
  for (lock <- lockCh) {{
    lock!("requestLock", 100, "0x0000000000000000000000000000000000000001", *depositSlot, *requested)
  }}
}}
"#
        ),
        construct_deploy::DEFAULT_SEC2.clone(),
    );
    let funded = node
        .add_block_from_deploys(std::slice::from_ref(&deposit))
        .await
        .expect("the deposit block is added");
    assert!(funded.body.deploys.iter().all(|deploy| !deploy.is_failed()));

    let settle = offer(
        format!(
            r#"
new rl(`rho:registry:lookup`), deployId(`rho:system:deployId`), lockCh in {{
  rl!(`{lock_uri}`, *lockCh) |
  for (lock <- lockCh) {{ lock!("settle", *deployId) }}
}}
"#
        ),
        construct_deploy::DEFAULT_SEC2.clone(),
    );
    let settled = node
        .add_block_from_deploys(std::slice::from_ref(&settle))
        .await
        .expect("the settle block is added");
    assert!(settled
        .body
        .deploys
        .iter()
        .all(|deploy| !deploy.is_failed()));
    // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P9): the settle and
    // the deposit before it are in the post-state root of the settle block's record. It was
    // `let post_state = proto_util::post_state_hash(&settled);`.
    let post_state = crate::helper::v6_network::record_post_root(
        std::slice::from_mut(&mut node),
        &settled.block_hash,
    )
    .await;
    let answers = node
        .runtime_manager
        .get_data(post_state.clone(), &deploy_id_par(&settle))
        .await
        .expect("the settle data reads");
    assert_eq!(answers.len(), 1, "{answers:?}");
    let results = list_items(&answers[0]);
    assert_eq!(results.len(), 1, "{results:?}");
    let marker = string_of(&list_items(&results[0])[0]);

    let query = construct_deploy::source_deploy_now_full(
        format!(
            r#"
new return, rl(`rho:registry:lookup`), queryCh in {{
  rl!(`{query_uri}`, *queryCh) |
  for (query <- queryCh) {{ query!("getBalance", Nil, *return) }}
}}
"#
        ),
        Some(5_000_000),
        None,
        Some(construct_deploy::DEFAULT_SEC2.clone()),
        None,
        Some(shard_id.clone()),
    )
    .expect("the balance query signs");
    // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the
    // exploratory dry run of the deploy's term, signer key and parameters, which the retired
    // wrapper `capture_results` ran. It was:
    // sed -n '364,368p' ~/.claude/plans/ca-merge-d123-pre-apply/casper__tests__util__rholang__bridge_vault_registration_test.rs
    let (replies, _) = node
        .runtime_manager
        .play_exploratory_dry_run(
            query.data.term.clone(),
            &post_state,
            Some(query.pk.clone()),
            node.adopted_policy(),
            query.data.parameters.clone(),
        )
        .await
        .expect("the balance query runs");
    assert_eq!(replies.len(), 1, "{replies:?}");
    let reply = list_items(&replies[0]);
    assert_eq!(string_of(&reply[0]), "balance:");
    let balance = match reply[1]
        .exprs
        .first()
        .and_then(|e| e.expr_instance.as_ref())
    {
        Some(ExprInstance::GBigInt(bytes)) => BigInt::from_signed_bytes_be(bytes),
        other => panic!("expected a BigInt balance, got {other:?}"),
    };
    LockOutcome { marker, balance }
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): the lock takes two
// phases on protocol 6, and its deposit is in an earlier block than its settle (lane J design
// section 5.5). The lines were:
// /// `lock` transfers into the bridge vault. `_transferTemplate` now calls
// /// `findOrCreate` on the target before `_deposit` (issue #1046), so the
// /// bridge accepts a lock whether or not it self-registered its own vault.
// /// Asserting balance (not just the reply marker) catches the case where
// /// `_deposit` lands on a different vault instance than the one `findOrCreate`
// /// later returns — the race `findOrCreate`'s global lock now prevents.
// #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
// async fn a_bridge_that_registers_its_vault_accepts_a_lock() {
//     let outcome = lock_outcome(true).await;
//     assert_eq!(outcome.marker, "bridge lock OK");
//     assert_eq!(outcome.balance, BigInt::from(100));
// }
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bridge_accepts_a_lock_funded_in_an_earlier_block() {
    let outcome = lock_funded_in_an_earlier_block().await;
    assert_eq!(outcome.marker, "bridge lock OK");
    assert_eq!(outcome.balance, BigInt::from(100));
}

// Retired by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): protocol 6 has no
// vault object for a bridge to register (FX-11 decision 2; lane J design sections 5.5 and 6.4).
// Restore the test a_bridge_without_its_vault_still_accepts_a_lock from:
// git show 3c5d4fe4c:casper/tests/util/rholang/bridge_vault_registration_test.rs
