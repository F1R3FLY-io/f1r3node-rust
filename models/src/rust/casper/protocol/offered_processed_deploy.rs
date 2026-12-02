use crate::casper::{event_proto, EventProto, ProcessedDeployProto};
use crate::rhoapi::PCost;
use crate::rust::casper::protocol::casper_message::{ConsumeEvent, Event, ProduceEvent};
use crate::rust::cost_protocol_limits::offered_funded_v6_limits;
// Changed by the ca-canary merge of 2026-11-28 (D.1 and D.3, deletion-manifest.md sections 1 and
// 3.3; settled points: the branch's evidence-bearing body gives way, the ordered entry stays): the
// evidence and wallet receipt types leave this file. It was:
// git show 14b867d52:models/src/rust/casper/protocol/offered_processed_deploy.rs | sed -n '5,10p'
use crate::rust::deploy_envelope::{DeployEnvelope, DeployEnvelopeFormat, DeployEnvelopeLimits};
use crate::rust::phlo_wire::PhloWireLimits;

#[derive(Clone, Debug, PartialEq)]
pub struct OfferedProcessedDeploy {
    envelope: DeployEnvelope,
    cost: PCost,
    deploy_log: Vec<Event>,
    is_failed: bool,
    // Retired by the ca-canary merge of 2026-11-28 (D.1 and D.3, deletion-manifest.md sections 1
    // and 3.3; settled points): the evidence bytes of the evidence-bearing body. An ordered entry
    // has none. Restore:
    // git show 14b867d52:models/src/rust/casper/protocol/offered_processed_deploy.rs | sed -n '18,18p'
    evidence_limits: PhloWireLimits,
}

