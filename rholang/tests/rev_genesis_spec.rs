use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use crypto::rust::public_key::PublicKey;
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
use models::rhoapi::Par;
use models::rust::normalizer_env::with_deployer_id;
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::accounting::rev_stack::genesis::genesis_supply;
use rholang::rust::interpreter::accounting::rev_stack::{
    wallet_channel, CellStore, HotStoreCells, RevAmount, RevStacks, WalletOwner,
};
use rholang::rust::interpreter::rho_runtime::{RhoRuntime, RhoRuntimeImpl};
use rholang::rust::interpreter::rho_type::{
    RhoBigInt, RhoBoolean, RhoNumber, RhoString, RhoTuple2,
};
use rholang::rust::interpreter::test_utils::resources::create_runtimes;
use rholang::rust::interpreter::util::vault_address::VaultAddress;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;

fn phlo() -> Cost { Cost::create(i64::MAX, "rev genesis spec".to_string()) }

fn rand() -> Blake2b512Random { Blake2b512Random::create_from_bytes(&[]) }

struct Key {
    pk: PublicKey,
    owner: WalletOwner,
    address: String,
}

fn key() -> Key {
    let (_, pk) = Secp256k1.new_key_pair();
    let owner = WalletOwner::from_public_key(&pk).unwrap();
    let address = VaultAddress::from_public_key(&pk).unwrap().to_base58();
    Key { pk, owner, address }
}

async fn runtime() -> RhoRuntimeImpl {
    let mut kvm = InMemoryStoreManager::new();
    let store = kvm.r_space_stores().await.unwrap();
    let (runtime, _, _) = create_runtimes(store, false, &mut Vec::new()).await;
    runtime
}

fn stacks(runtime: &RhoRuntimeImpl) -> RevStacks {
    RevStacks::over_hot_store(runtime.reducer.space.hot_store().unwrap())
}

fn supply(runtime: &RhoRuntimeImpl) -> RevAmount {
    genesis_supply(&HotStoreCells(runtime.reducer.space.hot_store().unwrap())).unwrap()
}

async fn eval_as(runtime: &RhoRuntimeImpl, signer: &Key, term: &str) -> Vec<String> {
    let result = runtime
        .evaluate(term, phlo(), with_deployer_id(&signer.pk), rand())
        .await
        .unwrap();
    result.errors.iter().map(|e| e.to_string()).collect()
}

async fn take(runtime: &RhoRuntimeImpl, channel: &str) -> Vec<Par> {
    runtime
        .get_data(&RhoString::create_par(channel.to_string()))
        .await
        .into_iter()
        .flat_map(|d| d.a.pars)
        .collect()
}

