use std::process::exit;
use std::time::{SystemTime, UNIX_EPOCH};

use crypto::rust::private_key::PrivateKey;
use crypto::rust::public_key::PublicKey;
// Changed by DR-134 (DR-66 item 2): `deploy` signs an owner-direct offered
// envelope in place of a body-only deploy.
// use crypto::rust::signatures::signed::Signed;
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 28; step 7): the exact offer that the
// CLI signs on protocol 6 (plan Q-B1 (a), B.4).
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
use crypto::rust::signatures::signed::Cosigned;
use futures::FutureExt;
use models::casper::{
    BlockQuery, BlocksQuery, BondStatusQuery, ContinuationAtNameQuery, DeployDataProto,
    ExploratoryDeployQuery, FindDeployQuery, IsFinalizedQuery, MachineVerifyQuery,
    VisualizeDagQuery,
};
// Changed by DR-134 (DR-66 item 2).
// use models::rust::casper::protocol::casper_message::DeployData;
use models::rust::cost_deploy_data::DeployData;
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 28; step 7): the exact offer that the
// CLI signs on protocol 6, and the payers that it reads from its term.
use models::rust::cost_protocol_limits::offered_funded_v6_limits;
use models::rust::deploy_envelope::DeployEnvelope;
use models::rust::normalizer_env::normalizer_env_from_envelope;
use models::rust::phlo_controls::PhloControlsV1;
use models::rust::phlo_intent::{
    PhloConversionCompositionV3, PhloFundingIntentV1, PhloFundingIntentV3,
    PhloFundingIntentV3Limits,
};
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 28; step 7): the exact offer reads the
// protocol of the schedule. It was:
// use models::rust::phlo_schedule::PhloGenesisPolicy;
use models::rust::phlo_schedule::{PhloGenesisPolicy, PhloScheduleV1};
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 28; step 7): the exact offer and the
// payers of its term.
use models::rust::phlo_source::{PhloSourceLimits, PhloSourcePolicyV1};
use models::rust::rholang::dismantle::dismantle_term;
use models::rust::signed_phlo_deploy::OfferedFundedDeploy;
use prost::bytes::Bytes;
// Changed by the ca-canary merge of 2026-11-25 (approval A4, row G9): used only
// by Greg's cosigned-envelope tooling, which is not adopted. It was:
// use prost::Message;
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 28; step 7): the CLI reads the payers of
// its term as `meter::classify` reads them.
use rholang::rust::interpreter::accounting::firing::fill_firing_limits;
use rholang::rust::interpreter::accounting::rev_stack::process::{
    has_bare_stack, self_sealed_envelope,
};
use rholang::rust::interpreter::accounting::rev_stack::region::named_owners;
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 28; step 7): the sources of the exact
// offer are wallet channel ids. It was:
// use rholang::rust::interpreter::accounting::rev_stack::native;
use rholang::rust::interpreter::accounting::rev_stack::{native, wallet_channel_id, WalletOwner};
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 28; step 7): the exact offer and the
// payers of its term.
use rholang::rust::interpreter::compiler::compiler::Compiler;
use shared::rust::u256::U256;

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 28; step 7).
use crate::rust::errors::CasperError;
use crate::rust::util::comm::grpc_deploy_service::DeployService;
use crate::rust::util::comm::grpc_propose_service::ProposeService;
use crate::rust::util::comm::listen_at_name::{self, Name};
use crate::rust::util::comm::ServiceResult;
// Changed by the ca-canary merge of 2026-11-28 (D.3; the user's ruling of 2026-11-29): the
// owner-direct offer retires. It was:
// git show 14b867d52:casper/src/rust/util/comm/deploy_runtime.rs | sed -n '24,26p'
use crate::rust::util::rholang::costacc::owner_offer::default_resource_schedule;
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 28; step 7): the CLI computes the paying
// wallets of its term as the gate does, and protocol 6 selects the exact offer.
use crate::rust::v6::gate::GateInput;
use crate::rust::v6::resource_policy::PROTOCOL_V6;

pub struct DeployRuntime;

