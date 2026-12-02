// See casper/src/test/scala/coop/rchain/casper/helper/BondingUtil.scala

use casper::rust::errors::CasperError;
// Changed by DR-134 (DR-66 item 1): the bonding deploy is an offered deploy.
// use casper::rust::util::construct_deploy;
// use crypto::rust::signatures::signed::Signed;
// use models::rust::casper::protocol::casper_message::DeployData;
use crypto::rust::private_key::PrivateKey;

use crate::helper::offered_deploy as construct_deploy;
use crate::helper::offered_deploy::OfferedDeploy;

/// Creates a bonding deploy
/// Scala equivalent: BondingUtil.bondingDeploy[F]
///
/// The Scala original accepts `amount` and then bonds a hardcoded 1000; this
/// honors it, so a spec can choose a stake geometry. Every existing caller
/// passes 1000, so their behavior is unchanged.
pub fn bonding_deploy(
    amount: impl Into<num_bigint::BigInt>,
    private_key: &PrivateKey,
    shard_id: Option<String>,
    // Changed by DR-134 (DR-66 item 1).
    // ) -> Result<Signed<DeployData>, CasperError> {
) -> Result<OfferedDeploy, CasperError> {
    let amount = amount.into();
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): PoSV6 `bond`
    // takes a receipt of the `rho:rev:bond` `bond` native, which moves the stake from the
    // deployer's wallet, and a name for the validator's handle. A deployer id does not act for
    // its validator (P2-11 decision 4). The template was:
    // new retCh, PoSCh, rl(`rho:registry:lookup`), stdout(`rho:io:stdout`), deployerId(`rho:system:deployerId`) in {{
    //   rl!(`rho:system:pos`, *PoSCh) |
    //   for(@(_, PoS) <- PoSCh) {{
    //     @PoS!("bond", *deployerId, {amount}n, *retCh)
    //   }}
    // }}
    let source = format!(
        r#"
new retCh, PoSCh, rl(`rho:registry:lookup`), stdout(`rho:io:stdout`), deployerId(`rho:system:deployerId`), rb(`rho:rev:bond`), bonded, handleCh in {{
  rl!(`rho:system:pos`, *PoSCh) |
  for(@(_, PoS) <- PoSCh) {{
    rb!("bond", (*deployerId, {amount}n), *bonded) |
    for (@(true, receipt) <- bonded) {{
      @PoS!("bond", receipt, {amount}n, *retCh, *handleCh)
    }}
  }}
}}
"#
    );

    construct_deploy::source_deploy_now_full(
        source,
        None,
        None,
        Some(private_key.clone()),
        None,
        shard_id,
    )
}
