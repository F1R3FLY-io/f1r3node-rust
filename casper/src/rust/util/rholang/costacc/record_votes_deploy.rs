use std::collections::HashMap;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use crypto::rust::public_key::PublicKey;
use models::rhoapi::Par;
use models::rust::casper::protocol::casper_message::{ClaimId, SystemDeployData};
use models::rust::utils::{
    new_elist_par, new_etuple_par, new_gbool_par, new_gbytearray_par, new_gint_par, new_gstring_par,
};
use rholang::rust::interpreter::rho_type::{RhoBoolean, RhoNil, RhoString};
use rspace_plus_plus::rspace::history::Either;

use crate::rust::errors::CasperError;
use crate::rust::util::rholang::system_deploy::SystemDeployTrait;
use crate::rust::util::rholang::system_deploy_user_error::SystemDeployUserError;

/// Records in state the votes a block carries, cast by its sender in the
/// block with sequence number `sequence`.
#[derive(Clone)]
pub struct RecordVotesDeploy {
    pub voter: PublicKey,
    pub sequence: i32,
    pub votes: Vec<(ClaimId, bool)>,
    pub initial_rand: Blake2b512Random,
}

impl RecordVotesDeploy {
    fn votes_par(&self) -> Par {
        let votes = self
            .votes
            .iter()
            .map(|(claim, yea)| {
                new_etuple_par(vec![
                    new_gstring_par(claim.family.contract_name().to_string(), Vec::new(), false),
                    new_gbytearray_par(claim.target.to_vec(), Vec::new(), false),
                    new_gint_par(claim.opened_at, Vec::new(), false),
                    new_gbytearray_par(claim.proposer.to_vec(), Vec::new(), false),
                    new_gbool_par(*yea, Vec::new(), false),
                ])
            })
            .collect();
        new_elist_par(votes, Vec::new(), false, None, Vec::new(), false)
    }
}

impl SystemDeployTrait for RecordVotesDeploy {
    type Output = (RhoBoolean, Either<RhoString, RhoNil>);
    type Result = ();

    fn source() -> &'static str {
        r#"
          new rl(`rho:registry:lookup`),
          poSCh,
          voter(`sys:casper:voter`),
          sequence(`sys:casper:voteSequence`),
          votes(`sys:casper:votes`),
          sysAuthToken(`sys:casper:authToken`),
          return(`sys:casper:return`)
          in {
            rl!(`rho:system:pos`, *poSCh) |
            for(@(_, PoS) <- poSCh) {
              @PoS!("recordVotes", *sysAuthToken, *voter, *sequence, *votes, *return)
            }
        }"#
    }

    fn process_result(
        value: <Self::Output as rholang::rust::interpreter::rho_type::Extractor>::RustType,
    ) -> Either<SystemDeployUserError, Self::Result> {
        match value {
            (true, _) => Either::Right(()),
            (false, Either::Left(error_msg)) => Either::Left(SystemDeployUserError::new(error_msg)),
            _ => Either::Left(SystemDeployUserError::new(
                "Recording votes failed unexpectedly".to_string(),
            )),
        }
    }

    fn label(&self) -> &'static str { "recordVotes" }

    fn recorded_form(&self) -> SystemDeployData {
        SystemDeployData::RecordVotes {
            votes: self.votes.clone(),
        }
    }

    fn rand(&self) -> Blake2b512Random { self.initial_rand.clone() }

    fn env(&mut self) -> HashMap<String, Par> {
        let mut env = HashMap::new();
        env.insert(
            "sys:casper:voter".to_string(),
            new_gbytearray_par(self.voter.bytes.to_vec(), Vec::new(), false),
        );
        env.insert(
            "sys:casper:voteSequence".to_string(),
            new_gint_par(i64::from(self.sequence), Vec::new(), false),
        );
        env.insert("sys:casper:votes".to_string(), self.votes_par());

        let (sys_key, sys_value) = self.mk_sys_auth_token();
        env.insert(sys_key, sys_value);

        let (ret_key, ret_value) = self.mk_return_channel();
        env.insert(ret_key, ret_value);

        env
    }

    fn return_channel(&mut self) -> Result<Par, CasperError> {
        match self.env().get("sys:casper:return") {
            Some(par) => Ok(par.clone()),
            None => Err(CasperError::RuntimeError(
                "Return channel not found. This is a compile time error.".to_string(),
            )),
        }
    }
}