#[derive(Debug, Clone)]
pub struct DeployParams {
    pub phlo_limit: i64,
    pub phlo_price: shared::rust::token_amount::TokenAmount,
    pub valid_after_block: i64,
    pub shard_id: String,
}

fn now_ms() -> ServiceResult<i64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .map_err(|e| vec![format!("Clock error: {e}")])
}

impl DeployRuntime {
    /// Like Scala: gracefulExit(program: F[Either[Seq[String], String]])
    async fn graceful_exit<F>(program: F)
    where F: std::future::Future<Output = ServiceResult<String>> {
        let attempted = program.await;

        // Note: usage of the sync IO is not a good practice in the async context. The reason of such impl
        // is because ProposeService API is async and that DeployRuntime is used only in CLI context where it will not influence the performance.
        match attempted {
            Ok(msg) => {
                println!("{msg}");
            }
            Err(errors) => {
                for e in errors {
                    eprintln!("{e}");
                }
                exit(1);
            }
        }
    }

    pub async fn propose<S: ProposeService>(mut svc: S, print_unmatched_sends: bool) {
        Self::graceful_exit(
            svc.propose(print_unmatched_sends)
                .map(|res| res.map(|rs| format!("Response: {rs}"))),
        )
        .await
    }

    pub async fn get_block<S: DeployService>(svc: &mut S, hash: String) {
        Self::graceful_exit(svc.get_block(BlockQuery { hash })).await
    }

    pub async fn get_blocks<S: DeployService>(svc: &mut S, depth: i32) {
        Self::graceful_exit(svc.get_blocks(BlocksQuery { depth })).await
    }

    pub async fn visualize_dag<S: DeployService>(
        svc: &mut S,
        depth: i32,
        show_justification_lines: bool,
    ) {
        Self::graceful_exit(svc.visualize_dag(VisualizeDagQuery {
            depth,
            show_justification_lines,
            start_block_number: 0,
        }))
        .await
    }

    pub async fn machine_verifiable_dag<S: DeployService>(svc: &mut S) {
        Self::graceful_exit(svc.machine_verifiable_dag(MachineVerifyQuery {})).await
    }

    pub async fn listen_for_continuation_at_name<S: DeployService + Clone>(
        svc: &mut S,
        names: Vec<Name>,
    ) {
        // Use graceful_exit like other methods, but with polling logic
        Self::graceful_exit(async {
            listen_at_name::listen_at_names_until_changes(names, |pars| {
                let mut value = svc.clone();
                async move {
                    value
                        .listen_for_continuation_at_name(ContinuationAtNameQuery {
                            depth: i32::MAX,
                            names: pars,
                        })
                        .await
                }
            })
            .await
            .map(|res| format!("{:?}", res))
        })
        .await
    }

    pub async fn find_deploy<S: DeployService>(svc: &mut S, deploy_id: &[u8]) {
        Self::graceful_exit(svc.find_deploy(FindDeployQuery {
            deploy_id: Bytes::copy_from_slice(deploy_id),
        }))
        .await
    }