fn mint_term(lines: &[(&str, i64)]) -> String {
    let list = lines
        .iter()
        .map(|(a, n)| format!("(\"{a}\", {n})"))
        .collect::<Vec<_>>()
        .join(", ");
    format!(r#"new g(`rho:rev:genesis`) in {{ g!("mint", [{list}], "out") }}"#)
}

#[tokio::test]
async fn a_user_deploy_cannot_bind_the_genesis_mint() {
    let runtime = runtime().await;
    let (alice, bob) = (key(), key());
    let errors = eval_as(&runtime, &alice, &mint_term(&[(&bob.address, 1_000)])).await;
    assert_eq!(errors.len(), 1);
    assert!(errors[0].contains("reserved for genesis"), "{errors:?}");
    assert_eq!(stacks(&runtime).balance(&bob.owner).unwrap(), 0);
    assert_eq!(supply(&runtime), 0);
}

#[tokio::test]
async fn genesis_mints_one_stack_per_wallet_and_records_the_supply() {
    let runtime = runtime().await;
    let _genesis = runtime.enter_genesis_phase();
    let (genesis, alice, bob) = (key(), key(), key());
    let term = mint_term(&[
        (&alice.address, 700),
        (&bob.address, 200),
        (&alice.address, 100),
    ]);
    assert!(eval_as(&runtime, &genesis, &term).await.is_empty());
    let out = take(&runtime, "out").await;
    let (ok, value) = RhoTuple2::unapply(&out[0]).unwrap();
    assert_eq!(RhoBoolean::unapply(&ok), Some(true));
    assert_eq!(RhoNumber::unapply(&value), Some(1_000));

    let stacks = stacks(&runtime);
    assert_eq!(stacks.balance(&alice.owner).unwrap(), 800);
    assert_eq!(stacks.balance(&bob.owner).unwrap(), 200);
    let hot = runtime.reducer.space.hot_store().unwrap();
    for owner in [&alice.owner, &bob.owner] {
        let channel = rholang::rust::interpreter::accounting::rev_stack::wallet_channel(owner);
        assert_eq!(hot.get_data(&channel).len(), 1);
    }
    assert_eq!(supply(&runtime), 1_000);

    assert!(
        eval_as(&runtime, &genesis, &mint_term(&[(&bob.address, 50)]))
            .await
            .is_empty()
    );
    assert_eq!(supply(&runtime), 1_050);
    assert_eq!(stacks.balance(&bob.owner).unwrap(), 250);
}

#[tokio::test]
async fn genesis_installs_the_hook_authority_and_a_noop_rev_hook() {
    use rholang::rust::interpreter::accounting::rev_stack::hooks::{
        hook_authority, rev_hook, RevHook,
    };
    let runtime = runtime().await;
    let (genesis, alice, bob) = (key(), key(), key());
    let term = format!(
        r#"new g(`rho:rev:genesis`) in {{ g!("hooks", (2, ["{}", "{}"]), "out") }}"#,
        alice.address, bob.address
    );
    let refused = eval_as(&runtime, &genesis, &term).await;
    assert!(refused[0].contains("reserved for genesis"), "{refused:?}");
    let _genesis = runtime.enter_genesis_phase();
    assert!(eval_as(&runtime, &genesis, &term).await.is_empty());
    let cells = HotStoreCells(runtime.reducer.space.hot_store().unwrap());
    let authority = hook_authority(&cells).unwrap().unwrap();
    assert_eq!(authority.threshold(), 2);
    assert_eq!(authority.members().len(), 2);
    assert!(authority.authorizes(&[alice.owner.clone(), bob.owner.clone()]));
    assert_eq!(rev_hook(&cells).unwrap(), Some(RevHook::Noop));
}

#[tokio::test]
async fn a_malformed_line_mints_nothing() {
    let runtime = runtime().await;
    let _genesis = runtime.enter_genesis_phase();
    let (genesis, alice) = (key(), key());
    let term = mint_term(&[(&alice.address, 10), ("not-an-address", 5)]);
    assert!(eval_as(&runtime, &genesis, &term).await.is_empty());
    let out = take(&runtime, "out").await;
    let (ok, _) = RhoTuple2::unapply(&out[0]).unwrap();
    assert_eq!(RhoBoolean::unapply(&ok), Some(false));
    assert_eq!(stacks(&runtime).balance(&alice.owner).unwrap(), 0);
    assert_eq!(supply(&runtime), 0);
}

#[tokio::test]
async fn genesis_mints_the_bonds_onto_native_bond_stacks_once() {
    use rholang::rust::interpreter::accounting::rev_stack::bond::bond_balance;
    use rholang::rust::interpreter::accounting::rev_stack::genesis::legacy_bonds;
    let runtime = runtime().await;
    let _genesis = runtime.enter_genesis_phase();
    let (genesis, alice, v1, v2) = (key(), key(), key(), key());
    assert!(
        eval_as(&runtime, &genesis, &mint_term(&[(&alice.address, 100)]))
            .await
            .is_empty()
    );
    let bonds = format!(
        r#"new g(`rho:rev:genesis`) in {{ g!("bonds", [("{}".hexToBytes(), 30), ("{}".hexToBytes(), 10)], "out") }}"#,
        hex::encode(&v1.pk.bytes),
        hex::encode(&v2.pk.bytes)
    );
    assert!(eval_as(&runtime, &genesis, &bonds).await.is_empty());
    let cells = HotStoreCells(runtime.reducer.space.hot_store().unwrap());
    assert_eq!(supply(&runtime), 140);
    assert_eq!(legacy_bonds(&cells).unwrap(), 0);
    let store = std::sync::Arc::new(cells);
    assert_eq!(bond_balance(store.clone(), &v1.pk.bytes).unwrap(), 30);
    assert_eq!(bond_balance(store, &v2.pk.bytes).unwrap(), 10);
    assert!(eval_as(&runtime, &genesis, &bonds).await.is_empty());
    assert_eq!(supply(&runtime), 140);
}

fn through_lookup(urn: &str, command: &str, arg: &str) -> String {
    format!(
        r#"new lookup(`rho:internal:registry_lookup`), ret in {{
             lookup!("{urn}", *ret) |
             for (target <- ret) {{ @"found"!(true) | target!("{command}", {arg}, "out") }}
           }}"#
    )
}

