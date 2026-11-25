use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use num_bigint::BigInt;
use proptest::prelude::*;
use shared::rust::token_amount::TokenAmount;

use super::*;
use crate::rust::util::rholang::costacc::supply::PurseInventory;

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the captured minimum is a U256 token
// amount. It was:
// fn captured_context_result(
//     minimum: u64,
fn captured_context_result(
    minimum: U256,
    version: u64,
    shard: &[u8],
    adopted: &CasperShardConf,
) -> Result<(), DirectWalletPolicySnapshotError> {
    use rholang::rust::interpreter::accounting::phlo_controls::{
        check_phlo_controls, PhloEnvironment, PhloSchedule, SignedPhloControls,
    };

    let schedule = PhloSchedule {
        commitment: [1; 32],
        environment: PhloEnvironment {
            protocol_version: version,
            network: b"test",
            shard,
            asset: b"REV",
            unit: b"phlo",
            decimal_scale: 8,
        },
        weights: &[1],
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the schedule price is the
        // largest token amount. It was:
        // actual_price: u64::MAX,
        actual_price: U256::MAX,
    };
    let schedules = [schedule];
    let controls = check_phlo_controls(
        schedule.environment,
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the machine maximum and the
        // ceilings are the largest token amount, so every minimum of dev's range passes the numeric
        // bounds. It was:
        // minimum,
        // u64::MAX,
        // SignedPhloControls {
        //     limit: 0,
        //     price_ceiling: u64::MAX,
        //     required_owner_ceilings: &[u64::MAX],
        minimum,
        U256::MAX,
        SignedPhloControls {
            limit: 0,
            price_ceiling: U256::MAX,
            required_owner_ceilings: &[U256::MAX],
            permitted_schedules: &schedules,
        },
        schedule,
        0,
    )
    .unwrap();
    check_adopted_chain_context(controls, adopted)
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the controls carry every minimum of
// dev's range, so no minimum is invalid, and the test helper for the smallest minimum above
// u64::MAX is retired. It was:
// /// Added by the dev merge of 2026-11-18 (DR-138, P-PRICE): the smallest
// /// minimum price that the u64 controls cannot carry.
// fn beyond_u64() -> TokenAmount {
//     TokenAmount::new(BigInt::from(u64::MAX) + 1).expect("2^64 is a token amount")
// }

// Added by the dev merge of 2026-11-18 (DR-138 item 22): the boundary minimum prices of
// plan section 5.3, from 0 to 2^256-1.
fn boundary_minimums() -> [U256; 7] {
    let two_to_the_128 = U256::from_u128(u128::MAX)
        .checked_add(U256::ONE)
        .expect("2^128 is a token amount");
    [
        U256::ZERO,
        U256::ONE,
        U256::from_u64(i64::MAX as u64),
        U256::from_u64(1 << 63),
        U256::from_u128(1 << 64),
        two_to_the_128,
        U256::MAX,
    ]
}

// Added by the dev merge of 2026-11-18 (DR-138 item 22): a minimum that differs from
// `minimum`; the successor wraps to zero at 2^256-1.
fn other_minimum(minimum: U256) -> U256 { minimum.checked_add(U256::ONE).unwrap_or(U256::ZERO) }

// Added by the dev merge of 2026-11-18 (DR-138 item 22): minimum prices across the full
// width of dev's `TokenAmount` as U256 token amounts.
fn full_width_price() -> impl Strategy<Value = U256> { full_width_minimum().prop_map(U256::from) }

/// Added by the dev merge of 2026-11-18 (DR-138 item 22): adopted minimum
/// prices across the full width of dev's `TokenAmount`, half of them in the
/// u64 range; the controls carry each of them as a U256 token amount.
fn full_width_minimum() -> impl Strategy<Value = TokenAmount> {
    prop_oneof![
        any::<u64>().prop_map(TokenAmount::from),
        prop::collection::vec(any::<u8>(), 32).prop_map(|bytes| {
            TokenAmount::from_wire(&bytes).expect("32 bytes encode a token amount")
        }),
    ]
}

#[test]
fn adopted_chain_context_rejects_each_mismatch_and_invalid_adoption() {
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the adopted minimum is dev's
    // `TokenAmount`, the captured minimum is the same U256 token amount, and the minimums are the
    // boundary values of plan section 5.3, 2^64, 2^128 and 2^256-1 among them, which the controls
    // now accept. The pre-merge code was:
    // for minimum in [0, 1, i64::MAX] {
    for minimum in boundary_minimums() {
        for version in [0, 6, i64::MAX] {
            let adopted = CasperShardConf {
                // min_phlo_price: minimum,
                min_phlo_price: TokenAmount::from(minimum),
                casper_version: version,
                shard_name: "root/子".into(),
                ..CasperShardConf::new()
            };
            // let (minimum, version) = (minimum as u64, version as u64);
            let version = version as u64;
            assert!(captured_context_result(
                minimum,
                version,
                adopted.shard_name.as_bytes(),
                &adopted
            )
            .is_ok());
            assert!(matches!(
                captured_context_result(
                    other_minimum(minimum),
                    version,
                    adopted.shard_name.as_bytes(),
                    &adopted
                ),
                Err(DirectWalletPolicySnapshotError::ChainMinimumMismatch)
            ));
            assert!(matches!(
                captured_context_result(
                    minimum,
                    version + 1,
                    adopted.shard_name.as_bytes(),
                    &adopted
                ),
                Err(DirectWalletPolicySnapshotError::ChainVersionMismatch)
            ));
            assert!(matches!(
                captured_context_result(minimum, version, b"another-shard", &adopted),
                Err(DirectWalletPolicySnapshotError::ChainShardMismatch)
            ));
            for invalid in [
                // Changed by the dev merge of 2026-11-18 (DR-138 item 22): a `TokenAmount` cannot
                // be negative, and the controls carry every `TokenAmount` minimum, so no minimum is
                // an invalid chain context; the minimums of section 5.3 above are accepted. The
                // pre-merge code was:
                // CasperShardConf {
                //     min_phlo_price: -1,
                //     ..adopted.clone()
                // },
                CasperShardConf {
                    casper_version: -1,
                    ..adopted.clone()
                },
                CasperShardConf {
                    shard_name: String::new(),
                    ..adopted.clone()
                },
            ] {
                assert!(matches!(
                    captured_context_result(
                        minimum,
                        version,
                        adopted.shard_name.as_bytes(),
                        &invalid
                    ),
                    Err(DirectWalletPolicySnapshotError::InvalidChainContext)
                ));
            }
        }
    }
}

proptest! {
    #[test]
    fn genesis_minimum_matches_the_formal_equality(
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the adopted and the genesis
        // minimums span the full width of dev's `TokenAmount`, and the genesis minimum is a U256
        // token amount. The pre-merge code was:
        // genesis_minimum in any::<u64>(), adopted_minimum in any::<i64>(),
        genesis_minimum in full_width_price(), adopted_minimum in full_width_minimum(),
        equal in any::<bool>(),
    ) {
        // let genesis_minimum = if equal { adopted_minimum as u64 } else { genesis_minimum };
        // let adopted = CasperShardConf { min_phlo_price: adopted_minimum, ..CasperShardConf::new() };
        // prop_assert_eq!(check_genesis_minimum(genesis_minimum, &adopted).is_ok(),
        //     i128::from(genesis_minimum) == i128::from(adopted_minimum));
        let genesis_minimum = match equal {
            true => U256::from(adopted_minimum.clone()),
            false => genesis_minimum,
        };
        let adopted = CasperShardConf { min_phlo_price: adopted_minimum, ..CasperShardConf::new() };
        prop_assert_eq!(check_genesis_minimum(genesis_minimum, &adopted).is_ok(),
            BigInt::from(genesis_minimum) == *adopted.min_phlo_price.as_bigint());
    }

    #[test]
    fn adopted_chain_context_matches_the_formal_equalities(
        // Changed by the dev merge of 2026-11-18 (DR-138, P-PRICE): the adopted
        // minimum spans the full width of dev's `TokenAmount`.
        // adopted_minimum in any::<i64>(),
        adopted_minimum in full_width_minimum(),
        adopted_version in any::<i64>(),
        shard in ".{0,32}",
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the alternate minimum spans the
        // full width of dev's `TokenAmount`. It was:
        // alternate_minimum in any::<u64>(),
        alternate_minimum in full_width_price(),
        alternate_version in any::<u64>(),
        alternate_shard in prop::collection::vec(any::<u8>(), 0..64),
        change_minimum in any::<bool>(),
        change_version in any::<bool>(),
        change_shard in any::<bool>(),
    ) {
        // let captured_minimum = if change_minimum { alternate_minimum } else { adopted_minimum as u64 };
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the captured minimum is the
        // adopted `TokenAmount` as a U256 token amount, with no fallback for a minimum above
        // u64::MAX. It was:
        // let captured_minimum = match change_minimum {
        //     true => alternate_minimum,
        //     false => u64::try_from(adopted_minimum.as_bigint()).unwrap_or(alternate_minimum),
        // };
        let captured_minimum = match change_minimum {
            true => alternate_minimum,
            false => U256::from(adopted_minimum.clone()),
        };
        let captured_version = if change_version { alternate_version } else { adopted_version as u64 };
        let captured_shard = if change_shard { alternate_shard.as_slice() } else { shard.as_bytes() };
        let adopted = CasperShardConf {
            min_phlo_price: adopted_minimum,
            casper_version: adopted_version,
            shard_name: shard.clone(),
            ..CasperShardConf::new()
        };
        // let expected = i128::from(captured_minimum) == i128::from(adopted_minimum)
        let expected = BigInt::from(captured_minimum) == *adopted.min_phlo_price.as_bigint()
            && i128::from(captured_version) == i128::from(adopted_version)
            && !shard.is_empty()
            && captured_shard == shard.as_bytes();
        prop_assert_eq!(captured_context_result(captured_minimum, captured_version, captured_shard, &adopted).is_ok(), expected);
    }
}

type ReadResult<'a, T> = Pin<Box<dyn Future<Output = Result<T, CasperError>> + Send + 'a>>;

struct Reader {
    values: [Option<MonetaryCursor>; 2],
    calls: AtomicUsize,
    active: AtomicUsize,
    maximum: AtomicUsize,
    changed: AtomicBool,
    change_after_read: bool,
    failure: Option<usize>,
}

impl Reader {
    fn new(values: [Option<MonetaryCursor>; 2]) -> Self {
        Self {
            values,
            calls: AtomicUsize::new(0),
            active: AtomicUsize::new(0),
            maximum: AtomicUsize::new(0),
            changed: AtomicBool::new(false),
            change_after_read: false,
            failure: None,
        }
    }
}

struct ActiveRead<'a>(&'a AtomicUsize);

