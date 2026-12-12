use std::collections::HashMap;

use models::casper::report_proto::Report;
use models::casper::{BlockEventInfo, DeployInfoWithEventData, ReportPhase, TransferInfo};
use models::rhoapi::Par;
use models::rust::par_ext::ParExt;
use num_bigint::BigInt;
use rholang::rust::interpreter::accounting::rev_stack::native::owner_of;
use rholang::rust::interpreter::accounting::rev_stack::{wallet_channel_id, WalletOwner};
use rholang::rust::interpreter::rho_type::{
    RhoBigInt, RhoBoolean, RhoNumber, RhoString, RhoTuple2,
};
use rholang::rust::interpreter::system_processes::FixedChannels;

pub(super) fn extract(report: &BlockEventInfo) -> HashMap<String, Vec<TransferInfo>> {
    report
        .deploys
        .iter()
        .filter_map(|deploy| Some((deploy.deploy_info.as_ref()?.sig.clone(), transfers(deploy)?)))
        .collect()
}

fn identity(par: &Par) -> Option<String> {
    match owner_of(par).ok()? {
        WalletOwner::Address(address) => Some(address.to_base58()),
        owner => Some(format!("wallet:{}", hex::encode(wallet_channel_id(&owner)))),
    }
}

fn transfers(deploy: &DeployInfoWithEventData) -> Option<Vec<TransferInfo>> {
    let info = deploy.deploy_info.as_ref()?;
    if info.errored || !info.system_deploy_error.is_empty() {
        return Some(Vec::new());
    }
    let mut pending: Vec<(Par, TransferInfo)> = Vec::new();
    let mut transfers = Vec::new();
    for segment in &deploy.report {
        if segment.phase != ReportPhase::User as i32 {
            continue;
        }
        for event in &segment.events {
            match event.report.as_ref()? {
                Report::Comm(comm)
                    if comm.consume.as_ref()?.channels == vec![FixedChannels::rev_wallet()] =>
                {
                    let [produce] = comm.produces.as_slice() else {
                        return None;
                    };
                    let [method, arg, ret] = produce.data.as_ref()?.pars.as_slice() else {
                        return None;
                    };
                    if RhoString::unapply(method).as_deref() != Some("transfer") {
                        continue;
                    }
                    let tuple = arg.get_e_tuple_body()?;
                    let [from, to, amount] = tuple.ps.as_slice() else {
                        return None;
                    };
                    if pending.iter().any(|(channel, _)| channel == ret) {
                        return None;
                    }
                    pending.push((ret.clone(), TransferInfo {
                        from_addr: identity(from)?,
                        to_addr: identity(to)?,
                        amount_raw: RhoNumber::unapply(amount)
                            .map(BigInt::from)
                            .or_else(|| RhoBigInt::unapply(amount))?
                            .to_string(),
                        success: false,
                        fail_reason: String::new(),
                    }));
                }
                Report::Produce(produce) => {
                    let channel = produce.channel.as_ref()?;
                    let Some(index) = pending.iter().position(|(ret, _)| ret == channel) else {
                        continue;
                    };
                    let [result] = produce.data.as_ref()?.pars.as_slice() else {
                        return None;
                    };
                    let (success, detail) = RhoTuple2::unapply(result)?;
                    let (_, mut transfer) = pending.remove(index);
                    transfer.success = RhoBoolean::unapply(&success)?;
                    if !transfer.success {
                        transfer.fail_reason = RhoString::unapply(&detail)?;
                    }
                    transfers.push(transfer);
                }
                _ => {}
            }
        }
    }
    pending.is_empty().then_some(transfers)
}

#[cfg(test)]
mod tests {
    use models::casper::{
        DeployInfo, LightBlockInfo, ReportCommProto, ReportConsumeProto, ReportProduceProto,
        ReportProto, SingleReport,
    };
    use models::rhoapi::expr::ExprInstance;
    use models::rhoapi::{ETuple, Expr, ListParWithRandom};
    use rholang::rust::interpreter::rho_type::{RhoDeployerId, RhoName};

    use super::*;