impl OfferedProcessedDeploy {
    // Retired by the ca-canary merge of 2026-11-28 (D.1 and D.3, deletion-manifest.md sections 1
    // and 3.3; settled points): the constructor of the evidence-bearing body. Restore:
    // git show 14b867d52:models/src/rust/casper/protocol/offered_processed_deploy.rs | sed -n '23,42p'

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 4, note 30695 item 3): the entry
    /// of a protocol-6 block body. The block orders the v6.1 envelope before it runs, so the
    /// entry has cost 0, an empty log, no failure and no cost evidence. The block's V6Body
    /// records hold the results.
    pub fn ordered(envelope: DeployEnvelope) -> Result<Self, String> {
        if envelope.format() != DeployEnvelopeFormat::OfferedFunded {
            return Err("an ordered body entry requires an offered envelope".to_string());
        }
        Ok(Self {
            envelope,
            cost: PCost { cost: 0 },
            deploy_log: Vec::new(),
            is_failed: false,
            // Retired by the ca-canary merge of 2026-11-28 (D.1 and D.3, deletion-manifest.md
            // sections 1 and 3.3; settled points): the empty evidence of an ordered entry; the
            // field retires. Restore:
            // sed -n '56,56p' ~/.claude/plans/ca-merge-d123-pre-apply/models__src__rust__casper__protocol__offered_processed_deploy.rs
            evidence_limits: offered_funded_v6_limits().evidence,
        })
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 4, note 30695 item 3): whether
    /// this entry is an ordered protocol-6 body entry.
    pub fn is_ordered(&self) -> bool {
        // Changed by the ca-canary merge of 2026-11-28 (D.1 and D.3, deletion-manifest.md sections
        // 1 and 3.3; settled points): the evidence field retires, so an entry is ordered when it
        // has cost 0, an empty log and no failure. It was:
        // sed -n '64,67p' ~/.claude/plans/ca-merge-d123-pre-apply/models__src__rust__casper__protocol__offered_processed_deploy.rs
        self.cost.cost == 0 && self.deploy_log.is_empty() && !self.is_failed
    }

    pub fn envelope(&self) -> &DeployEnvelope { &self.envelope }

    pub fn cost(&self) -> &PCost { &self.cost }

    pub fn deploy_log(&self) -> &[Event] { &self.deploy_log }

    // Retired by the ca-canary merge of 2026-11-28 (D.1 and D.3, deletion-manifest.md sections 1
    // and 3.3; settled points): the accessor of the retired evidence bytes. Its callers were two
    // report tests, which now check the receipt of the record entry. Restore:
    // git show 14b867d52:models/src/rust/casper/protocol/offered_processed_deploy.rs | sed -n '49,50p'

    pub fn is_failed(&self) -> bool { self.is_failed }

    pub fn identity_bytes(&self) -> &[u8] { self.envelope.identity().as_bytes() }

    // Retired by the ca-canary merge of 2026-11-28 (D.1 and D.3, deletion-manifest.md sections 1
    // and 3.3; settled points): the native cost evidence of the evidence-bearing body, with its
    // wallet-receipt cross-check. Restore:
    // git show 14b867d52:models/src/rust/casper/protocol/offered_processed_deploy.rs | sed -n '55,102p'

    pub fn validate(&self, _limits: PhloWireLimits) -> Result<(), String> {
        check_event_log(&self.deploy_log)?;
        // Changed by the ca-canary merge of 2026-11-28 (D.1 and D.3; settled points): only an
        // ordered protocol-6 body entry is valid; the evidence-bearing body gives way. It was:
        // sed -n '130,142p' ~/.claude/plans/ca-merge-d123-pre-apply/models__src__rust__casper__protocol__offered_processed_deploy.rs
        match (self.is_ordered(), self.envelope.format()) {
            (true, DeployEnvelopeFormat::OfferedFunded) => Ok(()),
            (true, _) => Err("an ordered body entry requires an offered envelope".to_string()),
            (false, _) => {
                Err("a processed funded deploy must be an ordered body entry".to_string())
            }
        }
    }

    pub fn from_proto(
        proto: ProcessedDeployProto,
        envelope_limits: DeployEnvelopeLimits,
        evidence_limits: PhloWireLimits,
    ) -> Result<Self, String> {
        if !proto.system_deploy_error.is_empty() {
            return Err("processed funded deploy cannot commit a platform failure".to_string());
        }
        check_proto_event_log(&proto.deploy_log)?;
        if proto
            .native_cost_evidence
            .as_ref()
            .is_some_and(|evidence| evidence.len() > evidence_limits.total_bytes)
        {
            return Err("processed funded deploy evidence exceeds protocol limit".to_string());
        }
        let envelope = DeployEnvelope::from_processed_proto_with_limits(
            proto
                .deploy
                .ok_or_else(|| "Missing deploy field".to_string())?,
            envelope_limits,
        )?;
        let cost = proto.cost.ok_or_else(|| "Missing cost field".to_string())?;
        let deploy_log = proto
            .deploy_log
            .into_iter()
            .map(Event::from_proto)
            .collect::<Result<Vec<_>, _>>()?;
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4, note 30695 item 3): an
        // entry without evidence is an ordered protocol-6 body entry, and it must have cost 0, an
        // empty log and no failure. Present evidence must not be empty, so each entry has one
        // encoding. The lines were:
        // let native_cost_evidence = proto
        //     .native_cost_evidence
        //     .ok_or_else(|| "processed funded deploy requires native cost evidence".to_string())?;
        // let native_cost_evidence = native_cost_evidence.to_vec();
        // Changed by the ca-canary merge of 2026-11-28 (D.1 and D.3; settled points; review
        // decision F11): an entry that carries native cost evidence no longer decodes. Nodes on one
        // binary agree, and P-WIRE already makes the data directories of the pre-merge branch
        // unreadable. An entry without evidence is an ordered protocol-6 body entry. It was:
        // sed -n '180,199p' ~/.claude/plans/ca-merge-d123-pre-apply/models__src__rust__casper__protocol__offered_processed_deploy.rs
        match proto.native_cost_evidence {
            None if cost.cost == 0 && deploy_log.is_empty() && !proto.errored => {
                Self::ordered(envelope)
            }
            None => {
                Err("an ordered body entry has cost 0, an empty log and no failure".to_string())
            }
            Some(_) => Err(
                "a processed funded deploy with native cost evidence is not decodable".to_string(),
            ),
        }
    }

    pub fn to_proto_verified(&self) -> ProcessedDeployProto {
        self.validate(self.evidence_limits)
            .expect("verified offered processed deploy");
        ProcessedDeployProto {
            deploy: Some(self.envelope.to_proto().expect("verified offered envelope")),
            cost: Some(self.cost.clone()),
            deploy_log: self.deploy_log.iter().map(Event::to_proto).collect(),
            errored: self.is_failed,
            system_deploy_error: String::new(),
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4, note 30695 item 3):
            // an ordered entry has no evidence field. The line was
            // `native_cost_evidence: Some(self.native_cost_evidence.clone().into()),`.
            // Changed by the ca-canary merge of 2026-11-28 (D.1 and D.3, deletion-manifest.md
            // sections 1 and 3.3; settled points): an entry has no evidence; the wire field stays
            // (ruling 3). It was:
            // sed -n '214,217p' ~/.claude/plans/ca-merge-d123-pre-apply/models__src__rust__casper__protocol__offered_processed_deploy.rs
            native_cost_evidence: None,
        }
    }

    pub fn to_proto(&self, limits: PhloWireLimits) -> Result<ProcessedDeployProto, String> {
        self.validate(limits)?;
        Ok(self.to_proto_verified())
    }
}

