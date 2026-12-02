use std::collections::HashSet;

use models::rust::block_hash::BlockHash;
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4, note 30695 item 3): a body entry
// is the ordered entry of a v6.1 offered envelope. The line was
// `use models::rust::casper::protocol::casper_message::BlockMessage;`.
use models::rust::casper::protocol::casper_message::{BlockMessage, ProcessedUserDeploy};
use models::rust::deploy_envelope::DeployEnvelopeRef;
use shared::rust::token_amount::TokenAmount;

use super::body::{V6Body, V6Records};
use super::record::ExecutionRecord;

#[derive(Clone, Debug)]
pub struct Limits {
    pub demand_cap: i64,
    pub max_envelopes: usize,
    pub max_records: usize,
    pub max_record_bytes: usize,
    pub ordered_only: bool,
    pub min_phlo_price: shared::rust::token_amount::TokenAmount,
}

impl Default for Limits {
    fn default() -> Self { super::resource_policy::ShardResourcePolicy::default().limits() }
}

impl Limits {
    pub fn with_floor(self, min_phlo_price: shared::rust::token_amount::TokenAmount) -> Self {
        Limits {
            min_phlo_price,
            ..self
        }
    }
}

pub fn check_structure<R: ExecutionRecord>(
    block: &BlockMessage,
    limits: &Limits,
    block_number_of: &dyn Fn(&BlockHash) -> Option<i64>,
) -> Result<(V6Body, Vec<R>), String> {
    let body = &block.body;
    let number = body.state.block_number;
    if !body.extra_bytes.is_empty() {
        return Err("a v6 block must not carry body extra bytes".to_string());
    }
    let ext = body
        .v6
        .clone()
        .ok_or_else(|| "a v6 block must carry a v6 body extension".to_string())?;
    let attestation = ext
        .attestation
        .as_ref()
        .ok_or_else(|| "a v6 block must carry an attestation".to_string())?;
    if body.state.pre_state_hash != attestation.root
        || body.state.post_state_hash != attestation.root
    {
        return Err("state hashes must equal the attested root".to_string());
    }
    match block_number_of(&attestation.block_hash) {
        Some(n) if n < number => {}
        _ => return Err("the attested block must be an earlier block in the dag".to_string()),
    }
    if !body.rejected_deploys.is_empty()
        || !body.applied_from_scope.is_empty()
        || !body.system_deploys.is_empty()
    {
        return Err("a v6 block carries no merge results and no system deploys".to_string());
    }
    let main_parent = block
        .header
        .parents_hash_list
        .first()
        .cloned()
        .unwrap_or_default();
    if body.merge_base != main_parent {
        return Err("the merge base of a v6 block must be its main parent".to_string());
    }
    if body.deploys.len() > limits.max_envelopes {
        return Err("too many envelopes".to_string());
    }
    let mut demand: i64 = 0;
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4, note 30695 item 3): each body
    // entry must be the ordered entry of a v6.1 offered envelope, which carries no result. The
    // signed offer gives the price and the limit. The replaced loop body was:
    //     if deploy.cost.cost != 0
    //         || !deploy.deploy_log.is_empty()
    //         || deploy.is_failed
    //         || deploy.system_deploy_error.is_some()
    //     {
    //         return Err("a v6 envelope must be unexecuted".to_string());
    //     }
    //     if deploy.deploy.data.phlo_price < limits.min_phlo_price {
    //         return Err(format!(
    //             "envelope phlo price {} is below the shard floor {}",
    //             deploy.deploy.data.phlo_price, limits.min_phlo_price
    //         ));
    //     }
    //     demand = demand
    //         .checked_add(deploy.deploy.data.phlo_limit.max(0))
    //         .ok_or_else(|| "envelope demand overflows".to_string())?;
    for deploy in &body.deploys {
        let ProcessedUserDeploy::Offered(offered) = deploy else {
            return Err("a v6 block body carries only v6.1 envelopes".to_string());
        };
        if !offered.is_ordered() {
            return Err("a v6 envelope must be unexecuted".to_string());
        }
        let DeployEnvelopeRef::OfferedFunded(signed) = offered.envelope().view() else {
            return Err("a v6 block body carries only v6.1 envelopes".to_string());
        };
        let phlo_price = TokenAmount::from(signed.data.phlo_price());
        if phlo_price < limits.min_phlo_price {
            return Err(format!(
                "envelope phlo price {} is below the shard floor {}",
                phlo_price, limits.min_phlo_price
            ));
        }
        demand = demand
            .checked_add(signed.data.phlo_limit().max(0))
            .ok_or_else(|| "envelope demand overflows".to_string())?;
    }
    if demand > limits.demand_cap {
        return Err(format!(
            "envelope demand {} exceeds the cap {}",
            demand, limits.demand_cap
        ));
    }
    if ext.records.len() > limits.max_records {
        return Err("too many records".to_string());
    }
    if ext.record_bytes() > limits.max_record_bytes {
        return Err(format!(
            "record bytes {} exceed the cap {}",
            ext.record_bytes(),
            limits.max_record_bytes
        ));
    }
    let records: Vec<R> = ext.decode_records()?;
    let mut seen = HashSet::new();
    for record in &records {
        if *record.target() == block.block_hash {
            return Err("a block cannot carry its own record".to_string());
        }
        if !seen.insert((record.target().clone(), record.pre_root().clone())) {
            return Err("duplicate record".to_string());
        }
        match block_number_of(record.target()) {
            Some(n) if n < number => {}
            _ => return Err("a record must name an earlier block in the dag".to_string()),
        }
    }
    Ok((ext, records))
}