impl Drop for ActiveRead<'_> {
    fn drop(&mut self) { self.0.fetch_sub(1, Ordering::SeqCst); }
}

impl SupplyReader for Reader {
    fn pre_state_root(&self) -> [u8; 32] {
        if self.changed.load(Ordering::SeqCst) {
            [2; 32]
        } else {
            [1; 32]
        }
    }

    fn read_monetary_cursor(
        &self,
        scope: [u8; 32],
        _: NonZeroUsize,
    ) -> ReadResult<'_, Option<MonetaryCursor>> {
        Box::pin(async move {
            let index = if scope == [3; 32] {
                0
            } else if scope == [4; 32] {
                1
            } else {
                panic!("unexpected scope")
            };
            self.calls.fetch_add(1, Ordering::SeqCst);
            let active = self.active.fetch_add(1, Ordering::SeqCst) + 1;
            let _guard = ActiveRead(&self.active);
            self.maximum.fetch_max(active, Ordering::SeqCst);
            tokio::task::yield_now().await;
            if self.change_after_read {
                self.changed.store(true, Ordering::SeqCst);
            }
            if self.failure == Some(index) {
                return Err(CasperError::RuntimeError("cursor read failed".into()));
            }
            Ok(self.values[index])
        })
    }

    fn read_purse<'a>(&'a self, _: &'a CostSignature) -> ReadResult<'a, PurseInventory> {
        panic!("unexpected purse query")
    }
}