    /// Accepts a Rholang source file and deploys it
    // Changed by DR-134 (DR-66 item 2): the deploy is an owner-direct offer.
    // It signs the genesis schedule of the shard: the schedule of
    // `resource_policy` (the hexadecimal `resource-policy` of the shard's
    // genesis configuration) or, without it, the default resource schedule of
    // the shipped configurations.
    #[allow(clippy::too_many_arguments)]
    pub async fn deploy_file_program<S: DeployService>(
        svc: &mut S,
        phlo_limit: i64,
        phlo_price: shared::rust::token_amount::TokenAmount,
        valid_after_block: i64,
        private_key: &PrivateKey,
        file: &str,
        shard_id: &str,
        resource_policy: Option<&str>,
    ) {
        Self::graceful_exit(async {
            // Try reading file (Scala: Try(Source.fromFile(...)).toEither)
            let code = match tokio::fs::read_to_string(file).await {
                Ok(code) => code,
                Err(e) => return Err(vec![format!("Error with given file:\n{e}")]),
            };

            let now_ms = match SystemTime::now().duration_since(UNIX_EPOCH) {
                Ok(duration) => duration.as_millis() as i64,
                Err(e) => return Err(vec![format!("Clock error: {e}")]),
            };

            // Changed by DR-134 (DR-66 item 2): the body-only deploy is
            // replaced by the owner-direct offer below.
            // let d = DeployData {
            //     term: code,
            //     time_stamp: now_ms,
            //     phlo_price,
            //     phlo_limit,
            //     valid_after_block_number: valid_after_block,
            //     shard_id: shard_id.to_string(),
            //     expiration_timestamp: None,
            // };
            //
            // // Signed(d, Secp256k1, privateKey)
            // let signed = match Signed::create(
            //     d,
            //     Box::new(crypto::rust::signatures::secp256k1::Secp256k1),
            //     private_key.clone(),
            // ) {
            //     Ok(signed) => signed,
            //     Err(e) => return Err(vec![format!("Failed to sign deploy: {e}")]),
            // };
            let Ok(phlo_limit) = u64::try_from(phlo_limit) else {
                return Err(vec!["The phlo limit must be nonnegative".to_string()]);
            };
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the price is dev's
            // `TokenAmount`, held as a U256 token amount with no conversion, so every price of
            // dev's range is signed (C16). The pre-merge code was:
            // let Ok(phlo_price) = u64::try_from(phlo_price) else {
            //     return Err(vec!["The phlo price must be nonnegative".to_string()]);
            // };
            let phlo_price = shared::rust::u256::U256::from(phlo_price);
            let genesis_policy = match resource_policy {
                Some(encoded) => {
                    let bytes = hex::decode(encoded)
                        .map_err(|e| vec![format!("Invalid resource policy hex: {e}")])?;
                    Some(
                        PhloGenesisPolicy::decode(&bytes)
                            .map_err(|e| vec![format!("Invalid resource policy: {e}")])?,
                    )
                }
                None => None,
            };
            let schedule = match &genesis_policy {
                Some(policy) => policy
                    .schedule()
                    .map_err(|e| vec![format!("Invalid resource policy schedule: {e}")])?,
                None => default_resource_schedule(shard_id),
            };
            let body = DeployData {
                term: code,
                language: "rholang".to_string(),
                time_stamp: now_ms,
                valid_after_block_number: valid_after_block,
                shard_id: shard_id.to_string(),
                expiration_timestamp: None,
                authority_presentations: Vec::new(),
                parameters: Vec::new(),
            };
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): dev checks
            // `d.validate_amounts()` before it signs a body-only deploy: the limit is nonnegative
            // and the limit times the price is a `TokenAmount`. The limit conversion above checks
            // the first bound, and `owner_direct_offer` refuses a REV ceiling, the limit times the
            // price plus the fixed fee, above 2^256-1 (D8), which implies the second.
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 28; step 7): on protocol 6
            // the CLI signs the exact offer, which refuses a REV ceiling, the limit times the
            // price, above 2^256-1. It was:
            // let signed =
            //     match owner_direct_offer(private_key, body, phlo_limit, phlo_price, &schedule) {
            //         Ok(signed) => signed,
            //         Err(e) => return Err(vec![format!("Failed to sign deploy: {e}")]),
            //     };
            let signed = match Self::offer(private_key, body, phlo_limit, phlo_price, &schedule) {
                Ok(signed) => signed,
                Err(e) => return Err(vec![format!("Failed to sign deploy: {e}")]),
            };

            let resp = match svc.deploy(signed).await {
                Ok(resp) => resp,
                Err(e) => return Err(e),
            };
            Ok(format!("Response: {resp}"))
        })
        .await
    }

    pub async fn transfer_program<S: DeployService>(
        svc: &mut S,
        to: &str,
        amount: i64,
        params: &DeployParams,
        private_key: &PrivateKey,
    ) {
        Self::graceful_exit(async {
            let signed = Self::transfer_deploy(to, amount, params, private_key, now_ms()?)
                .map_err(|e| vec![e])?;
            let resp = svc.deploy(signed).await?;
            Ok(format!("Response: {resp}"))
        })
        .await
    }

    pub async fn wallet_balance_program<S: DeployService>(
        svc: &mut S,
        address: &str,
        block_hash: Option<String>,
    ) {
        Self::graceful_exit(async {
            let term = native::balance_term(address).map_err(|e| vec![e])?;
            let data = svc
                .exploratory_deploy(ExploratoryDeployQuery {
                    term,
                    block_hash: block_hash.unwrap_or_default(),
                    use_pre_state_hash: false,
                })
                .await?;
            let result = data
                .first()
                .ok_or_else(|| vec![format!("no balance returned for {address}")])?;
            let balance = native::parse_balance(result).map_err(|e| vec![e])?;
            Ok(format!("Balance of {address}: {balance}"))
        })
        .await
    }

    pub fn transfer_deploy(
        to: &str,
        amount: i64,
        params: &DeployParams,
        private_key: &PrivateKey,
        time_stamp: i64,
        // Changed by the ca-canary merge of 2026-11-25 (DR-134; ruling "Branch v6.1
        // envelope"): a transfer is an owner-direct offered envelope. It was:
        // ) -> Result<Signed<DeployData>, String> {
    ) -> Result<DeployDataProto, String> {
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the native term takes a
        // 256-bit REV amount. The CLI amount stays an i64, and a negative amount is refused with
        // the message of the native term. The line was
        // `let term = native::transfer_term(to, amount)?;`.
        let amount = u64::try_from(amount)
            .map(shared::rust::u256::U256::from_u64)
            .map_err(|_| "Amount must be positive value".to_string())?;
        let term = native::transfer_term(to, amount)?;
        Self::signed_deploy(term, params, private_key, time_stamp)
    }

    // Changed by the ca-canary merge of 2026-11-25 (DR-134; ruling "Branch v6.1
    // envelope"): the deploy is an owner-direct offer that signs the default
    // resource schedule of the shard, as `deploy_file_program` does without a
    // `resource_policy`. It was:
    // pub fn signed_deploy(
    //     term: String,
    //     params: &DeployParams,
    //     private_key: &PrivateKey,
    //     time_stamp: i64,
    // ) -> Result<Signed<DeployData>, String> {
    //     let d = DeployData {
    //         term,
    //         time_stamp,
    //         phlo_price: params.phlo_price.clone(),
    //         phlo_limit: params.phlo_limit,
    //         valid_after_block_number: params.valid_after_block,
    //         shard_id: params.shard_id.clone(),
    //         expiration_timestamp: None,
    //         parameters: Vec::new(),
    //     };
    //     d.validate_amounts()?;
    //     Signed::create(
    //         d,
    //         Box::new(crypto::rust::signatures::secp256k1::Secp256k1),
    //         private_key.clone(),
    //     )
    //     .map_err(|e| format!("Failed to sign deploy: {e}"))
    // }
    pub fn signed_deploy(
        term: String,
        params: &DeployParams,
        private_key: &PrivateKey,
        time_stamp: i64,
    ) -> Result<DeployDataProto, String> {
        let phlo_limit = u64::try_from(params.phlo_limit)
            .map_err(|_| "The phlo limit must be nonnegative".to_string())?;
        let phlo_price = shared::rust::u256::U256::from(params.phlo_price.clone());
        let body = DeployData {
            term,
            language: "rholang".to_string(),
            time_stamp,
            valid_after_block_number: params.valid_after_block,
            shard_id: params.shard_id.clone(),
            expiration_timestamp: None,
            authority_presentations: Vec::new(),
            parameters: Vec::new(),
        };
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 28; step 7): on protocol 6 the
        // CLI signs the exact offer. The line was `owner_direct_offer(`.
        Self::offer(
            private_key,
            body,
            phlo_limit,
            phlo_price,
            &default_resource_schedule(&params.shard_id),
        )
        .map_err(|e| format!("Failed to sign deploy: {e}"))
    }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 28; step 7): the offer that the CLI
    // signs. On protocol 6 the gate admits only an exact intent (plan Q-B1 (a)): its sources are
    // the paying wallets that the gate computes from the term (B.4), each cap is the price times
    // the limit, and no source permits a fee or names a resource.
    pub fn offer(
        private_key: &PrivateKey,
        body: DeployData,
        phlo_limit: u64,
        phlo_price: U256,
        schedule: &PhloScheduleV1<'_>,
    ) -> Result<DeployDataProto, CasperError> {
        // Changed by the ca-canary merge of 2026-11-28 (D.3; the user's ruling of 2026-11-29): a
        // schedule of another protocol is refused. The CLI signed the owner-direct offer for it,
        // whose one source is not a paying wallet, so every node refused it
        // (casper/tests/v6/gate_spec.rs, the_gate_refuses_an_intent_that_misses_a_paying_wallet).
        // It was:
        // sed -n '422,424p' ~/.claude/plans/ca-merge-d123-pre-apply/casper__src__rust__util__comm__deploy_runtime.rs
        if u64::try_from(PROTOCOL_V6).ok() != Some(schedule.protocol_version) {
            return Err(CasperError::RuntimeError(format!(
                "the node accepts only protocol {PROTOCOL_V6} offers, not protocol {}",
                schedule.protocol_version
            )));
        }
        let signer = WalletOwner::from_public_key(&Secp256k1.to_public(private_key))
            .map_err(|e| CasperError::RuntimeError(e.to_string()))?;
        let signer_alone = Self::exact_offer(
            private_key,
            body.clone(),
            phlo_limit,
            phlo_price,
            schedule,
            std::slice::from_ref(&signer),
        )?;
        let envelope =
            DeployEnvelope::from_proto(signer_alone.clone(), offered_funded_v6_limits().envelope)
                .map_err(CasperError::RuntimeError)?;
        let payers = Self::paying_wallets(&envelope, phlo_limit)?;
        match payers.as_slice() == std::slice::from_ref(&signer) {
            true => Ok(signer_alone),
            false => {
                Self::exact_offer(private_key, body, phlo_limit, phlo_price, schedule, &payers)
            }
        }
    }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 28; step 7): the paying wallets that
    // the gate computes for `envelope`, read from its term as `meter::classify` reads it: the
    // parsed term is filled with the signed limit, and its self-sealed process, its named owners
    // and its bare stack select the payers. A term that does not parse pays as its signers, and
    // the gate refuses it. A compound whose joint wallet holds REV at the pre-state pays as one
    // wallet at the gate, which the client cannot read here.
    fn paying_wallets(
        envelope: &DeployEnvelope,
        phlo_limit: u64,
    ) -> Result<Vec<WalletOwner>, CasperError> {
        let parsed = normalizer_env_from_envelope(envelope).ok().and_then(|env| {
            Compiler::source_to_adt_with_normalizer_env(&envelope.body().term, env).ok()
        });
        let (named, sealed, bare_stack) = match parsed {
            Some(mut term) => {
                fill_firing_limits(&mut term, phlo_limit);
                let bare_stack = has_bare_stack(&term);
                let (named, sealed) = match self_sealed_envelope(&term) {
                    Some(process) => (Vec::new(), vec![process]),
                    None => (named_owners(&term), Vec::new()),
                };
                dismantle_term(term);
                (named, sealed, bare_stack)
            }
            None => (Vec::new(), Vec::new(), false),
        };
        Ok(GateInput::from_envelope(envelope, named)?
            .with_sealed(sealed)
            .with_bare_stack(bare_stack)
            .paying_wallets())
    }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 28; step 7): the exact offer of
    // `payers`, which `private_key` signs under the genesis schedule at `phlo_price`. Each payer is
    // one source at its wallet channel id, with both caps at the price times the limit, no fee and
    // no resource; the total exposure is the same product, since protocol 6 has no fee.
    fn exact_offer(
        private_key: &PrivateKey,
        body: DeployData,
        phlo_limit: u64,
        phlo_price: U256,
        genesis_schedule: &PhloScheduleV1<'_>,
        payers: &[WalletOwner],
    ) -> Result<DeployDataProto, CasperError> {
        let invalid =
            |message: String| CasperError::RuntimeError(format!("exact offer: {message}"));
        let limits = offered_funded_v6_limits().envelope.payload;
        let schedule = PhloScheduleV1 {
            actual_price: phlo_price,
            ..genesis_schedule.clone()
        };
        let ceiling = phlo_price
            .mul_u64(phlo_limit)
            .ok_or_else(|| invalid("the REV ceiling overflows".to_string()))?;
        let mut custodies = Vec::with_capacity(payers.len());
        for payer in payers {
            custodies.push(wallet_channel_id(payer));
        }
        let mut sources = Vec::with_capacity(custodies.len());
        for custody in &custodies {
            let source = PhloSourcePolicyV1::new(
                custody,
                ceiling,
                ceiling,
                false,
                Vec::new(),
                PhloSourceLimits {
                    wire: limits.funding.wire,
                    resource_permissions: 0,
                    authority_nodes: limits.funding.authority_nodes,
                },
            )
            .map_err(|e| invalid(e.to_string()))?;
            sources.push(source);
        }
        let schedule_commitment = schedule
            .digest(PhloGenesisPolicy::LIMITS)
            .map_err(|e| invalid(e.to_string()))?;
        let funding = PhloFundingIntentV3 {
            base: PhloFundingIntentV1 {
                controls: PhloControlsV1 {
                    limit: phlo_limit,
                    price_ceiling: phlo_price,
                    required_owner_ceilings: vec![phlo_price],
                    permitted_schedules: vec![schedule.clone()],
                },
                schedule_commitment,
                total_exposure: ceiling,
                sources,
            },
            grant_uses: Vec::new(),
            conversion: PhloConversionCompositionV3::NoConversion,
        }
        .encode(PhloFundingIntentV3Limits {
            wire: limits.funding.wire,
            base: limits.funding,
            grant_uses: limits.funding.wire.total_bytes / 8,
            grant_id_bytes: limits.funding.wire.field_bytes,
            quote_evidence_bytes: limits.funding.wire.field_bytes,
        })
        .map_err(|e| invalid(e.to_string()))?;
        let limit = i64::try_from(phlo_limit)
            .map_err(|_| invalid("the phlo limit exceeds an i64".to_string()))?;
        let payload = OfferedFundedDeploy::new(body, funding, limit, phlo_price, limits)
            .map_err(|e| invalid(e.to_string()))?;
        let signed =
            Cosigned::create_single_envelope(payload, Box::new(Secp256k1), private_key.clone())
                .map_err(|e| invalid(e.to_string()))?;
        OfferedFundedDeploy::to_proto(&signed).map_err(|e| invalid(e.to_string()))
    }

    // Retired by the ca-canary merge of 2026-11-28 (D.4, approval A4 row G9): the commented
    // `envelope_prepare` and the rest of Greg's cosigned-envelope tooling, which writes the
    // Cosignature fields 16 and 17 that the v6.1 envelope reserves; it is not adopted. Restore:
    // sed -n '567,676p' ~/.claude/plans/ca-merge-d4-pre-apply/casper__src__rust__util__comm__deploy_runtime.rs

    pub async fn last_finalized_block<S: DeployService>(svc: &mut S) {
        Self::graceful_exit(svc.last_finalized_block()).await
    }

    pub async fn is_finalized<S: DeployService>(svc: &mut S, block_hash: String) {
        Self::graceful_exit(svc.is_finalized(IsFinalizedQuery { hash: block_hash })).await
    }

    pub async fn bond_status<S: DeployService>(svc: &mut S, public_key: &PublicKey) {
        Self::graceful_exit(svc.bond_status(BondStatusQuery {
            public_key: Bytes::from(public_key.bytes.clone()),
        }))
        .await
    }

    pub async fn status<S: DeployService>(svc: &mut S) { Self::graceful_exit(svc.status()).await }
}

// Retired by the ca-canary merge of 2026-11-28 (D.4, approval A4 row G9): the commented tests of
// Greg's cosigned-envelope tooling (`mod envelope_tests`), which retire with it. Restore:
// sed -n '696,768p' ~/.claude/plans/ca-merge-d4-pre-apply/casper__src__rust__util__comm__deploy_runtime.rs