#[cfg(test)]
mod tests {
    use crypto::rust::private_key::PrivateKey;
    use models::rhoapi::PCost;
    use models::rust::casper::protocol::casper_message::{Body, Event, F1r3flyState, Header};
    use models::rust::casper::protocol::offered_processed_deploy::OfferedProcessedDeploy;
    use models::rust::cost_deploy_data::DeployData;
    use models::rust::cost_protocol_limits::offered_funded_v6_limits;
    use models::rust::deploy_envelope::DeployEnvelope;
    // Retired by the ca-canary merge of 2026-11-28 (D.1 and D.3, deletion-manifest.md sections 1
    // and 3.3; settled points): the imports of the evidence-bearing body (its native cost evidence,
    // evidence sections and wallet receipt), which only the retired helper `executed_offer` used.
    // Restore:
    // sed -n '165,172p' ~/.claude/plans/ca-merge-d123-pre-apply/casper__src__rust__v6__validity.rs
    use prost::bytes::Bytes;
    use prost::Message;
    use shared::rust::u256::U256;

    use super::*;
    // Changed by the ca-canary merge of 2026-11-28 (D.3; the user's ruling of 2026-11-29): the test
    // offers are exact offers of the node CLI, because the owner-direct offer retires. It was:
    // sed -n '178,180p' ~/.claude/plans/ca-merge-d123-pre-apply/casper__src__rust__v6__validity.rs
    use crate::rust::util::comm::deploy_runtime::DeployRuntime;
    use crate::rust::util::rholang::costacc::owner_offer::default_resource_schedule;
    use crate::rust::v6::block_record::BlockRecord;
    use crate::rust::v6::body::Attestation;

    fn h(s: &str) -> Bytes { Bytes::copy_from_slice(s.as_bytes()) }