fn produce_shape(produce: &ProduceEvent) -> Result<(usize, usize), String> {
    if produce.output_value.len() > offered_funded_v6_limits().deploy_log_items {
        return Err("processed funded deploy event items exceed protocol limit".to_string());
    }
    let items = produce
        .output_value
        .len()
        .checked_add(1)
        .ok_or_else(|| "processed funded deploy event item count overflows".to_string())?;
    let bytes = produce.output_value.iter().try_fold(
        produce
            .channels_hash
            .len()
            .checked_add(produce.hash.len())
            .ok_or_else(|| "processed funded deploy event bytes overflow".to_string())?,
        |sum, value| {
            sum.checked_add(value.len())
                .ok_or_else(|| "processed funded deploy event bytes overflow".to_string())
        },
    )?;
    Ok((items, bytes))
}

fn consume_shape(consume: &ConsumeEvent) -> Result<(usize, usize), String> {
    if consume.channels_hashes.len() > offered_funded_v6_limits().deploy_log_items {
        return Err("processed funded deploy event items exceed protocol limit".to_string());
    }
    let items = consume
        .channels_hashes
        .len()
        .checked_add(1)
        .ok_or_else(|| "processed funded deploy event item count overflows".to_string())?;
    let bytes = consume
        .channels_hashes
        .iter()
        .try_fold(consume.hash.len(), |sum, hash| sum.checked_add(hash.len()))
        .ok_or_else(|| "processed funded deploy event bytes overflow".to_string())?;
    Ok((items, bytes))
}

fn check_event_log(events: &[Event]) -> Result<(), String> {
    let limits = offered_funded_v6_limits();
    if events.len() > limits.deploy_log_events {
        return Err("processed funded deploy event count exceeds protocol limit".to_string());
    }
    let mut items = 0usize;
    let mut bytes = 0usize;
    for event in events {
        let (event_items, event_bytes) = match event {
            Event::Produce(produce) => produce_shape(produce)?,
            Event::Consume(consume) => consume_shape(consume)?,
            Event::Comm(comm) => {
                if comm.produces.len() > limits.deploy_log_items
                    || comm.peeks.len() > limits.deploy_log_items
                {
                    return Err(
                        "processed funded deploy event items exceed protocol limit".to_string()
                    );
                }
                let (mut count, mut size) = consume_shape(&comm.consume)?;
                count = count.checked_add(comm.peeks.len()).ok_or_else(|| {
                    "processed funded deploy event item count overflows".to_string()
                })?;
                if count > limits.deploy_log_items {
                    return Err(
                        "processed funded deploy event items exceed protocol limit".to_string()
                    );
                }
                for produce in &comm.produces {
                    let (next_count, next_size) = produce_shape(produce)?;
                    count = count.checked_add(next_count).ok_or_else(|| {
                        "processed funded deploy event item count overflows".to_string()
                    })?;
                    size = size.checked_add(next_size).ok_or_else(|| {
                        "processed funded deploy event bytes overflow".to_string()
                    })?;
                    if count > limits.deploy_log_items
                        || count
                            .checked_mul(64)
                            .and_then(|overhead| overhead.checked_add(size))
                            .is_none_or(|total| total > limits.deploy_log_bytes)
                    {
                        return Err(
                            "processed funded deploy event exceeds protocol limit".to_string()
                        );
                    }
                }
                (count, size)
            }
        };
        items = items
            .checked_add(event_items)
            .filter(|count| *count <= limits.deploy_log_items)
            .ok_or_else(|| {
                "processed funded deploy event items exceed protocol limit".to_string()
            })?;
        bytes = bytes
            .checked_add(event_bytes)
            .and_then(|count| count.checked_add(event_items.checked_mul(64)?))
            .filter(|count| *count <= limits.deploy_log_bytes)
            .ok_or_else(|| {
                "processed funded deploy event bytes exceed protocol limit".to_string()
            })?;
    }
    Ok(())
}

