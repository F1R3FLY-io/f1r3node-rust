// See casper/src/main/scala/coop/rchain/casper/util/rholang/costacc/CheckBalance.scala

use std::collections::HashMap;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use crypto::rust::public_key::PublicKey;
use models::rhoapi::Par;
use num_bigint::BigInt;
use rholang::rust::interpreter::rho_type::{Extractor, RhoBigInt};
use rspace_plus_plus::rspace::history::Either;

use crate::rust::errors::CasperError;
use crate::rust::util::rholang::system_deploy::SystemDeployTrait;
use crate::rust::util::rholang::system_deploy_user_error::SystemDeployUserError;

pub struct CheckBalance {
    pub pk: PublicKey,
    pub rand: Blake2b512Random,
}

impl SystemDeployTrait for CheckBalance {
    type Output = RhoBigInt;
    type Result = BigInt;

    fn source() -> &'static str {
        r#"
        new deployerId(`sys:casper:deployerId`),
        return(`sys:casper:return`),
        rl(`rho:registry:lookup`),
        vaultAddressOps(`rho:vault:address`),
        vaultAddressCh,
        systemVaultCh in {
          rl!(`rho:vault:system`, *systemVaultCh) |
          vaultAddressOps!("fromDeployerId", *deployerId, *vaultAddressCh) |
          for(@userVaultAddress <- vaultAddressCh & @(_, systemVault) <- systemVaultCh){
              new userVaultCh in {
                @systemVault!("findOrCreate", userVaultAddress, *userVaultCh) |
                for(@(true, userVault) <- userVaultCh){
                  @userVault!("balance", *return)
                }
              }
            }
          }
      "#
    }

    fn recorded_form(&self) -> models::rust::casper::protocol::casper_message::SystemDeployData {
        models::rust::casper::protocol::casper_message::SystemDeployData::Empty
    }

    fn label(&self) -> &'static str { "checkBalance" }

    fn process_result(
        value: <Self::Output as Extractor>::RustType,
    ) -> Either<SystemDeployUserError, Self::Result> {
        Either::Right(value)
    }

    fn rand(&self) -> Blake2b512Random { self.rand.clone() }

    fn env(&mut self) -> HashMap<String, Par> {
        let mut env = HashMap::new();

        let (d_key, d_value) = self.mk_deployer_id(&self.pk);
        env.insert(d_key, d_value);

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