    fn block(ext: &V6Body, pre: &str, post: &str) -> BlockMessage {
        BlockMessage {
            block_hash: h("self"),
            header: Header {
                parents_hash_list: vec![],
                timestamp: 0,
                version: 1,
                extra_bytes: Bytes::new(),
                chain_id: Bytes::new(),
            },
            body: Body {
                state: F1r3flyState {
                    pre_state_hash: h(pre),
                    post_state_hash: h(post),
                    bonds: vec![],
                    block_number: 5,
                },
                deploys: vec![],
                rejected_deploys: vec![],
                system_deploys: vec![],
                extra_bytes: Bytes::new(),
                applied_from_scope: vec![],
                merge_base: Bytes::new(),
                v6: Some(ext.clone()),
            },
            justifications: vec![],
            sender: Bytes::new(),
            seq_num: 1,
            sig: Bytes::new(),
            sig_algorithm: String::new(),
            shard_id: String::new(),
            extra_bytes: Bytes::new(),
        }
    }

    fn known(hash: &BlockHash) -> Option<i64> {
        match hash.as_ref() {
            b"E" => Some(2),
            b"t" => Some(3),
            _ => None,
        }
    }

    fn ext(records: Vec<BlockRecord>) -> V6Body {
        V6Body::with_records(
            Attestation {
                block_hash: h("E"),
                root: h("r"),
            },
            &records,
        )
    }

    fn check(b: &BlockMessage, limits: &Limits) -> Result<(V6Body, Vec<BlockRecord>), String> {
        check_structure::<BlockRecord>(b, limits, &known)
    }

    fn record(target: &str) -> BlockRecord { BlockRecord::empty(h(target), h("p"), h("q")) }

    #[test]
    fn a_well_formed_block_passes() {
        assert!(check(
            &block(&ext(vec![record("t")]), "r", "r"),
            &Limits::default()
        )
        .is_ok());
    }

    #[test]
    fn state_hashes_must_be_the_attested_root() {
        assert!(check(&block(&ext(vec![]), "r", "other"), &Limits::default()).is_err());
    }

    #[test]
    fn records_must_name_known_earlier_blocks() {
        assert!(check(
            &block(&ext(vec![record("zz")]), "r", "r"),
            &Limits::default()
        )
        .is_err());
    }

    #[test]
    fn duplicate_records_are_rejected() {
        let e = ext(vec![record("t"), record("t")]);
        assert!(check(&block(&e, "r", "r"), &Limits::default()).is_err());
    }

    #[test]
    fn the_merge_base_must_be_the_main_parent() {
        let mut b = block(&ext(vec![]), "r", "r");
        b.header.parents_hash_list = vec![h("E")];
        assert!(check(&b, &Limits::default()).is_err());
        b.body.merge_base = h("E");
        assert!(check(&b, &Limits::default()).is_ok());
    }

    #[test]
    fn legacy_blocks_are_not_v6_blocks() {
        let mut b = block(&ext(vec![]), "r", "r");
        b.body.v6 = None;
        assert!(check(&b, &Limits::default())
            .unwrap_err()
            .contains("must carry a v6 body extension"));
    }

