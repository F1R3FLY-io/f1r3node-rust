// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4): the pool holds v6.1 offered
// envelopes. The lines were:
// use crypto::rust::signatures::signed::Signed;
// use models::rust::casper::protocol::casper_message::DeployData;
// use prost::bytes::Bytes;
use models::rust::deploy_envelope::{DeployEnvelope, DeployEnvelopeRef};
use shared::rust::token_amount::TokenAmount;

use super::record::ExecutionRecord;
use super::validity::Limits;

pub struct SelectionContext<'a> {
    pub next_block_number: i64,
    pub deploy_lifespan: i64,
    pub now_millis: i64,
    pub shard_id: &'a str,
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4): the scope holds the identity
    // bytes of body deploys, so an envelope is looked up by its DeployIdV6 bytes. The lines were
    // `pub min_phlo_price: shared::rust::token_amount::TokenAmount,` and
    // `pub in_scope: &'a dyn Fn(&Bytes) -> bool,`.
    pub min_phlo_price: TokenAmount,
    pub in_scope: &'a dyn Fn(&[u8]) -> bool,
    pub limits: &'a Limits,
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4): selection reads the v6.1
// envelope. The body gives the shard, the block window, the expiry and the timestamp. The signed
// offer gives the phlo limit and the price. The DeployIdV6 breaks timestamp ties and keys the
// scope. Only offered-funded envelopes are candidates. The replaced function was:
// pub fn select_envelopes<I>(pool: I, ctx: &SelectionContext) -> Vec<Signed<DeployData>>
// where I: IntoIterator<Item = Signed<DeployData>> {
//     let earliest = ctx.next_block_number - ctx.deploy_lifespan;
//     let mut candidates: Vec<Signed<DeployData>> = pool
//         .into_iter()
//         .filter(|d| d.data.shard_id == ctx.shard_id)
//         .filter(|d| d.data.valid_after_block_number > earliest)
//         .filter(|d| d.data.valid_after_block_number < ctx.next_block_number)
//         .filter(|d| !d.data.is_expired_at(ctx.now_millis))
//         .filter(|d| d.data.phlo_price >= ctx.min_phlo_price)
//         .filter(|d| d.data.phlo_limit > 0)
//         .filter(|d| !(ctx.in_scope)(&d.sig))
//         .collect();
//     candidates.sort_by(|a, b| (a.data.time_stamp, &a.sig).cmp(&(b.data.time_stamp, &b.sig)));
//     let mut demand: i64 = 0;
//     let mut out = Vec::new();
//     for deploy in candidates {
//         if out.len() >= ctx.limits.max_envelopes {
//             break;
//         }
//         match demand.checked_add(deploy.data.phlo_limit) {
//             Some(next) if next <= ctx.limits.demand_cap => {
//                 demand = next;
//                 out.push(deploy);
//             }
//             _ => continue,
//         }
//     }
//     out
// }
pub fn select_envelopes<I>(pool: I, ctx: &SelectionContext) -> Vec<DeployEnvelope>
where I: IntoIterator<Item = DeployEnvelope> {
    let earliest = ctx.next_block_number - ctx.deploy_lifespan;
    let mut candidates: Vec<(DeployEnvelope, i64)> = pool
        .into_iter()
        .filter_map(|envelope| {
            let (phlo_limit, phlo_price) = match envelope.view() {
                DeployEnvelopeRef::OfferedFunded(signed) => (
                    signed.data.phlo_limit(),
                    TokenAmount::from(signed.data.phlo_price()),
                ),
                _ => return None,
            };
            let body = envelope.body();
            let selectable = body.shard_id == ctx.shard_id
                && body.valid_after_block_number > earliest
                && body.valid_after_block_number < ctx.next_block_number
                && !body.is_expired_at(ctx.now_millis)
                && phlo_price >= ctx.min_phlo_price
                && phlo_limit > 0
                && !(ctx.in_scope)(envelope.identity().as_bytes());
            selectable.then_some((envelope, phlo_limit))
        })
        .collect();
    candidates.sort_by(|(a, _), (b, _)| {
        (a.body().time_stamp, a.identity().as_bytes())
            .cmp(&(b.body().time_stamp, b.identity().as_bytes()))
    });
    let mut demand: i64 = 0;
    let mut out = Vec::with_capacity(candidates.len().min(ctx.limits.max_envelopes));
    for (envelope, phlo_limit) in candidates {
        if out.len() >= ctx.limits.max_envelopes {
            break;
        }
        match demand.checked_add(phlo_limit) {
            Some(next) if next <= ctx.limits.demand_cap => {
                demand = next;
                out.push(envelope);
            }
            _ => continue,
        }
    }
    out
}

pub fn pack_records<R: ExecutionRecord>(records: Vec<R>, limits: &Limits) -> Vec<R> {
    let mut bytes = 0usize;
    let mut packed = Vec::new();
    for record in records {
        if packed.len() >= limits.max_records {
            break;
        }
        let size = record.encode().len();
        match bytes.checked_add(size) {
            Some(total) if total <= limits.max_record_bytes => {
                bytes = total;
                packed.push(record);
            }
            _ => break,
        }
    }
    packed
}