#[tokio::test]
async fn cursor_pair_preserves_presence_roles_and_bounded_parallelism() {
    let count = NonZeroUsize::new(3).unwrap();
    for values in [[None, Some(MonetaryCursor::INITIAL)], [
        Some(MonetaryCursor::new(7, 2, count).unwrap()),
        None,
    ]] {
        for parallel in [1, 2, usize::MAX] {
            let reader = Reader::new(values);
            assert_eq!(
                read_cursor_pair(
                    &reader,
                    [1; 32],
                    [[3; 32], [4; 32]],
                    count,
                    NonZeroUsize::new(parallel).unwrap()
                )
                .await
                .unwrap(),
                values
            );
            assert_eq!(reader.calls.load(Ordering::SeqCst), 2);
            assert_eq!(reader.maximum.load(Ordering::SeqCst), parallel.min(2));
            assert_eq!(reader.active.load(Ordering::SeqCst), 0);
        }
    }
}

#[tokio::test]
async fn cursor_pair_rejects_wrong_roots_collisions_bad_positions_and_read_failures() {
    let count = NonZeroUsize::new(2).unwrap();
    let reader = Reader::new([None, None]);
    assert!(matches!(
        read_cursor_pair(&reader, [9; 32], [[3; 32], [4; 32]], count, count).await,
        Err(DirectWalletPolicySnapshotError::Wallet(
            DirectWalletSnapshotError::WrongPreState
        ))
    ));
    assert!(matches!(
        read_cursor_pair(&reader, [1; 32], [[3; 32], [3; 32]], count, count).await,
        Err(DirectWalletPolicySnapshotError::ScopeCollision)
    ));
    assert_eq!(reader.calls.load(Ordering::SeqCst), 0);
    let mut changed = Reader::new([None, None]);
    changed.change_after_read = true;
    assert!(matches!(
        read_cursor_pair(&changed, [1; 32], [[3; 32], [4; 32]], count, count).await,
        Err(DirectWalletPolicySnapshotError::Wallet(
            DirectWalletSnapshotError::WrongPreState
        ))
    ));
    for index in 0..2 {
        let mut failed = Reader::new([None, None]);
        failed.failure = Some(index);
        assert!(matches!(
            read_cursor_pair(&failed, [1; 32], [[3; 32], [4; 32]], count, count).await,
            Err(DirectWalletPolicySnapshotError::Read(_))
        ));
        assert_eq!(failed.active.load(Ordering::SeqCst), 0);
        let mut values = [None, None];
        values[index] = Some(MonetaryCursor::new(0, 2, NonZeroUsize::new(3).unwrap()).unwrap());
        assert!(matches!(
            read_cursor_pair(
                &Reader::new(values),
                [1; 32],
                [[3; 32], [4; 32]],
                count,
                count
            )
            .await,
            Err(DirectWalletPolicySnapshotError::Cursor(_))
        ));
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn cursor_pair_keeps_generated_revisions_and_absence(
        count in 1_usize..130, resource in prop::option::of((0_i64..i64::MAX, any::<usize>())),
        fee in prop::option::of((0_i64..i64::MAX, any::<usize>())), parallel in 1_usize..4,
    ) {
        let n = NonZeroUsize::new(count).unwrap();
        let values = [resource, fee].map(|v| v.map(|(revision, position)|
            MonetaryCursor::new(revision, (position % count) as i64, n).unwrap()));
        let reader = Reader::new(values);
        let runtime = tokio::runtime::Builder::new_current_thread().build().unwrap();
        let actual = runtime.block_on(read_cursor_pair(&reader, [1; 32], [[3; 32], [4; 32]], n,
            NonZeroUsize::new(parallel).unwrap())).unwrap();
        prop_assert_eq!(actual, values);
    }

    #[test]
    fn canonical_scope_hashes_preserve_permutations_and_separate_roles(
        count in 1_usize..130, rotation in any::<usize>(), reverse in any::<bool>(),
    ) {
        let keys: Vec<[u8; 32]> = (0..count).map(|index| {
            let mut key = [0; 32];
            key[..8].copy_from_slice(&(index as u64).to_be_bytes());
            key
        }).collect();
        let mut shuffled: Vec<&[u8]> = keys.iter().map(|key| key.as_slice()).collect();
        shuffled.rotate_left(rotation % count);
        if reverse { shuffled.reverse(); }
        let order = canonical_funding_key_order(&shuffled).unwrap();
        let sorted: Vec<&[u8; 32]> = order.iter().map(|index| shuffled[*index].try_into().unwrap()).collect();
        let resource = monetary_scope_for_custodies(&resource_policy_context(), sorted.iter().copied());
        let fee = monetary_scope_for_custodies(&native_fee_policy_context(), sorted.iter().copied());
        prop_assert_ne!(resource, fee);
        prop_assert_eq!(resource, monetary_scope_for_custodies(&resource_policy_context(), keys.iter()));
        prop_assert_eq!(fee, monetary_scope_for_custodies(&native_fee_policy_context(), keys.iter()));
    }
}

/// DR-119 (bug 11004): the SystemVault creation bucket of a cursor scope. It is
/// the first byte of keccak256 over `scope.toByteArray()`, the protobuf encoding
/// of the scope's ByteArray (reduce.rs:3707-3754). The settlement passes the
/// scope as that ByteArray (vault_cost_deploy.rs:369-384).
fn cost_cursor_bucket(scope: &[u8; 32]) -> u8 {
    use prost::Message;
    let encoded = rholang::rust::interpreter::rho_type::RhoByteArray::create_par(scope.to_vec())
        .encode_to_vec();
    crypto::rust::hash::keccak256::Keccak256::hash(encoded)[0]
}

/// DR-119: the restore precondition of the dev tests that settle the
/// DEFAULT_SEC and DEFAULT_SEC2 cohorts in sibling blocks. Their four cursor
/// scopes (the resource scope and the fee scope of each owner-direct cohort)
/// fall in four distinct buckets, so two concurrent first uses never share a
/// creation lock.
#[test]
fn default_cohort_cursor_scopes_fall_in_distinct_buckets() {
    use crypto::rust::signatures::secp256k1::Secp256k1;
    use crypto::rust::signatures::signatures_alg::SignaturesAlg;
    use models::rhoapi::cost_signature::Value;
    use rholang::rust::interpreter::accounting::principal_ground_v61;

    use crate::rust::util::construct_deploy::{DEFAULT_SEC, DEFAULT_SEC2};
    use crate::rust::util::rholang::costacc::vault_payer::vault_payer;

    let mut buckets = Vec::with_capacity(4);
    for secret in [&*DEFAULT_SEC, &*DEFAULT_SEC2] {
        let public = Secp256k1.to_public(secret);
        let signature = CostSignature {
            value: Some(Value::Ground(principal_ground_v61(&public.bytes))),
        };
        let custody = vault_payer(&signature)
            .expect("a principal signature has a vault payer")
            .custody_key;
        for context in [resource_policy_context(), native_fee_policy_context()] {
            let scope = monetary_scope_for_custodies(&context, std::iter::once(&custody));
            buckets.push(cost_cursor_bucket(&scope));
        }
    }
    let distinct: std::collections::BTreeSet<u8> = buckets.iter().copied().collect();
    assert_eq!(
        distinct.len(),
        buckets.len(),
        "two default cohort scopes share a creation bucket: {buckets:?}"
    );
}