    #[test]
    fn the_old_prefixed_form_is_refused() {
        let e = ext(vec![record("t")]);
        let mut prefixed = e.to_proto().encode_to_vec();
        prefixed.splice(0..0, b"F1R3V6\x02".iter().copied());
        let mut b = block(&e, "r", "r");
        b.body.v6 = None;
        b.body.extra_bytes = Bytes::from(prefixed);
        assert!(check(&b, &Limits::default()).is_err());
        let mut both = block(&e, "r", "r");
        both.body.extra_bytes = Bytes::from_static(b"anything");
        assert!(check(&both, &Limits::default())
            .unwrap_err()
            .contains("must not carry body extra bytes"));
    }

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4, note 30695 item 3): a body
    // entry is a v6.1 offered envelope. An offered entry with a result carries cost evidence, so
    // the three tests below use an executed offered entry. The amounts follow the executed offer
    // of the v6_merge tests: 7 phlo at the signed price 2, plus the fee 1. The replaced helper was:
    // fn fresh_envelope() -> models::rust::casper::protocol::casper_message::ProcessedDeploy {
    //     crate::rust::util::construct_deploy::basic_processed_deploy(1, None)
    //         .expect("basic envelope")
    // }
    // and the three tests set `pd.cost.cost = 1`, pushed a log event and set `pd.is_failed = true`.
    fn offer(ts: i64, phlo_limit: u64, phlo_price: u64) -> DeployEnvelope {
        let body = DeployData {
            term: format!("@{ts}!({ts})"),
            language: "rholang".to_string(),
            time_stamp: ts,
            valid_after_block_number: 0,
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

    fn ordered(ts: i64, phlo_limit: u64, phlo_price: u64) -> ProcessedUserDeploy {
        ProcessedUserDeploy::Offered(
            OfferedProcessedDeploy::ordered(offer(ts, phlo_limit, phlo_price))
                .expect("an ordered entry"),
        )
    }

    // Retired by the ca-canary merge of 2026-11-28 (D.1 and D.3, deletion-manifest.md sections 1
    // and 3.3; settled points; review F5): the helper `executed_offer`, which built an executed
    // offered entry with the evidence-bearing body. That body gives way, and an offered entry is
    // now always ordered. Restore:
    // sed -n '347,447p' ~/.claude/plans/ca-merge-d123-pre-apply/casper__src__rust__v6__validity.rs

    // Retired by the ca-canary merge of 2026-11-28 (D.1 and D.3, deletion-manifest.md sections 1
    // and 3.3; settled points; review F5): the tests `an_envelope_with_nonzero_cost_is_rejected`
    // and `an_envelope_with_a_log_is_rejected`, which used `executed_offer`. Their property holds
    // at decode: `a_block_with_an_executed_offered_entry_does_not_decode` (below) is the port.
    // Restore:
    // sed -n '448,480p' ~/.claude/plans/ca-merge-d123-pre-apply/casper__src__rust__v6__validity.rs

    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 4, note 30695 item 3): a legacy
    // body entry makes a v6 block invalid.
    #[test]
    fn a_legacy_body_entry_makes_the_block_invalid() {
        let mut b = block(&ext(vec![]), "r", "r");
        b.body.deploys = vec![ProcessedUserDeploy::Legacy(
            crate::rust::util::construct_deploy::basic_processed_deploy(1, None)
                .expect("basic envelope"),
        )];
        let err = check(&b, &Limits::default()).expect_err("a legacy entry must be rejected");
        assert!(err.contains("only v6.1 envelopes"), "{err}");
    }

    // Retired by the ca-canary merge of 2026-11-28 (D.1 and D.3, deletion-manifest.md sections 1
    // and 3.3; settled points; review F5): the test `an_envelope_marked_failed_is_rejected`, which
    // used `executed_offer`. `a_block_with_an_executed_offered_entry_does_not_decode` (below) is
    // the port. Restore:
    // sed -n '494,505p' ~/.claude/plans/ca-merge-d123-pre-apply/casper__src__rust__v6__validity.rs

    #[test]
    fn records_over_the_byte_cap_are_rejected() {
        let e = ext(vec![record("t")]);
        let b = block(&e, "r", "r");
        let fits = Limits {
            max_record_bytes: e.record_bytes(),
            ..Limits::default()
        };
        assert!(check(&b, &fits).is_ok());
        let tight = Limits {
            max_record_bytes: e.record_bytes() - 1,
            ..Limits::default()
        };
        let err = check(&b, &tight).expect_err("the record bytes exceed the cap");
        assert!(err.contains("record bytes"), "{err}");
    }

    #[test]
    fn an_unreadable_record_is_rejected() {
        let mut e = ext(vec![]);
        e.records.push(h("not a record"));
        assert!(check(&block(&e, "r", "r"), &Limits::default()).is_err());
    }

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4, note 30695 item 3): the
    // entries are ordered v6.1 offered envelopes, and the signed offer carries the limit and the
    // price. The replaced helpers built `ProcessedDeploy::empty` from `source_deploy` with the
    // limit and the price on the body: `envelope(ts, phlo_limit: i64)` used the price 0 and
    // `priced(ts, phlo_price: i64)` used the limit 100.
    fn envelope(ts: i64, phlo_limit: u64) -> ProcessedUserDeploy { ordered(ts, phlo_limit, 1) }

    fn priced(ts: i64, phlo_price: u64) -> ProcessedUserDeploy { ordered(ts, 100, phlo_price) }

    #[test]
    fn an_envelope_below_the_shard_floor_makes_the_block_invalid() {
        let limits = Limits::default().with_floor(5.into());
        let at_floor = ordered_block(vec![priced(1, 5), priced(2, 9)]);
        assert!(check(&at_floor, &limits).is_ok());
        let below = ordered_block(vec![priced(1, 5), priced(2, 4)]);
        let err = check(&below, &limits).unwrap_err();
        assert!(err.contains("below the shard floor"), "{err}");
        assert!(check(&below, &Limits::default()).is_ok());
    }

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4). The line was
    // `envelopes: Vec<models::rust::casper::protocol::casper_message::ProcessedDeploy>,`.
    fn ordered_block(envelopes: Vec<ProcessedUserDeploy>) -> BlockMessage {
        let mut b = block(&ext(vec![record("t")]), "r", "r");
        b.body.deploys = envelopes;
        b
    }

    #[test]
    fn ordered_envelopes_round_trip_through_the_wire_format() {
        let b = ordered_block(vec![envelope(1, 100), envelope(2, 200)]);
        let decoded = BlockMessage::from_proto(b.to_proto()).unwrap();
        assert_eq!(decoded, b);
        let (body, records) = check(&decoded, &Limits::default()).unwrap();
        assert_eq!(body, ext(vec![record("t")]));
        assert_eq!(records, vec![record("t")]);
    }

    // Added by the ca-canary merge of 2026-11-28 (D.1 and D.3, deletion-manifest.md sections 1 and
    // 3.3; settled points; review F5): ported from the three retired tests of an executed offered
    // entry. An offered body entry with a cost, a log or a failure no longer decodes, so a block
    // that carries one is refused before `check_structure` runs.
    #[test]
    fn a_block_with_an_executed_offered_entry_does_not_decode() {
        let b = ordered_block(vec![envelope(1, 100)]);
        let mut charged = b.to_proto();
        charged.body.as_mut().expect("a block body").deploys[0].cost = Some(PCost { cost: 7 });
        let mut logged = b.to_proto();
        logged.body.as_mut().expect("a block body").deploys[0].deploy_log = vec![Event::Consume(
            models::rust::casper::protocol::casper_message::ConsumeEvent {
                channels_hashes: vec![],
                hash: Bytes::new(),
                persistent: false,
            },
        )
        .to_proto()];
        let mut failed = b.to_proto();
        failed.body.as_mut().expect("a block body").deploys[0].errored = true;
        for proto in [charged, logged, failed] {
            assert_eq!(
                BlockMessage::from_proto(proto).map(|_| ()),
                Err("an ordered body entry has cost 0, an empty log and no failure".to_string())
            );
        }
        assert_eq!(
            BlockMessage::from_proto(b.to_proto()).expect("the ordered block decodes"),
            b
        );
    }

    #[test]
    fn the_policy_bounds_envelopes_and_demand() {
        let limits = crate::rust::v6::resource_policy::ShardResourcePolicy {
            max_envelopes: 2,
            demand_cap: 250,
            ..Default::default()
        }
        .limits();
        let fits = ordered_block(vec![envelope(1, 100), envelope(2, 150)]);
        assert!(check(&fits, &limits).is_ok());
        let too_many = ordered_block(vec![envelope(1, 10), envelope(2, 10), envelope(3, 10)]);
        assert!(check(&too_many, &limits).is_err());
        let over_cap = ordered_block(vec![envelope(1, 100), envelope(2, 151)]);
        assert!(check(&over_cap, &limits).is_err());
    }
}
