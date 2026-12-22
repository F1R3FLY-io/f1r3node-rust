use std::collections::HashMap;

use casper::rust::v6::settle::Settlement;
use models::casper::report_proto::Report;
use models::casper::{
    BlockEventInfo, DeployInfoWithEventData, ReportCommProto, ReportPhase, ReportProduceProto,
    TransferInfo,
};
use models::rhoapi::Par;
use models::rust::par_ext::ParExt;
use num_bigint::BigInt;
use rholang::rust::interpreter::accounting::rev_stack::native::owner_of;
use rholang::rust::interpreter::accounting::rev_stack::{wallet_channel_id, WalletOwner};
use rholang::rust::interpreter::rho_type::{
    RhoBigInt, RhoBoolean, RhoNumber, RhoString, RhoTuple2,
};
use rholang::rust::interpreter::system_processes::FixedChannels;

pub(super) fn extract(
    report: &BlockEventInfo,
    settlement: Option<&Settlement>,
) -> HashMap<String, Vec<TransferInfo>> {
    let mut transfers: HashMap<String, Vec<TransferInfo>> =
        HashMap::with_capacity(report.deploys.len());
    for movement in settlement
        .into_iter()
        .flat_map(|settlement| &settlement.transfers)
        .filter(|movement| movement.kind.is_rev())
    {
        let Some(from) = movement.from.payer() else {
            continue;
        };
        transfers
            .entry(hex::encode(&movement.envelope_sig))
            .or_default()
            .push(TransferInfo {
                from_addr: owner_identity(from),
                to_addr: owner_identity(&movement.to),
                amount_raw: movement.amount.to_string(),
                success: true,
                fail_reason: String::new(),
            });
    }
    for deploy in &report.deploys {
        let Some(info) = deploy.deploy_info.as_ref() else {
            continue;
        };
        let refused = refusals(deploy);
        if !refused.is_empty() {
            transfers
                .entry(info.sig.clone())
                .or_default()
                .extend(refused);
        }
    }
    transfers
}

fn owner_identity(owner: &WalletOwner) -> String {
    match owner {
        WalletOwner::Address(address) => address.to_base58(),
        owner => format!("wallet:{}", hex::encode(wallet_channel_id(owner))),
    }
}

fn identity(par: &Par) -> Option<String> { owner_of(par).ok().map(|owner| owner_identity(&owner)) }

fn refusals(deploy: &DeployInfoWithEventData) -> Vec<TransferInfo> {
    let mut refused = Vec::new();
    match deploy.deploy_info.as_ref() {
        Some(info) if !info.errored && info.system_deploy_error.is_empty() => {}
        _ => return refused,
    }
    let mut pending: Vec<(&Par, Option<TransferInfo>)> = Vec::new();
    let events = deploy
        .report
        .iter()
        .filter(|segment| segment.phase == ReportPhase::User as i32)
        .flat_map(|segment| &segment.events);
    for event in events {
        match event.report.as_ref() {
            Some(Report::Comm(comm)) => {
                let Some((ret, attempt)) = transfer_call(comm) else {
                    continue;
                };
                match pending.iter_mut().find(|(channel, _)| *channel == ret) {
                    Some((_, ambiguous)) => *ambiguous = None,
                    None => pending.push((ret, attempt)),
                }
            }
            Some(Report::Produce(produce)) => {
                let Some(index) = produce
                    .channel
                    .as_ref()
                    .and_then(|channel| pending.iter().position(|(ret, _)| *ret == channel))
                else {
                    continue;
                };
                let (_, attempt) = pending.swap_remove(index);
                if let (Some(mut transfer), Some(reason)) = (attempt, refusal_reason(produce)) {
                    transfer.fail_reason = reason;
                    refused.push(transfer);
                }
            }
            _ => {}
        }
    }
    refused
}

fn transfer_call(comm: &ReportCommProto) -> Option<(&Par, Option<TransferInfo>)> {
    if comm.consume.as_ref()?.channels != [FixedChannels::rev_wallet()] {
        return None;
    }
    let [produce] = comm.produces.as_slice() else {
        return None;
    };
    let [method, arg, ret] = produce.data.as_ref()?.pars.as_slice() else {
        return None;
    };
    (RhoString::unapply(method).as_deref() == Some("transfer")).then(|| (ret, attempt(arg)))
}

