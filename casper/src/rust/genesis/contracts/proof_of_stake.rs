// See casper/src/main/scala/coop/rchain/casper/genesis/contracts/ProofOfStake.scala

use shared::rust::token_amount::TokenAmount;

use super::validator::Validator;
use crate::rust::chain_parameters::WindowBasis;

// TODO: Eliminate validators argument if unnecessary. - OLD
// TODO: eliminate the default for epochLength. Now it is used in order to minimise the impact of adding this parameter - OLD
// TODO: Remove hardcoded keys from standard deploys: https://rchain.atlassian.net/browse/RCHAIN-3321?atlOrigin=eyJpIjoiNDc0NjE4YzYxOTRkNDcyYjljZDdlOWMxYjE1NWUxNjIiLCJwIjoiaiJ9 - OLD
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct ProofOfStake {
    pub minimum_bond: TokenAmount,
    pub maximum_bond: TokenAmount,
    pub validators: Vec<Validator>,
    pub epoch_length: i32,
    pub quarantine_length: i32,
    pub number_of_active_validators: u32,
    pub fault_tolerance_threshold_ppm: i64,
    pub max_parent_depth: i32,
    pub deploy_lifespan: i64,
    pub min_phlo_price: TokenAmount,
    pub max_phlo_limit: i64,
    pub leaky_bucket: LeakyBucketGenesis,
    pub pos_multi_sig_public_keys: Vec<String>,
    pub pos_multi_sig_quorum: u32,
}

/// The leaky-bucket parameters as configured for genesis.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LeakyBucketGenesis {
    pub reward_rate_ppm: i64,
    pub lambda_base_ppm: i64,
    pub theta_eject_ppm: i64,
    pub eject_observation_blocks: i64,
    pub breadth_exponent: i64,
    pub recency_reference_ppm: i64,
    pub vote_list_bound: i64,
    /// The largest overflow one claim may ask for, in minimum bonds.
    pub max_overflow_claim_minimum_bonds: i64,
    /// What a failed overflow claim costs its claimant, in ppm of its bond.
    pub failed_claim_fee_ppm: i64,
}

#[cfg(any(test, feature = "test-utils"))]
impl LeakyBucketGenesis {
    /// The values `defaults.conf` ships.
    pub const SHIPPED: Self = Self {
        reward_rate_ppm: 630,
        lambda_base_ppm: 140,
        theta_eject_ppm: 900_000,
        eject_observation_blocks: 60,
        breadth_exponent: 2,
        recency_reference_ppm: 1_000_000,
        vote_list_bound: 32,
        max_overflow_claim_minimum_bonds: 10,
        failed_claim_fee_ppm: 1_000,
    };
}

impl ProofOfStake {
    /// The chain parameter this genesis writes under `name`, as the PoS
    /// contract's `getChainParameters` reports it back.
    pub fn chain_parameter(&self, name: &str) -> Result<num_bigint::BigInt, String> {
        let leaky = &self.leaky_bucket;
        Ok(match name {
            "faultToleranceThresholdPpm" => self.fault_tolerance_threshold_ppm.into(),
            "maxParentDepth" => self.max_parent_depth.into(),
            "deployLifespan" => self.deploy_lifespan.into(),
            "minPhloPrice" => self.min_phlo_price.to_bigint(),
            "epochLength" => self.epoch_length.into(),
            "maxPhloLimit" => self.max_phlo_limit.into(),
            "quarantineLength" => self.quarantine_length.into(),
            "rewardRatePpm" => leaky.reward_rate_ppm.into(),
            "lambdaBasePpm" => leaky.lambda_base_ppm.into(),
            "thetaEjectPpm" => leaky.theta_eject_ppm.into(),
            "ejectObservationBlocks" => leaky.eject_observation_blocks.into(),
            "breadthExponent" => leaky.breadth_exponent.into(),
            "recencyReferencePpm" => leaky.recency_reference_ppm.into(),
            "voteListBound" => leaky.vote_list_bound.into(),
            other => return Err(format!("genesis writes no chain parameter {other}")),
        })
    }

    pub fn window_basis(&self) -> WindowBasis {
        WindowBasis {
            max_parent_depth: self.max_parent_depth,
            deploy_lifespan: self.deploy_lifespan,
            epoch_length: self.epoch_length,
        }
    }

    pub fn fault_tolerance_threshold_to_ppm(threshold: f32) -> i64 {
        ((threshold as f64) * 1_000_000.0).round() as i64
    }

    // TODO: Determine how the "initial bonds" map can simulate transferring stake into the PoS contract
    //       when this must be done during genesis, under the authority of the genesisPk, which calls the
    //       linear receive in PoS.rho - OLD
    pub fn initial_bonds(validators: &[Validator]) -> String {
        let mut sorted_validators = validators.to_vec();
        sorted_validators.sort_by(|a, b| a.pk.bytes.cmp(&b.pk.bytes));

        let map_entries = sorted_validators
            .iter()
            .map(|validator| {
                let pk_string = hex::encode(validator.pk.bytes.clone());
                format!(" \"{}\".hexToBytes() : {}n", pk_string, validator.stake)
            })
            .collect::<Vec<String>>()
            .join(", ");

        format!("{{{}}}", map_entries)
    }

    pub fn public_keys(pos_multi_sig_public_keys: &[String]) -> String {
        let indent_brackets = 12;
        let indent_keys = indent_brackets + 2;

        let pub_key_items = pos_multi_sig_public_keys
            .iter()
            .map(|pk| format!("{}\"{}\".hexToBytes()", " ".repeat(indent_keys), pk))
            .collect::<Vec<String>>()
            .join(",\n");

        format!("[\n{}\n{}]", pub_key_items, " ".repeat(indent_brackets))
    }
}