fn check_proto_event_log(events: &[EventProto]) -> Result<(), String> {
    let limits = offered_funded_v6_limits();
    if events.len() > limits.deploy_log_events {
        return Err("processed funded deploy event count exceeds protocol limit".to_string());
    }
    let mut items = 0usize;
    let mut bytes = 0usize;
    for event in events {
        let (event_items, event_payload) = match &event.event_instance {
            Some(event_proto::EventInstance::Produce(produce)) => {
                if produce.output_value.len() >= limits.deploy_log_items {
                    return Err(
                        "processed funded deploy event items exceed protocol limit".to_string()
                    );
                }
                let items =
                    produce.output_value.len().checked_add(1).ok_or_else(|| {
                        "processed funded deploy event items overflow".to_string()
                    })?;
                let payload = produce
                    .output_value
                    .iter()
                    .try_fold(
                        produce
                            .channels_hash
                            .len()
                            .checked_add(produce.hash.len())
                            .ok_or_else(|| {
                                "processed funded deploy event bytes overflow".to_string()
                            })?,
                        |size, value| size.checked_add(value.len()),
                    )
                    .ok_or_else(|| "processed funded deploy event bytes overflow".to_string())?;
                (items, payload)
            }
            Some(event_proto::EventInstance::Consume(consume)) => {
                if consume.channels_hashes.len() >= limits.deploy_log_items {
                    return Err(
                        "processed funded deploy event items exceed protocol limit".to_string()
                    );
                }
                let items = consume
                    .channels_hashes
                    .len()
                    .checked_add(1)
                    .ok_or_else(|| "processed funded deploy event items overflow".to_string())?;
                let payload = consume
                    .channels_hashes
                    .iter()
                    .try_fold(consume.hash.len(), |size, hash| {
                        size.checked_add(hash.len())
                    })
                    .ok_or_else(|| "processed funded deploy event bytes overflow".to_string())?;
                (items, payload)
            }
            Some(event_proto::EventInstance::Comm(comm)) => {
                let consume = comm
                    .consume
                    .as_ref()
                    .ok_or_else(|| "processed funded COMM lacks consume".to_string())?;
                if consume.channels_hashes.len() >= limits.deploy_log_items
                    || comm.produces.len() > limits.deploy_log_items
                    || comm.peeks.len() > limits.deploy_log_items
                {
                    return Err(
                        "processed funded deploy event items exceed protocol limit".to_string()
                    );
                }
                let mut count = consume
                    .channels_hashes
                    .len()
                    .checked_add(1)
                    .and_then(|count| count.checked_add(comm.peeks.len()))
                    .ok_or_else(|| "processed funded deploy event items overflow".to_string())?;
                let mut payload = consume
                    .channels_hashes
                    .iter()
                    .try_fold(consume.hash.len(), |size, hash| {
                        size.checked_add(hash.len())
                    })
                    .ok_or_else(|| "processed funded deploy event bytes overflow".to_string())?;
                if count > limits.deploy_log_items {
                    return Err(
                        "processed funded deploy event items exceed protocol limit".to_string()
                    );
                }
                for produce in &comm.produces {
                    if produce.output_value.len() >= limits.deploy_log_items {
                        return Err(
                            "processed funded deploy event items exceed protocol limit".to_string()
                        );
                    }
                    count = count
                        .checked_add(produce.output_value.len().checked_add(1).ok_or_else(
                            || "processed funded deploy event items overflow".to_string(),
                        )?)
                        .ok_or_else(|| {
                            "processed funded deploy event items overflow".to_string()
                        })?;
                    payload = produce
                        .output_value
                        .iter()
                        .try_fold(
                            payload
                                .checked_add(produce.channels_hash.len())
                                .and_then(|size| size.checked_add(produce.hash.len()))
                                .ok_or_else(|| {
                                    "processed funded deploy event bytes overflow".to_string()
                                })?,
                            |size, value| size.checked_add(value.len()),
                        )
                        .ok_or_else(|| {
                            "processed funded deploy event bytes overflow".to_string()
                        })?;
                    if count > limits.deploy_log_items
                        || count
                            .checked_mul(64)
                            .and_then(|overhead| overhead.checked_add(payload))
                            .is_none_or(|total| total > limits.deploy_log_bytes)
                    {
                        return Err(
                            "processed funded deploy event exceeds protocol limit".to_string()
                        );
                    }
                }
                (count, payload)
            }
            None => return Err("processed funded deploy has malformed event".to_string()),
        };
        items = items
            .checked_add(event_items)
            .filter(|count| *count <= limits.deploy_log_items)
            .ok_or_else(|| {
                "processed funded deploy event items exceed protocol limit".to_string()
            })?;
        bytes = bytes
            .checked_add(event_payload)
            .and_then(|count| count.checked_add(event_items.checked_mul(64)?))
            .filter(|count| *count <= limits.deploy_log_bytes)
            .ok_or_else(|| {
                "processed funded deploy event bytes exceed protocol limit".to_string()
            })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offered_log_rejects_large_payload_before_processed_record_construction() {
        let limit = offered_funded_v6_limits().deploy_log_bytes;
        let event = Event::Produce(ProduceEvent {
            channels_hash: vec![1; 32].into(),
            hash: vec![2; 32].into(),
            persistent: false,
            times_repeated: 0,
            is_deterministic: true,
            output_value: vec![vec![3; limit].into()],
            failed: false,
        });
        assert!(check_event_log(&[event]).is_err());
    }

    #[test]
    fn offered_proto_log_rejects_large_payload_before_model_conversion() {
        let limit = offered_funded_v6_limits().deploy_log_bytes;
        let produce = crate::casper::ProduceEventProto {
            output_value: vec![vec![3; limit].into()],
            ..Default::default()
        };
        let event = EventProto {
            event_instance: Some(event_proto::EventInstance::Produce(produce)),
        };
        assert!(check_proto_event_log(&[event]).is_err());
    }
}