#[tokio::test]
async fn a_user_deploy_cannot_mint_through_the_registry_lookup() {
    let runtime = runtime().await;
    let alice = key();
    let term = through_lookup(
        "rho:rev:genesis",
        "mint",
        &format!(r#"[("{}", 1000000)]"#, alice.address),
    );
    let errors = eval_as(&runtime, &alice, &term).await;
    assert!(take(&runtime, "found").await.is_empty(), "{errors:?}");
    assert!(!errors.is_empty());
    assert_eq!(stacks(&runtime).balance(&alice.owner).unwrap(), 0);
    assert_eq!(supply(&runtime), 0);
}

#[tokio::test]
async fn a_user_deploy_cannot_mint_bonds_through_the_registry_lookup() {
    let runtime = runtime().await;
    let alice = key();
    let term = through_lookup(
        "rho:rev:genesis",
        "bonds",
        &format!(
            r#"[("{}".hexToBytes(), 1000000)]"#,
            hex::encode(&alice.pk.bytes)
        ),
    );
    let errors = eval_as(&runtime, &alice, &term).await;
    assert!(take(&runtime, "found").await.is_empty(), "{errors:?}");
    assert!(!errors.is_empty());
    assert_eq!(supply(&runtime), 0);
}

#[tokio::test]
async fn a_user_deploy_cannot_reach_an_fs_native_urn_through_the_registry_lookup() {
    let runtime = runtime().await;
    let alice = key();
    let urn = format!(
        "{}removeDir",
        rholang::rust::interpreter::io::FS_NATIVE_URN_PREFIX_VERSIONED
    );
    let errors = eval_as(&runtime, &alice, &through_lookup(&urn, "x", "Nil")).await;
    assert!(take(&runtime, "found").await.is_empty(), "{errors:?}");
    assert!(!errors.is_empty());
}

#[tokio::test]
async fn lifting_the_fs_filter_alone_does_not_expose_the_genesis_mint() {
    let runtime = runtime().await;
    runtime.disable_fs_native_urn_filter();
    let alice = key();
    let errors = eval_as(&runtime, &alice, &mint_term(&[(&alice.address, 1_000)])).await;
    assert!(
        errors.iter().any(|e| e.contains("reserved for genesis")),
        "{errors:?}"
    );
    let term = through_lookup(
        "rho:rev:genesis",
        "mint",
        &format!(r#"[("{}", 1000)]"#, alice.address),
    );
    let errors = eval_as(&runtime, &alice, &term).await;
    assert!(
        errors.iter().any(|e| e.contains("reserved for genesis")),
        "{errors:?}"
    );
    assert!(take(&runtime, "found").await.is_empty());
    assert_eq!(stacks(&runtime).balance(&alice.owner).unwrap(), 0);
    assert_eq!(supply(&runtime), 0);
}

#[tokio::test]
async fn a_genesis_handle_kept_past_genesis_is_refused_by_the_handler() {
    let runtime = runtime().await;
    let alice = key();
    {
        let _genesis = runtime.enter_genesis_phase();
        let errors = eval_as(
            &runtime,
            &alice,
            r#"new g(`rho:rev:genesis`) in { @"kept"!(*g) }"#,
        )
        .await;
        assert!(errors.is_empty(), "{errors:?}");
    }
    assert!(!runtime.in_genesis_phase());
    let term = format!(
        r#"for (g <- @"kept") {{ g!("mint", [("{}", 1000)], "out") }}"#,
        alice.address
    );
    let errors = eval_as(&runtime, &alice, &term).await;
    assert!(
        errors.iter().any(|e| e.contains("only during genesis")),
        "{errors:?}"
    );
    assert!(take(&runtime, "out").await.is_empty());
    assert_eq!(stacks(&runtime).balance(&alice.owner).unwrap(), 0);
    assert_eq!(supply(&runtime), 0);
}

fn pow2(bits: usize) -> RevAmount {
    RevAmount::from_biguint(&(num_bigint::BigUint::from(1u8) << bits)).unwrap()
}

fn literal(amount: RevAmount) -> String {
    match amount.to_i64() {
        Some(small) => small.to_string(),
        None => format!("{amount}n"),
    }
}

fn genesis_call(command: &str, items: &[String], out: &str) -> String {
    format!(
        r#"new g(`rho:rev:genesis`) in {{ g!("{command}", [{}], "{out}") }}"#,
        items.join(", ")
    )
}

fn wallet_line(key: &Key, amount: &str) -> String { format!("(\"{}\", {amount})", key.address) }

fn bond_line(key: &Key, amount: &str) -> String {
    format!(
        "(\"{}\".hexToBytes(), {amount})",
        hex::encode(&key.pk.bytes)
    )
}

async fn answer(runtime: &RhoRuntimeImpl, out: &str) -> (bool, Par) {
    let reply = take(runtime, out).await;
    assert_eq!(reply.len(), 1, "one answer on {out}");
    let (ok, value) = RhoTuple2::unapply(&reply[0]).unwrap();
    (RhoBoolean::unapply(&ok).unwrap(), value)
}

async fn amounts(runtime: &RhoRuntimeImpl, signer: &Key, bits: i64, out: &str) -> bool {
    let term = format!(r#"new g(`rho:rev:genesis`) in {{ g!("amounts", {bits}, "{out}") }}"#);
    assert!(eval_as(runtime, signer, &term).await.is_empty());
    answer(runtime, out).await.0
}

async fn install_wide_amounts(runtime: &RhoRuntimeImpl, signer: &Key) {
    assert!(amounts(runtime, signer, 256, "amounts").await);
}

#[tokio::test]
async fn a_genesis_without_the_amount_rules_keeps_the_signed_64_bit_rules() {
    let runtime = runtime().await;
    let _genesis = runtime.enter_genesis_phase();
    let (genesis, alice, v1) = (key(), key(), key());
    let largest = i64::MAX.to_string();
    for (out, term) in [
        (
            "w-big",
            genesis_call("mint", &[wallet_line(&alice, "1n")], "w-big"),
        ),
        (
            "b-big",
            genesis_call("bonds", &[bond_line(&v1, "1n")], "b-big"),
        ),
    ] {
        assert!(eval_as(&runtime, &genesis, &term).await.is_empty());
        assert!(!answer(&runtime, out).await.0, "{out}");
    }
    let term = genesis_call("mint", &[wallet_line(&alice, &largest)], "largest");
    assert!(eval_as(&runtime, &genesis, &term).await.is_empty());
    assert!(answer(&runtime, "largest").await.0);
    let term = genesis_call("bonds", &[bond_line(&v1, "1")], "over");
    assert!(eval_as(&runtime, &genesis, &term).await.is_empty());
    assert!(!answer(&runtime, "over").await.0);
    assert_eq!(supply(&runtime), i64::MAX as u64);
    assert_eq!(bond_of(&runtime, &v1), 0);
}

#[tokio::test]
async fn the_amount_rules_install_once_and_only_before_the_first_mint() {
    let late = runtime().await;
    let _genesis = late.enter_genesis_phase();
    let (genesis, alice) = (key(), key());
    let mint = genesis_call("mint", &[wallet_line(&alice, "1")], "first");
    assert!(eval_as(&late, &genesis, &mint).await.is_empty());
    assert!(answer(&late, "first").await.0);
    assert!(!amounts(&late, &genesis, 256, "late").await);

    let runtime = runtime().await;
    let _genesis = runtime.enter_genesis_phase();
    assert!(!amounts(&runtime, &genesis, 128, "other").await);
    assert!(amounts(&runtime, &genesis, 256, "once").await);
    assert!(!amounts(&runtime, &genesis, 256, "twice").await);
}

async fn credits(runtime: &RhoRuntimeImpl, signer: &Key, rules: &str, out: &str) -> bool {
    let term = format!(r#"new g(`rho:rev:genesis`) in {{ g!("credits", {rules}, "{out}") }}"#);
    assert!(eval_as(runtime, signer, &term).await.is_empty());
    answer(runtime, out).await.0
}

#[tokio::test]
async fn the_credit_rules_install_once_and_only_before_the_first_mint() {
    let late = runtime().await;
    let _genesis = late.enter_genesis_phase();
    let (genesis, alice) = (key(), key());
    let mint = genesis_call("mint", &[wallet_line(&alice, "1")], "first");
    assert!(eval_as(&late, &genesis, &mint).await.is_empty());
    assert!(answer(&late, "first").await.0);
    assert!(!credits(&late, &genesis, r#""combined""#, "late").await);

    let runtime = runtime().await;
    let _genesis = runtime.enter_genesis_phase();
    assert!(!credits(&runtime, &genesis, r#""separate""#, "other").await);
    assert!(!credits(&runtime, &genesis, "1", "number").await);
    assert!(credits(&runtime, &genesis, r#""combined""#, "once").await);
    assert!(!credits(&runtime, &genesis, r#""combined""#, "twice").await);
}

#[tokio::test]
async fn a_wallet_holds_one_cell_for_all_its_credits_only_under_the_combined_rules() {
    for (combined, cells) in [(false, 3), (true, 1)] {
        let runtime = runtime().await;
        let _genesis = runtime.enter_genesis_phase();
        let (genesis, alice) = (key(), key());
        if combined {
            assert!(credits(&runtime, &genesis, r#""combined""#, "rules").await);
        }
        let hot = std::sync::Arc::new(HotStoreCells(runtime.reducer.space.hot_store().unwrap()));
        let stacks = RevStacks::new(hot.clone());
        for amount in [5u64, 7, 11] {
            stacks
                .deposit(&alice.owner, RevAmount::from(amount))
                .unwrap();
        }
        let channel = wallet_channel(&alice.owner);
        assert_eq!(hot.get_data(&channel).len(), cells, "combined: {combined}");
        assert_eq!(stacks.balance(&alice.owner).unwrap(), 23);
        assert_eq!(
            stacks.spend(&alice.owner, RevAmount::from(3u64)).unwrap(),
            20
        );
    }
}

fn bond_of(runtime: &RhoRuntimeImpl, key: &Key) -> RevAmount {
    rholang::rust::interpreter::accounting::rev_stack::bond::bond_balance(
        std::sync::Arc::new(HotStoreCells(runtime.reducer.space.hot_store().unwrap())),
        &key.pk.bytes,
    )
    .unwrap()
}

#[tokio::test]
async fn genesis_carries_wallets_and_bonds_above_the_signed_64_bit_bound_exactly() {
    let runtime = runtime().await;
    let _genesis = runtime.enter_genesis_phase();
    let (genesis, alice, bob, v1, v2) = (key(), key(), key(), key(), key());
    install_wide_amounts(&runtime, &genesis).await;
    let five_tokens = RevAmount::from(5_000_000_000_000_000_000u64);
    let above_i64 = RevAmount::from(i64::MAX as u64 + 1);
    let above_u64 = RevAmount::from(u64::MAX as u128 + 1);
    let wallets = genesis_call(
        "mint",
        &[
            wallet_line(&alice, &literal(five_tokens)),
            wallet_line(&bob, &literal(above_u64)),
        ],
        "w",
    );
    assert!(eval_as(&runtime, &genesis, &wallets).await.is_empty());
    let (ok, _) = answer(&runtime, "w").await;
    assert!(ok);
    let bonds = genesis_call(
        "bonds",
        &[
            bond_line(&v1, &literal(five_tokens)),
            bond_line(&v2, &literal(above_i64)),
        ],
        "b",
    );
    assert!(eval_as(&runtime, &genesis, &bonds).await.is_empty());
    let (ok, value) = answer(&runtime, "b").await;
    assert!(ok);
    let total = RevAmount::checked_sum([five_tokens, above_u64, five_tokens, above_i64]).unwrap();
    assert_eq!(RhoBigInt::unapply(&value), Some(total.to_bigint()));
    assert_eq!(RhoNumber::unapply(&value), None);

    let stacks = stacks(&runtime);
    assert_eq!(stacks.balance(&alice.owner).unwrap(), five_tokens);
    assert_eq!(stacks.balance(&bob.owner).unwrap(), above_u64);
    assert_eq!(bond_of(&runtime, &v1), five_tokens);
    assert_eq!(bond_of(&runtime, &v2), above_i64);
    assert_eq!(supply(&runtime), total);
    assert!(
        five_tokens.checked_add(five_tokens).unwrap() > RevAmount::from(i64::MAX as u64),
        "five tokens in a wallet and five in a bond pass the old bound together"
    );
}

#[tokio::test]
async fn genesis_reaches_a_supply_of_exactly_two_to_the_256_minus_one() {
    let runtime = runtime().await;
    let _genesis = runtime.enter_genesis_phase();
    let (genesis, alice, bob, v1) = (key(), key(), key(), key());
    install_wide_amounts(&runtime, &genesis).await;
    let half = pow2(255);
    let rest = RevAmount::MAX.checked_sub(half).unwrap();
    let wallets = genesis_call("mint", &[wallet_line(&alice, &literal(half))], "w");
    assert!(eval_as(&runtime, &genesis, &wallets).await.is_empty());
    assert!(answer(&runtime, "w").await.0);
    let bonds = genesis_call("bonds", &[bond_line(&v1, &literal(rest))], "b");
    assert!(eval_as(&runtime, &genesis, &bonds).await.is_empty());
    let (ok, value) = answer(&runtime, "b").await;
    assert!(ok);
    assert_eq!(RhoBigInt::unapply(&value), Some(RevAmount::MAX.to_bigint()));
    assert_eq!(supply(&runtime), RevAmount::MAX);
    assert_eq!(stacks(&runtime).balance(&alice.owner).unwrap(), half);
    assert_eq!(bond_of(&runtime, &v1), rest);

    let one_more = genesis_call("mint", &[wallet_line(&bob, "1")], "over");
    assert!(eval_as(&runtime, &genesis, &one_more).await.is_empty());
    assert!(!answer(&runtime, "over").await.0);
    assert_eq!(stacks(&runtime).balance(&bob.owner).unwrap(), 0);
    assert_eq!(supply(&runtime), RevAmount::MAX);
}

#[tokio::test]
async fn genesis_refuses_an_overflowing_supply_before_it_writes_anything() {
    let half = pow2(255);
    let cases: [(&str, bool); 3] = [("wallets", true), ("bonds", false), ("combined", true)];
    for (case, wallets_first) in cases {
        let runtime = runtime().await;
        let _genesis = runtime.enter_genesis_phase();
        let (genesis, alice, bob, v1, v2) = (key(), key(), key(), key(), key());
        install_wide_amounts(&runtime, &genesis).await;
        let refused = match case {
            "wallets" => genesis_call(
                "mint",
                &[
                    wallet_line(&alice, &literal(half)),
                    wallet_line(&bob, &literal(half)),
                ],
                "out",
            ),
            "bonds" => genesis_call(
                "bonds",
                &[
                    bond_line(&v1, &literal(half)),
                    bond_line(&v2, &literal(half)),
                ],
                "out",
            ),
            _ => {
                let first = genesis_call("mint", &[wallet_line(&alice, &literal(half))], "first");
                assert!(eval_as(&runtime, &genesis, &first).await.is_empty());
                assert!(answer(&runtime, "first").await.0);
                genesis_call("bonds", &[bond_line(&v1, &literal(half))], "out")
            }
        };
        assert!(
            eval_as(&runtime, &genesis, &refused).await.is_empty(),
            "{case}"
        );
        assert!(!answer(&runtime, "out").await.0, "{case}");
        let expected = if case == "combined" {
            half
        } else {
            RevAmount::ZERO
        };
        assert_eq!(supply(&runtime), expected, "{case}");
        assert_eq!(
            stacks(&runtime).balance(&alice.owner).unwrap(),
            if wallets_first && case == "combined" {
                half
            } else {
                RevAmount::ZERO
            },
            "{case}"
        );
        assert_eq!(stacks(&runtime).balance(&bob.owner).unwrap(), 0, "{case}");
        assert_eq!(bond_of(&runtime, &v1), 0, "{case}");
        assert_eq!(bond_of(&runtime, &v2), 0, "{case}");
    }
}

#[tokio::test]
async fn genesis_refuses_negative_and_too_wide_amounts() {
    let runtime = runtime().await;
    let _genesis = runtime.enter_genesis_phase();
    let (genesis, alice, v1) = (key(), key(), key());
    install_wide_amounts(&runtime, &genesis).await;
    let too_wide = format!("{}n", RevAmount::MAX.to_biguint() + 1u8);
    for (i, amount) in ["-1", "-1n", "0", "0n", too_wide.as_str()]
        .iter()
        .enumerate()
    {
        let out = format!("w{i}");
        let term = genesis_call("mint", &[wallet_line(&alice, amount)], &out);
        assert!(eval_as(&runtime, &genesis, &term).await.is_empty());
        assert!(!answer(&runtime, &out).await.0, "{amount}");
        let out = format!("b{i}");
        let term = genesis_call("bonds", &[bond_line(&v1, amount)], &out);
        assert!(eval_as(&runtime, &genesis, &term).await.is_empty());
        assert!(!answer(&runtime, &out).await.0, "{amount}");
    }
    assert_eq!(stacks(&runtime).balance(&alice.owner).unwrap(), 0);
    assert_eq!(bond_of(&runtime, &v1), 0);
    assert_eq!(supply(&runtime), 0);
}

#[tokio::test]
async fn a_balance_call_on_a_wallet_with_a_missing_leaf_stops_without_a_reply() {
    let mut kvm = InMemoryStoreManager::new();
    let store = kvm.r_space_stores().await.unwrap();
    let cold = store.cold.clone();
    let (mut runtime, _, _) = create_runtimes(store, false, &mut Vec::new()).await;
    let alice = key();
    let leaves_before: std::collections::HashSet<_> = cold.to_map().unwrap().into_keys().collect();
    stacks(&runtime)
        .deposit(&alice.owner, RevAmount::from(10u64))
        .unwrap();
    let funded = runtime.create_checkpoint().await.root;
    let wallet_leaves: Vec<_> = cold
        .to_map()
        .unwrap()
        .into_iter()
        .filter(|(k, _)| !leaves_before.contains(k))
        .collect();
    assert_eq!(wallet_leaves.len(), 1);
    let term = format!(
        r#"new w(`rho:rev:wallet`) in {{ w!("balance", "{}", "out") }}"#,
        alice.address
    );

    cold.delete(wallet_leaves.iter().map(|(k, _)| k.clone()).collect())
        .unwrap();
    runtime.reset(&funded).await.unwrap();
    let errors = eval_as(&runtime, &alice, &term).await;
    assert!(
        errors
            .iter()
            .any(|e| e.contains("REV state is unavailable")),
        "got: {errors:?}"
    );
    assert!(take(&runtime, "out").await.is_empty());

    cold.put(wallet_leaves).unwrap();
    runtime.reset(&funded).await.unwrap();
    assert!(eval_as(&runtime, &alice, &term).await.is_empty());
    let (ok, balance) = answer(&runtime, "out").await;
    assert!(ok);
    assert_eq!(RhoNumber::unapply(&balance), Some(10));
}
