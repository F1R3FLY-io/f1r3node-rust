// See casper/src/main/scala/coop/rchain/casper/util/rholang/costacc/CloseBlockDeploy.scala

use std::collections::HashMap;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use models::rhoapi::Par;
use models::rust::casper::protocol::casper_message::HandoffRecord;
use models::rust::utils::{new_etuple_par, new_gbytearray_par, new_gint_par};
use prost::Message;
use rholang::rust::interpreter::rho_type::{RhoBoolean, RhoNil, RhoString};
use rspace_plus_plus::rspace::history::Either;

use crate::rust::errors::CasperError;
use crate::rust::util::rholang::system_deploy::SystemDeployTrait;
use crate::rust::util::rholang::system_deploy_user_error::SystemDeployUserError;

// Currently we use parentHash as initial random seed
#[derive(Clone)]
pub struct CloseBlockDeploy {
    pub initial_rand: Blake2b512Random,
    pub handoff_record: Option<HandoffRecord>,
}

impl SystemDeployTrait for CloseBlockDeploy {
    type Output = (RhoBoolean, Either<RhoString, RhoNil>);
    type Result = ();

    fn source() -> &'static str {
        r#"
        new rl(`rho:registry:lookup`),
        poSCh,
        sysAuthToken(`sys:casper:authToken`),
        handoffRecord(`sys:casper:handoffRecord`),
        return(`sys:casper:return`)
        in {
          rl!(`rho:system:pos`, *poSCh) |
          for(@(_, PoS) <- poSCh) {
            match *handoffRecord {
              (epoch, record) => {
                new recordedCh in {
                  @PoS!("recordHandoff", *sysAuthToken, epoch, record, *recordedCh) |
                  for (_ <- recordedCh) {
                    @PoS!("closeBlock", *sysAuthToken, *return)
                  }
                }
              }
              _ => @PoS!("closeBlock", *sysAuthToken, *return)
            }
          }
        }"#
    }

    fn process_result(value: (bool, Either<String, ()>)) -> Either<SystemDeployUserError, ()> {
        match value {
            (true, _) => Either::Right(()),
            (false, Either::Left(error_msg)) => Either::Left(SystemDeployUserError::new(error_msg)),
            _ => Either::Left(SystemDeployUserError::new("<no cause>".to_string())),
        }
    }

    fn recorded_form(&self) -> models::rust::casper::protocol::casper_message::SystemDeployData {
        models::rust::casper::protocol::casper_message::SystemDeployData::create_close(
            self.handoff_record.clone(),
        )
    }

    fn label(&self) -> &'static str { "closeBlock" }

    fn rand(&self) -> Blake2b512Random { self.initial_rand.clone() }

    fn env(&mut self) -> HashMap<String, Par> {
        let mut env = HashMap::new();

        let (sys_key, sys_value) = self.mk_sys_auth_token();
        env.insert(sys_key, sys_value);

        let handoff_record = match &self.handoff_record {
            Some(record) => new_etuple_par(vec![
                new_gint_par(record.epoch, Vec::new(), false),
                new_gbytearray_par(record.to_proto().encode_to_vec(), Vec::new(), false),
            ]),
            None => Par::default(),
        };
        env.insert("sys:casper:handoffRecord".to_string(), handoff_record);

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