    fn payment(success: bool) -> (Vec<ReportProto>, String, String) {
        let payer = RhoDeployerId::create_par(vec![4; 65]);
        let payee = RhoName::create_par(models::rhoapi::GPrivate { id: vec![42; 32] });
        let ret = RhoName::create_par(models::rhoapi::GPrivate { id: vec![7; 32] });
        let args = Par {
            exprs: vec![Expr {
                expr_instance: Some(ExprInstance::ETupleBody(ETuple {
                    ps: vec![
                        payer.clone(),
                        payee.clone(),
                        RhoNumber::create_par(9_007_199_254_740_993),
                    ],
                    ..Default::default()
                })),
            }],
            ..Default::default()
        };
        let call = ReportProto {
            report: Some(Report::Comm(ReportCommProto {
                consume: Some(ReportConsumeProto {
                    channels: vec![FixedChannels::rev_wallet()],
                    ..Default::default()
                }),
                produces: vec![ReportProduceProto {
                    channel: Some(FixedChannels::rev_wallet()),
                    data: Some(ListParWithRandom {
                        pars: vec![RhoString::create_par("transfer".into()), args, ret.clone()],
                        ..Default::default()
                    }),
                }],
            })),
        };
        let reply = ReportProto {
            report: Some(Report::Produce(ReportProduceProto {
                channel: Some(ret),
                data: Some(ListParWithRandom {
                    pars: vec![RhoTuple2::create_par((
                        RhoBoolean::create_par(success),
                        RhoString::create_par("Insufficient funds".into()),
                    ))],
                    ..Default::default()
                }),
            })),
        };
        (
            vec![call, reply],
            identity(&payer).unwrap(),
            identity(&payee).unwrap(),
        )
    }

    fn report(events: Vec<ReportProto>) -> BlockEventInfo {
        BlockEventInfo {
            block_info: Some(LightBlockInfo {
                version: casper::rust::v6::resource_policy::PROTOCOL_V7,
                ..Default::default()
            }),
            deploys: vec![DeployInfoWithEventData {
                deploy_info: Some(DeployInfo {
                    sig: "sig".into(),
                    ..Default::default()
                }),
                report: vec![SingleReport {
                    events,
                    phase: ReportPhase::User as i32,
                }],
            }],
            ..Default::default()
        }
    }

    #[test]
    fn summaries_retain_exact_amount_custody_and_success_or_failure() {
        for success in [true, false] {
            let (events, payer, payee) = payment(success);
            let report = report(events);
            let extracted = super::super::extract_transfers_from_report(&report, &Par::default());
            assert_eq!(extracted["sig"].len(), 1);
            let transfer = &extracted["sig"][0];
            assert_eq!(transfer.from_addr, payer);
            assert_eq!(transfer.to_addr, payee);
            assert_eq!(transfer.amount_raw, "9007199254740993");
            assert_eq!(transfer.success, success);
            assert_eq!(
                transfer.fail_reason,
                if success { "" } else { "Insufficient funds" }
            );
        }
    }

    #[test]
    fn rollback_and_fees_have_no_user_movements() {
        let (events, _, _) = payment(true);
        let mut report = report(events);
        report.deploys[0].deploy_info.as_mut().unwrap().errored = true;
        assert!(extract(&report)["sig"].is_empty());
        report.deploys[0].deploy_info.as_mut().unwrap().errored = false;
        report.deploys[0].report[0].phase = ReportPhase::Refund as i32;
        assert!(extract(&report)["sig"].is_empty());
    }

    #[test]
    fn unanswered_and_ambiguous_calls_leave_the_summary_unavailable() {
        let (events, _, _) = payment(true);
        assert!(!extract(&report(events[..1].to_vec())).contains_key("sig"));
        assert!(!extract(&report(vec![
            events[0].clone(),
            events[0].clone(),
            events[1].clone()
        ]))
        .contains_key("sig"));
        let mut repeated = events.clone();
        repeated.extend(events);
        assert_eq!(extract(&report(repeated))["sig"].len(), 2);
    }

    #[test]
    fn result_can_arrive_in_a_later_user_segment() {
        let (events, _, _) = payment(true);
        let mut report = report(events[..1].to_vec());
        report.deploys[0].report.push(SingleReport {
            events: events[1..].to_vec(),
            phase: ReportPhase::User as i32,
        });
        assert_eq!(extract(&report)["sig"].len(), 1);
    }
}