#[cfg(test)]
mod tests {
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4): the fixtures are v6.1
    // offered envelopes that one owner signs. The replaced lines were
    // `use crypto::rust::signatures::secp256k1::Secp256k1;`,
    // `use crypto::rust::signatures::signatures_alg::SignaturesAlg;` and the `deploy` builder:
    // fn deploy(ts: i64, valid_after: i64, phlo_limit: i64) -> Signed<DeployData> {
    //     let (sk, _) = Secp256k1.new_key_pair();
    //     let sk: PrivateKey = sk;
    //     let data = DeployData {
    //         term: "Nil".to_string(),
    //         time_stamp: ts,
    //         phlo_price: 1.into(),
    //         phlo_limit,
    //         valid_after_block_number: valid_after,
    //         shard_id: "root".to_string(),
    //         expiration_timestamp: None,
    //         parameters: vec![],
    //     };
    //     Signed::create(data, Box::new(Secp256k1), sk).unwrap()
    // }
    use crypto::rust::private_key::PrivateKey;
    use models::rust::cost_deploy_data::DeployData;
    use models::rust::cost_protocol_limits::offered_funded_v6_limits;
    // Added by the ca-canary merge of 2026-11-28 (D.1, review F5): the ported selection property
    // shuffles the pool.
    use proptest::strategy::Strategy as _;
    use prost::bytes::Bytes;
    use shared::rust::u256::U256;

    use super::*;
    // Changed by the ca-canary merge of 2026-11-28 (D.3; the user's ruling of 2026-11-29): the test
    // offers are exact offers of the node CLI, because the owner-direct offer retires. It was:
    // sed -n '152,154p' ~/.claude/plans/ca-merge-d123-pre-apply/casper__src__rust__v6__propose.rs
    use crate::rust::util::comm::deploy_runtime::DeployRuntime;
    use crate::rust::util::rholang::costacc::owner_offer::default_resource_schedule;

    fn offer(ts: i64, valid_after: i64, phlo_limit: u64, phlo_price: u64) -> DeployEnvelope {
        let body = DeployData {
            term: "Nil".to_string(),
            language: "rholang".to_string(),
            time_stamp: ts,
            valid_after_block_number: valid_after,
            shard_id: "root".to_string(),
            expiration_timestamp: None,
            authority_presentations: Vec::new(),
            parameters: Vec::new(),
        };
        // Changed by the ca-canary merge of 2026-11-28 (D.3; the user's ruling of 2026-11-29): the
        // exact offer of the node CLI. The line was `let proto = owner_direct_offer(`.
        let proto = DeployRuntime::offer(
            &PrivateKey::from_bytes(&[2; 32]),
            body,
            phlo_limit,
            U256::from_u64(phlo_price),
            &default_resource_schedule("root"),
        )
        .expect("an owner offer");
        DeployEnvelope::from_proto(proto, offered_funded_v6_limits().envelope)
            .expect("a v6.1 envelope")
    }

    fn deploy(ts: i64, valid_after: i64, phlo_limit: u64) -> DeployEnvelope {
        offer(ts, valid_after, phlo_limit, 1)
    }

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4). The line was
    // `fn ctx<'a>(limits: &'a Limits, in_scope: &'a dyn Fn(&Bytes) -> bool) -> SelectionContext<'a> {`.
    fn ctx<'a>(limits: &'a Limits, in_scope: &'a dyn Fn(&[u8]) -> bool) -> SelectionContext<'a> {
        SelectionContext {
            next_block_number: 10,
            deploy_lifespan: 5,
            now_millis: 0,
            shard_id: "root",
            min_phlo_price: 1.into(),
            in_scope,
            limits,
        }
    }

    #[test]
    fn selects_in_timestamp_order_within_the_demand_cap() {
        let limits = Limits {
            demand_cap: 250,
            max_envelopes: 10,
            max_records: 1,
            ..Limits::default()
        };
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4). The replaced lines were
        // `let none = |_: &Bytes| false;` and `picked.iter().map(|d| d.data.time_stamp)`.
        let none = |_: &[u8]| false;
        let picked = select_envelopes(
            vec![deploy(3, 8, 100), deploy(1, 8, 100), deploy(2, 8, 100)],
            &ctx(&limits, &none),
        );
        assert_eq!(
            picked
                .iter()
                .map(|d| d.body().time_stamp)
                .collect::<Vec<_>>(),
            vec![1, 2]
        );
    }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 4): the price that selection
    // checks is the signed price of the offer.
    #[test]
    fn drops_offers_signed_below_the_minimum_price() {
        let limits = Limits::default();
        let none = |_: &[u8]| false;
        let cheap = offer(1, 8, 10, 1);
        let priced = offer(2, 8, 10, 2);
        let mut context = ctx(&limits, &none);
        context.min_phlo_price = 2.into();
        assert_eq!(
            select_envelopes(vec![cheap, priced.clone()], &context),
            vec![priced]
        );
    }

    #[test]
    fn drops_expired_future_and_in_scope_envelopes() {
        let limits = Limits::default();
        let old = deploy(1, 4, 10);
        let future = deploy(2, 10, 10);
        let scoped = deploy(3, 8, 10);
        let fine = deploy(4, 8, 10);
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4). The replaced lines were
        // `let scoped_sig = scoped.sig.clone();` and `let in_scope = move |s: &Bytes| *s == scoped_sig;`.
        let scoped_id = scoped.identity().as_bytes().to_vec();
        let in_scope = move |id: &[u8]| id == scoped_id.as_slice();
        let picked = select_envelopes(
            vec![old, future, scoped, fine.clone()],
            &ctx(&limits, &in_scope),
        );
        assert_eq!(picked, vec![fine]);
    }

    #[test]
    fn records_are_packed_in_order_within_both_caps() {
        use crate::rust::v6::block_record::BlockRecord;
        let h = |s: &str| Bytes::copy_from_slice(s.as_bytes());
        let records: Vec<BlockRecord> = (0..4)
            .map(|i| BlockRecord::empty(h(&format!("b{i}")), h("pre"), h(&format!("post{i}"))))
            .collect();
        let size = records[0].encode().len();
        let names = |packed: &[BlockRecord]| {
            packed
                .iter()
                .map(|r| r.target().clone())
                .collect::<Vec<_>>()
        };
        let by_count = Limits {
            max_records: 3,
            max_record_bytes: usize::MAX,
            ..Limits::default()
        };
        assert_eq!(names(&pack_records(records.clone(), &by_count)), vec![
            h("b0"),
            h("b1"),
            h("b2")
        ]);
        let by_bytes = Limits {
            max_records: 64,
            max_record_bytes: 2 * size + size / 2,
            ..Limits::default()
        };
        let packed = pack_records(records.clone(), &by_bytes);
        assert_eq!(names(&packed), vec![h("b0"), h("b1")]);
        assert!(
            packed.iter().map(|r| r.encode().len()).sum::<usize>() <= by_bytes.max_record_bytes
        );
        let none = Limits {
            max_records: 64,
            max_record_bytes: size - 1,
            ..Limits::default()
        };
        assert!(pack_records(records, &none).is_empty());
    }

    // Added by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5):
    // ported from the creator test `stored_offers_join_one_canonical_batch_up_to_the_ordinary_cap`,
    // which retires with the offered selection of the creator. The envelope cap bounds the count of
    // the selected offers, which keep the canonical order.
    #[test]
    fn selects_the_earliest_offers_up_to_the_envelope_cap() {
        let none = |_: &[u8]| false;
        let stamps = |limits: &Limits| {
            select_envelopes(
                vec![deploy(3, 8, 10), deploy(1, 8, 10), deploy(2, 8, 10)],
                &ctx(limits, &none),
            )
            .iter()
            .map(|envelope| envelope.body().time_stamp)
            .collect::<Vec<_>>()
        };
        let wide = Limits {
            demand_cap: 1_000,
            max_envelopes: 8,
            ..Limits::default()
        };
        assert_eq!(stamps(&wide), vec![1, 2, 3]);
        let narrow = Limits {
            demand_cap: 1_000,
            max_envelopes: 2,
            ..Limits::default()
        };
        assert_eq!(stamps(&narrow), vec![1, 2]);
    }

    // Added by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5):
    // ported from the creator property
    // `offered_selection_window_is_canonical_bounded_and_height_independent`, which retires with
    // the offered selection of the creator. The selection is the canonical order (time stamp, then
    // identity) cut at the envelope cap, whatever the order of the pool, and it is the same at each
    // height at which every offer is valid.
    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(32))]

        #[test]
        fn selection_is_canonical_bounded_and_height_independent(
            stamps in proptest::collection::btree_set(1i64..1_000, 1..6)
                .prop_flat_map(|stamps| {
                    let ordered: Vec<i64> = stamps.into_iter().collect();
                    proptest::strategy::Just(ordered).prop_shuffle()
                }),
            cap in 1usize..6,
            first_height in 9i64..13,
            second_height in 9i64..13,
        ) {
            let limits = Limits {
                demand_cap: 1_000,
                max_envelopes: cap,
                ..Limits::default()
            };
            let none = |_: &[u8]| false;
            let pool: Vec<DeployEnvelope> =
                stamps.iter().map(|stamp| deploy(*stamp, 8, 10)).collect();
            let mut canonical = pool.clone();
            canonical.sort_by(|left, right| {
                (left.body().time_stamp, left.identity().as_bytes())
                    .cmp(&(right.body().time_stamp, right.identity().as_bytes()))
            });
            canonical.truncate(cap);
            let mut selections = Vec::with_capacity(2);
            for height in [first_height, second_height] {
                let mut context = ctx(&limits, &none);
                context.next_block_number = height;
                let selected = select_envelopes(pool.clone(), &context);
                proptest::prop_assert_eq!(&selected, &canonical);
                selections.push(selected);
            }
            proptest::prop_assert_eq!(&selections[0], &selections[1]);
        }
    }
}