fn attempt(arg: &Par) -> Option<TransferInfo> {
    let tuple = arg.get_e_tuple_body()?;
    let [from, to, amount] = tuple.ps.as_slice() else {
        return None;
    };
    Some(TransferInfo {
        from_addr: identity(from)?,
        to_addr: identity(to)?,
        amount_raw: RhoNumber::unapply(amount)
            .map(BigInt::from)
            .or_else(|| RhoBigInt::unapply(amount))?
            .to_string(),
        success: false,
        fail_reason: String::new(),
    })
}

fn refusal_reason(produce: &ReportProduceProto) -> Option<String> {
    let [result] = produce.data.as_ref()?.pars.as_slice() else {
        return None;
    };
    let (success, detail) = RhoTuple2::unapply(result)?;
    match RhoBoolean::unapply(&success)? {
        false => RhoString::unapply(&detail),
        true => None,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use casper::rust::v6::settle::NativeTransfer;
    use models::casper::{
        DeployInfo, LightBlockInfo, ReportConsumeProto, ReportProto, SingleReport,
    };
    use models::rhoapi::expr::ExprInstance;
    use models::rhoapi::{ETuple, Expr, GPrivate, ListParWithRandom};
    use proptest::prelude::*;
    use prost::bytes::Bytes;
    use rholang::rust::interpreter::accounting::rev_stack::journal::Source;
    use rholang::rust::interpreter::accounting::rev_stack::TokenKind;
    use rholang::rust::interpreter::rho_type::{RhoDeployerId, RhoName};

    use super::*;

    const SIG: [u8; 4] = [0x5a; 4];

    fn sig() -> String { hex::encode(SIG) }

    fn name(id: u8) -> Par { RhoName::create_par(GPrivate { id: vec![id; 32] }) }

    fn payer() -> Par { RhoDeployerId::create_par(vec![4; 65]) }

    fn payer_owner() -> WalletOwner {
        WalletOwner::from_deployer_id(&[4; 65]).expect("the test deployer key has a wallet")
    }

    fn call(to: Par, amount: Par, ret: Par) -> ReportProto {
        let args = Par {
            exprs: vec![Expr {
                expr_instance: Some(ExprInstance::ETupleBody(ETuple {
                    ps: vec![payer(), to, amount],
                    ..Default::default()
                })),
            }],
            ..Default::default()
        };
        ReportProto {
            report: Some(Report::Comm(ReportCommProto {
                consume: Some(ReportConsumeProto {
                    channels: vec![FixedChannels::rev_wallet()],
                    ..Default::default()
                }),
                produces: vec![ReportProduceProto {
                    channel: Some(FixedChannels::rev_wallet()),
                    data: Some(ListParWithRandom {
                        pars: vec![RhoString::create_par("transfer".into()), args, ret],
                        ..Default::default()
                    }),
                }],
            })),
        }
    }

    fn answer(ret: Par, success: bool, detail: &str) -> ReportProto {
        ReportProto {
            report: Some(Report::Produce(ReportProduceProto {
                channel: Some(ret),
                data: Some(ListParWithRandom {
                    pars: vec![RhoTuple2::create_par((
                        RhoBoolean::create_par(success),
                        RhoString::create_par(detail.into()),
                    ))],
                    ..Default::default()
                }),
            })),
        }
    }

    fn report(segments: Vec<(ReportPhase, Vec<ReportProto>)>) -> BlockEventInfo {
        BlockEventInfo {
            block_info: Some(LightBlockInfo {
                version: casper::rust::v6::resource_policy::PROTOCOL_V7,
                ..Default::default()
            }),
            deploys: vec![DeployInfoWithEventData {
                deploy_info: Some(DeployInfo {
                    sig: sig(),
                    ..Default::default()
                }),
                report: segments
                    .into_iter()
                    .map(|(phase, events)| SingleReport {
                        events,
                        phase: phase as i32,
                    })
                    .collect(),
            }],
            ..Default::default()
        }
    }

    fn user(events: Vec<ReportProto>) -> BlockEventInfo {
        report(vec![(ReportPhase::User, events)])
    }

    fn movement(kind: TokenKind, from: Source, to: WalletOwner, amount: u64) -> NativeTransfer {
        NativeTransfer {
            envelope_sig: Bytes::from(SIG.to_vec()),
            kind,
            from,
            to,
            amount,
        }
    }

    fn settlement(transfers: Vec<NativeTransfer>) -> Settlement {
        Settlement {
            charges: Vec::new(),
            debits: BTreeMap::new(),
            proposer: Vec::new(),
            proposer_credit: 0,
            compute_credit: 0,
            released: BTreeMap::new(),
            transfers,
            surface_charges: Vec::new(),
        }
    }

    fn settled(from: &WalletOwner, to: &WalletOwner, amount: u64) -> TransferInfo {
        TransferInfo {
            from_addr: owner_identity(from),
            to_addr: owner_identity(to),
            amount_raw: amount.to_string(),
            success: true,
            fail_reason: String::new(),
        }
    }

    #[test]
    fn settled_movements_come_from_the_record_with_exact_amounts_and_owners() {
        let custody = WalletOwner::Unforgeable(vec![42; 32]);
        let grant = WalletOwner::Grant(vec![9; 32]);
        let other_kind = TokenKind::from_name(b"points".to_vec()).expect("a named kind");
        let record = settlement(vec![
            movement(
                TokenKind::rev(),
                Source::Wallet(payer_owner()),
                custody.clone(),
                u64::MAX,
            ),
            movement(
                TokenKind::rev(),
                Source::Wallet(payer_owner()),
                grant.clone(),
                7,
            ),
            movement(other_kind, Source::Mint, payer_owner(), 5),
            movement(
                TokenKind::rev(),
                Source::Share {
                    process: grant.clone(),
                    funder: payer_owner(),
                },
                payer_owner(),
                3,
            ),
        ]);
        let extracted = extract(&user(Vec::new()), Some(&record));
        assert_eq!(extracted[&sig()], vec![
            settled(&payer_owner(), &custody, u64::MAX),
            settled(&payer_owner(), &grant, 7),
            settled(&grant, &payer_owner(), 3),
        ]);
        assert_eq!(extracted[&sig()][0].amount_raw, "18446744073709551615");
        assert!(extracted[&sig()][0].to_addr.starts_with("wallet:"));
        assert!(!extracted[&sig()][0].from_addr.starts_with("wallet:"));
    }

    #[test]
    fn refused_transfer_calls_are_listed_and_successful_answers_are_not() {
        let refused = user(vec![
            call(
                name(42),
                RhoNumber::create_par(9_007_199_254_740_993),
                name(7),
            ),
            answer(name(7), false, "Insufficient funds"),
        ]);
        let listed = &extract(&refused, None)[&sig()];
        assert_eq!(listed.len(), 1);
        assert!(!listed[0].success);
        assert_eq!(listed[0].fail_reason, "Insufficient funds");
        assert_eq!(listed[0].amount_raw, "9007199254740993");
        assert_eq!(listed[0].from_addr, owner_identity(&payer_owner()));
        assert_eq!(
            listed[0].to_addr,
            owner_identity(&WalletOwner::Unforgeable(vec![42; 32]))
        );

        let answered = user(vec![
            call(name(42), RhoNumber::create_par(10), name(7)),
            answer(name(7), true, "forged"),
            answer(name(7), false, "Insufficient funds"),
        ]);
        assert!(!extract(&answered, None).contains_key(&sig()));
    }

    #[test]
    fn unanswered_ambiguous_and_undecodable_calls_add_nothing_and_keep_settled_movements() {
        let record = settlement(vec![movement(
            TokenKind::rev(),
            Source::Wallet(payer_owner()),
            WalletOwner::Unforgeable(vec![42; 32]),
            11,
        )]);
        let expected = vec![settled(
            &payer_owner(),
            &WalletOwner::Unforgeable(vec![42; 32]),
            11,
        )];
        let unanswered = user(vec![call(name(42), RhoNumber::create_par(11), name(7))]);
        let ambiguous = user(vec![
            call(name(42), RhoNumber::create_par(11), name(7)),
            call(name(43), RhoNumber::create_par(12), name(7)),
            answer(name(7), false, "Insufficient funds"),
            answer(name(7), true, ""),
        ]);
        let undecodable = user(vec![
            call(
                RhoString::create_par("not-an-address".into()),
                RhoNumber::create_par(11),
                name(7),
            ),
            answer(name(7), false, "invalid recipient"),
        ]);
        for events in [unanswered, ambiguous, undecodable] {
            assert_eq!(extract(&events, Some(&record))[&sig()], expected);
        }
    }

    #[test]
    fn failed_deploys_and_system_phases_add_no_refusals() {
        let events = vec![
            call(name(42), RhoNumber::create_par(10), name(7)),
            answer(name(7), false, "Insufficient funds"),
        ];
        let mut failed = user(events.clone());
        failed.deploys[0]
            .deploy_info
            .as_mut()
            .expect("the deploy has its info")
            .errored = true;
        assert!(extract(&failed, None).is_empty());
        let refund = report(vec![(ReportPhase::Refund, events)]);
        assert!(extract(&refund, None).is_empty());
    }

    #[test]
    fn a_refusal_can_arrive_in_a_later_user_segment() {
        let split = report(vec![
            (ReportPhase::User, vec![call(
                name(42),
                RhoNumber::create_par(10),
                name(7),
            )]),
            (ReportPhase::User, vec![answer(
                name(7),
                false,
                "Insufficient funds",
            )]),
        ]);
        assert_eq!(extract(&split, None)[&sig()].len(), 1);
    }

    #[derive(Clone, Debug)]
    enum Step {
        Call { ret: u8, valid: bool },
        Answer { ret: u8, success: bool },
    }

    fn step() -> impl Strategy<Value = (Step, bool)> {
        let call = (0u8..3, any::<bool>()).prop_map(|(ret, valid)| Step::Call { ret, valid });
        let answer =
            (0u8..3, any::<bool>()).prop_map(|(ret, success)| Step::Answer { ret, success });
        (prop_oneof![call, answer], any::<bool>())
    }

    fn event(step: &Step) -> ReportProto {
        match step {
            Step::Call { ret, valid: true } => {
                call(name(42), RhoNumber::create_par(10), name(*ret))
            }
            Step::Call { ret, valid: false } => call(
                RhoString::create_par("not-an-address".into()),
                RhoNumber::create_par(10),
                name(*ret),
            ),
            Step::Answer { ret, success } => answer(name(*ret), *success, "refused"),
        }
    }

    proptest! {
        #[test]
        fn every_settled_movement_is_listed_and_no_success_comes_from_report_events(
            steps in prop::collection::vec(step(), 0..24),
            movements in prop::collection::vec((any::<bool>(), any::<bool>(), any::<u64>()), 0..6),
            errored in any::<bool>(),
        ) {
            let record = settlement(movements.iter().map(|(rev, custody, amount)| {
                let kind = if *rev {
                    TokenKind::rev()
                } else {
                    TokenKind::from_name(b"points".to_vec()).expect("a named kind")
                };
                let to = if *custody {
                    WalletOwner::Unforgeable(vec![42; 32])
                } else {
                    WalletOwner::Grant(vec![9; 32])
                };
                movement(kind, Source::Wallet(payer_owner()), to, *amount)
            }).collect());
            let expected: Vec<TransferInfo> = record
                .transfers
                .iter()
                .filter(|movement| movement.kind.is_rev())
                .map(|movement| settled(&payer_owner(), &movement.to, movement.amount))
                .collect();
            let mut segments: Vec<(ReportPhase, Vec<ReportProto>)> = Vec::with_capacity(steps.len());
            for (step, in_user_phase) in &steps {
                let phase = if *in_user_phase { ReportPhase::User } else { ReportPhase::Refund };
                segments.push((phase, vec![event(step)]));
            }
            let refusals_offered = steps
                .iter()
                .filter(|(step, in_user_phase)| {
                    *in_user_phase && matches!(step, Step::Answer { success: false, .. })
                })
                .count();
            let mut events = report(segments);
            events.deploys[0]
                .deploy_info
                .as_mut()
                .expect("the deploy has its info")
                .errored = errored;
            let listed = extract(&events, Some(&record)).remove(&sig()).unwrap_or_default();
            prop_assert!(listed.len() >= expected.len());
            let (settled_part, refused_part) = listed.split_at(expected.len());
            prop_assert_eq!(settled_part, expected.as_slice());
            prop_assert!(refused_part.iter().all(|transfer| !transfer.success));
            prop_assert!(refused_part.len() <= refusals_offered);
            prop_assert!(!errored || refused_part.is_empty());
        }
    }
}
