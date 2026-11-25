use std::collections::{BTreeMap, HashMap};
use std::num::NonZeroUsize;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::{ETuple, Expr, Par};
use num_bigint::BigInt;
use rholang::rust::interpreter::accounting::monetary_allocation::MonetaryCursorTransition;
use rholang::rust::interpreter::rho_type::{
    Extractor, RhoBigInt, RhoBoolean, RhoByteArray, RhoList, RhoNil, RhoNumber, RhoString,
};
use rspace_plus_plus::rspace::history::Either;
use shared::rust::u256::U256;

use crate::rust::errors::CasperError;
use crate::rust::util::rholang::system_deploy::SystemDeployTrait;
use crate::rust::util::rholang::system_deploy_user_error::SystemDeployUserError;

mod phlo;
pub use phlo::ApplyPhloCostDeploy;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum VaultRole {
    General,
    ValidatorFuel,
}

impl VaultRole {
    fn as_str(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::ValidatorFuel => "ValidatorFuel",
        }
    }
}

pub fn lifecycle_random(reservation_id: &[u8; 32], phase: u8) -> Blake2b512Random {
    let mut seed = Vec::new();
    seed.extend_from_slice(b"f1r3node:vault-cost-lifecycle:v1");
    seed.extend_from_slice(reservation_id);
    seed.push(phase);
    Blake2b512Random::create_from_bytes(&seed)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VaultAllocation {
    pub address: String,
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the reserved amount is a U256 token
    // amount (C12). It was:
    // pub role: VaultRole,
    // pub amount: i64,
    pub role: VaultRole,
    pub amount: U256,
}

impl VaultAllocation {
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the reserved amount is a U256 token
    // amount. They were:
    // pub fn new(address: String, amount: i64) -> Result<Self, CasperError> {
    //     Self::with_role(address, VaultRole::General, amount)
    // }
    //
    // pub fn validator_fuel(address: String, amount: i64) -> Result<Self, CasperError> {
    //     Self::with_role(address, VaultRole::ValidatorFuel, amount)
    // }
    pub fn new(address: String, amount: U256) -> Result<Self, CasperError> {
        Self::with_role(address, VaultRole::General, amount)
    }

    pub fn validator_fuel(address: String, amount: U256) -> Result<Self, CasperError> {
        Self::with_role(address, VaultRole::ValidatorFuel, amount)
    }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): a U256 amount is never negative, so
    // the check refuses only zero (C12). It was:
    // pub fn with_role(address: String, role: VaultRole, amount: i64) -> Result<Self, CasperError> {
    //     if amount <= 0 {
    //         return Err(CasperError::RuntimeError(
    //             "vault allocation must be positive".to_string(),
    //         ));
    //     }
    pub fn with_role(address: String, role: VaultRole, amount: U256) -> Result<Self, CasperError> {
        if amount.is_zero() {
            return Err(CasperError::RuntimeError(
                "vault allocation must be positive".to_string(),
            ));
        }
        rholang::rust::interpreter::util::vault_address::VaultAddress::parse(&address)
            .map_err(CasperError::RuntimeError)?;
        Ok(Self {
            address,
            role,
            amount,
        })
    }
}

fn canonical_allocations(
    allocations: Vec<VaultAllocation>,
) -> Result<Vec<VaultAllocation>, CasperError> {
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the totals are U256 token amounts,
    // and `checked_add` keeps the overflow refusal. It was:
    // let mut canonical = BTreeMap::<(String, VaultRole), i64>::new();
    let mut canonical = BTreeMap::<(String, VaultRole), U256>::new();
    for allocation in allocations {
        let allocation =
            VaultAllocation::with_role(allocation.address, allocation.role, allocation.amount)?;
        let amount = canonical
            .entry((allocation.address, allocation.role))
            .or_default();
        *amount = amount
            .checked_add(allocation.amount)
            .ok_or_else(|| CasperError::RuntimeError("vault allocation overflow".to_string()))?;
    }
    if canonical.is_empty() {
        return Err(CasperError::RuntimeError(
            "cost reservation requires at least one vault allocation".to_string(),
        ));
    }
    Ok(canonical
        .into_iter()
        .map(|((address, role), amount)| VaultAllocation {
            address,
            role,
            amount,
        })
        .collect())
}

fn allocation_par(allocations: &[VaultAllocation]) -> Par {
    RhoList::create_par(
        allocations
            .iter()
            .map(|allocation| {
                Par::default().with_exprs(vec![Expr {
                    expr_instance: Some(ExprInstance::ETupleBody(ETuple {
                        ps: vec![
                            RhoString::create_par(allocation.address.clone()),
                            RhoString::create_par(allocation.role.as_str().to_string()),
                            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the amount
                            // reaches Rholang as a BigInt term, never as a GInt (D14). It was:
                            // RhoNumber::create_par(allocation.amount),
                            RhoBigInt::create_par(&BigInt::from(allocation.amount)),
                        ],
                        locally_free: Vec::new(),
                        connective_used: false,
                    })),
                }])
            })
            .collect(),
    )
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VaultSettlement {
    pub address: String,
    pub role: VaultRole,
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the burn and the fee are U256 token
    // amounts (C12). They were:
    // pub burn: i64,
    // pub fee: i64,
    pub burn: U256,
    pub fee: U256,
}

impl VaultSettlement {
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the burn and the fee are U256 token
    // amounts. They were:
    // pub fn new(address: String, burn: i64, fee: i64) -> Result<Self, CasperError> {
    //     Self::with_role(address, VaultRole::General, burn, fee)
    // }
    //
    // pub fn validator_fuel(address: String, burn: i64) -> Result<Self, CasperError> {
    //     Self::with_role(address, VaultRole::ValidatorFuel, burn, 0)
    // }
    pub fn new(address: String, burn: U256, fee: U256) -> Result<Self, CasperError> {
        Self::with_role(address, VaultRole::General, burn, fee)
    }

    pub fn validator_fuel(address: String, burn: U256) -> Result<Self, CasperError> {
        Self::with_role(address, VaultRole::ValidatorFuel, burn, U256::ZERO)
    }

    pub fn with_role(
        address: String,
        role: VaultRole,
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the burn and the fee are U256
        // token amounts. They were:
        // burn: i64,
        // fee: i64,
        //     ) -> Result<Self, CasperError> {
        burn: U256,
        fee: U256,
    ) -> Result<Self, CasperError> {
        rholang::rust::interpreter::util::vault_address::VaultAddress::parse(&address)
            .map_err(CasperError::RuntimeError)?;
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): a U256 amount is never negative,
        // so the negative check is gone (C12). It was:
        // if burn < 0 || fee < 0 {
        //     return Err(CasperError::RuntimeError(
        //         "vault settlement amounts must be non-negative".to_string(),
        //     ));
        // }
        burn.checked_add(fee)
            .ok_or_else(|| CasperError::RuntimeError("vault settlement overflow".to_string()))?;
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): a fee is positive when its U256
        // amount is not zero. It was:
        // if role == VaultRole::ValidatorFuel && fee != 0 {
        //     return Err(CasperError::RuntimeError(
        //         "validator fuel cannot pay a client fee".to_string(),
        //     ));
        // }
        if role == VaultRole::ValidatorFuel && !fee.is_zero() {
            return Err(CasperError::RuntimeError(
                "validator fuel cannot pay a client fee".to_string(),
            ));
        }
        Ok(Self {
            address,
            role,
            burn,
            fee,
        })
    }
}

fn canonical_settlements(
    settlements: Vec<VaultSettlement>,
) -> Result<Vec<VaultSettlement>, CasperError> {
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the totals are U256 token amounts,
    // and `checked_add` keeps each overflow refusal. It was:
    // let mut canonical = BTreeMap::<(String, VaultRole), (i64, i64)>::new();
    let mut canonical = BTreeMap::<(String, VaultRole), (U256, U256)>::new();
    for settlement in settlements {
        let settlement = VaultSettlement::with_role(
            settlement.address,
            settlement.role,
            settlement.burn,
            settlement.fee,
        )?;
        let totals = canonical
            .entry((settlement.address, settlement.role))
            .or_default();
        totals.0 = totals
            .0
            .checked_add(settlement.burn)
            .ok_or_else(|| CasperError::RuntimeError("vault burn total overflow".to_string()))?;
        totals.1 = totals
            .1
            .checked_add(settlement.fee)
            .ok_or_else(|| CasperError::RuntimeError("vault fee total overflow".to_string()))?;
        totals.0.checked_add(totals.1).ok_or_else(|| {
            CasperError::RuntimeError("vault settlement total overflow".to_string())
        })?;
    }
    if canonical.is_empty() {
        return Err(CasperError::RuntimeError(
            "cost settlement requires at least one vault allocation".to_string(),
        ));
    }
    canonical
        .into_iter()
        .map(|((address, role), (burn, fee))| VaultSettlement::with_role(address, role, burn, fee))
        .collect()
}

fn settlement_par(settlements: &[VaultSettlement]) -> Par {
    RhoList::create_par(
        settlements
            .iter()
            .map(|settlement| {
                Par::default().with_exprs(vec![Expr {
                    expr_instance: Some(ExprInstance::ETupleBody(ETuple {
                        ps: vec![
                            RhoString::create_par(settlement.address.clone()),
                            RhoString::create_par(settlement.role.as_str().to_string()),
                            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the burn and
                            // the fee reach Rholang as BigInt terms, never as GInts (D14). They
                            // were:
                            // RhoNumber::create_par(settlement.burn),
                            // RhoNumber::create_par(settlement.fee),
                            RhoBigInt::create_par(&BigInt::from(settlement.burn)),
                            RhoBigInt::create_par(&BigInt::from(settlement.fee)),
                        ],
                        locally_free: Vec::new(),
                        connective_used: false,
                    })),
                }])
            })
            .collect(),
    )
}

fn process_result(value: (bool, Either<String, ()>)) -> Either<SystemDeployUserError, ()> {
    match value {
        (true, _) => Either::Right(()),
        (false, Either::Left(error)) => Either::Left(SystemDeployUserError::new(error)),
        _ => Either::Left(SystemDeployUserError::new(
            "vault cost operation failed without a cause".to_string(),
        )),
    }
}

fn return_channel(env: HashMap<String, Par>) -> Result<Par, CasperError> {
    env.get("sys:casper:return").cloned().ok_or_else(|| {
        CasperError::RuntimeError("return channel is absent from system deploy env".to_string())
    })
}

#[derive(Clone)]
pub struct ApplyCostDeploy {
    pub reservation_id: Vec<u8>,
    pub allocations: Vec<VaultAllocation>,
    pub settlements: Vec<VaultSettlement>,
    pub fee_address: String,
    pub initial_rand: Blake2b512Random,
    // Unchanged by the dev merge of 2026-11-18 (DR-138 item 22): the fee cursor carries no amount;
    // its i64 is the payer count, which stays i64 (C12).
    fee_cursor: Option<(MonetaryCursorTransition, i64)>,
}

impl ApplyCostDeploy {
    pub fn new(
        reservation_id: [u8; 32],
        allocations: Vec<VaultAllocation>,
        settlements: Vec<VaultSettlement>,
        fee_address: String,
        initial_rand: Blake2b512Random,
    ) -> Result<Self, CasperError> {
        rholang::rust::interpreter::util::vault_address::VaultAddress::parse(&fee_address)
            .map_err(CasperError::RuntimeError)?;
        let allocations = canonical_allocations(allocations)?;
        let settlements = canonical_settlements(settlements)?;
        if allocations.len() != settlements.len()
            || allocations
                .iter()
                .zip(&settlements)
                .any(|(allocation, settlement)| {
                    allocation.address != settlement.address
                        || allocation.role != settlement.role
                        || settlement
                            .burn
                            .checked_add(settlement.fee)
                            .is_none_or(|total| total > allocation.amount)
                })
        {
            return Err(CasperError::RuntimeError(
                "cost settlement allocations do not match reservation".to_string(),
            ));
        }
        Ok(Self {
            reservation_id: reservation_id.to_vec(),
            allocations,
            settlements,
            fee_address,
            initial_rand,
            fee_cursor: None,
        })
    }

    pub fn with_fee_cursor(
        mut self,
        transition: MonetaryCursorTransition,
        payer_count: NonZeroUsize,
    ) -> Result<Self, CasperError> {
        transition
            .checked_successor(transition.scope(), transition.expected(), payer_count)
            .map_err(|error| CasperError::RuntimeError(error.to_string()))?;
        let count = i64::try_from(payer_count.get()).map_err(|_| {
            CasperError::RuntimeError("monetary payer count exceeds i64".to_string())
        })?;
        self.fee_cursor = Some((transition, count));
        Ok(self)
    }
}

impl SystemDeployTrait for ApplyCostDeploy {
    type Output = (RhoBoolean, Either<RhoString, RhoNil>);
    type Result = ();

    fn source() -> &'static str {
        r#"
        new rl(`rho:registry:lookup`), systemVaultCh,
            reservationId(`sys:casper:costReservationId`),
            allocations(`sys:casper:costAllocations`),
            charges(`sys:casper:costSettlements`),
            feeAddress(`sys:casper:costFeeAddress`),
            feeCursor(`sys:casper:costFeeCursor`),
            sysAuthToken(`sys:casper:authToken`),
            return(`sys:casper:return`) in {
          rl!(`rho:vault:system`, *systemVaultCh) |
          for (@(_, systemVault) <- systemVaultCh) {
            match *feeCursor {
              [cursor] => {
                @systemVault!("applyCost", *reservationId, *allocations, *charges, *feeAddress, cursor, *sysAuthToken, *return)
              }
              _ => { return!((false, "Invalid monetary cursor transport")) }
            }
          }
        }
        "#
    }

    fn process_result(
        value: <Self::Output as Extractor>::RustType,
    ) -> Either<SystemDeployUserError, Self::Result> {
        process_result(value)
    }

    fn as_any(&self) -> &dyn std::any::Any { self }

    fn rand(&self) -> Blake2b512Random { self.initial_rand.clone() }

    fn env(&mut self) -> HashMap<String, Par> {
        let mut env = HashMap::new();
        env.insert(
            "sys:casper:costReservationId".to_string(),
            RhoByteArray::create_par(self.reservation_id.clone()),
        );
        env.insert(
            "sys:casper:costAllocations".to_string(),
            allocation_par(&self.allocations),
        );
        env.insert(
            "sys:casper:costSettlements".to_string(),
            settlement_par(&self.settlements),
        );
        env.insert(
            "sys:casper:costFeeAddress".to_string(),
            RhoString::create_par(self.fee_address.clone()),
        );
        let cursor = match &self.fee_cursor {
            None => RhoNil::create_par(),
            Some((transition, count)) => Par {
                exprs: vec![Expr {
                    expr_instance: Some(ExprInstance::ETupleBody(ETuple {
                        ps: vec![
                            RhoByteArray::create_par(transition.scope().to_vec()),
                            RhoNumber::create_par(*count),
                            RhoNumber::create_par(transition.expected().revision()),
                            RhoNumber::create_par(transition.expected().position()),
                            RhoNumber::create_par(transition.next().revision()),
                            RhoNumber::create_par(transition.next().position()),
                        ],
                        ..Default::default()
                    })),
                }],
                ..Default::default()
            },
        };
        env.insert(
            "sys:casper:costFeeCursor".to_string(),
            RhoList::create_par(vec![cursor]),
        );
        let (key, value) = self.mk_sys_auth_token();
        env.insert(key, value);
        let (key, value) = self.mk_return_channel();
        env.insert(key, value);
        env
    }

    fn return_channel(&mut self) -> Result<Par, CasperError> { return_channel(self.env()) }
}

#[derive(Clone)]
pub struct ProtocolMintDeploy {
    pub target_address: String,
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the minted amount is a U256 token
    // amount (C12). It was:
    // pub amount: i64,
    pub amount: U256,
    pub initial_rand: Blake2b512Random,
}

impl ProtocolMintDeploy {
    pub fn new(
        target_address: String,
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the minted amount is a U256
        // token amount. It was:
        // amount: i64,
        amount: U256,
        initial_rand: Blake2b512Random,
    ) -> Result<Self, CasperError> {
        let allocation = VaultAllocation::new(target_address, amount)?;
        Ok(Self {
            target_address: allocation.address,
            amount: allocation.amount,
            initial_rand,
        })
    }
}

impl SystemDeployTrait for ProtocolMintDeploy {
    type Output = (RhoBoolean, Either<RhoString, RhoNil>);
    type Result = ();

    fn source() -> &'static str {
        r#"
        new rl(`rho:registry:lookup`), systemVaultCh,
            targetAddress(`sys:casper:mintTargetAddress`),
            amount(`sys:casper:mintAmount`),
            sysAuthToken(`sys:casper:authToken`),
            return(`sys:casper:return`) in {
          rl!(`rho:vault:system`, *systemVaultCh) |
          for (@(_, systemVault) <- systemVaultCh) {
            @systemVault!("protocolMint", *targetAddress, *amount, *sysAuthToken, *return)
          }
        }
        "#
    }

    fn process_result(
        value: <Self::Output as Extractor>::RustType,
    ) -> Either<SystemDeployUserError, Self::Result> {
        process_result(value)
    }

    fn as_any(&self) -> &dyn std::any::Any { self }

    fn rand(&self) -> Blake2b512Random { self.initial_rand.clone() }

    fn env(&mut self) -> HashMap<String, Par> {
        let mut env = HashMap::new();
        env.insert(
            "sys:casper:mintTargetAddress".to_string(),
            RhoString::create_par(self.target_address.clone()),
        );
        env.insert(
            "sys:casper:mintAmount".to_string(),
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the minted amount reaches
            // Rholang as a BigInt term (D14). It was:
            // RhoNumber::create_par(self.amount),
            RhoBigInt::create_par(&BigInt::from(self.amount)),
        );
        let (key, value) = self.mk_sys_auth_token();
        env.insert(key, value);
        let (key, value) = self.mk_return_channel();
        env.insert(key, value);
        env
    }

    fn return_channel(&mut self) -> Result<Par, CasperError> { return_channel(self.env()) }
}

#[derive(Clone)]
pub struct ProtocolBurnDeploy {
    pub target_address: String,
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the burned amount is a U256 token
    // amount (C12). It was:
    // pub amount: i64,
    pub amount: U256,
    pub initial_rand: Blake2b512Random,
}

impl ProtocolBurnDeploy {
    pub fn new(
        target_address: String,
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the burned amount is a U256
        // token amount. It was:
        // amount: i64,
        amount: U256,
        initial_rand: Blake2b512Random,
    ) -> Result<Self, CasperError> {
        rholang::rust::interpreter::util::vault_address::VaultAddress::parse(&target_address)
            .map_err(CasperError::RuntimeError)?;
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): a U256 amount is never negative,
        // so the negative check is gone (C12). It was:
        // if amount < 0 {
        //     return Err(CasperError::RuntimeError(
        //         "protocol burn amount must be non-negative".to_string(),
        //     ));
        // }
        Ok(Self {
            target_address,
            amount,
            initial_rand,
        })
    }
}

impl SystemDeployTrait for ProtocolBurnDeploy {
    type Output = (RhoBoolean, Either<RhoString, RhoNil>);
    type Result = ();

    fn source() -> &'static str {
        r#"
        new rl(`rho:registry:lookup`), systemVaultCh,
            targetAddress(`sys:casper:burnTargetAddress`),
            amount(`sys:casper:burnAmount`),
            sysAuthToken(`sys:casper:authToken`),
            return(`sys:casper:return`) in {
          rl!(`rho:vault:system`, *systemVaultCh) |
          for (@(_, systemVault) <- systemVaultCh) {
            @systemVault!("protocolBurn", *targetAddress, *amount, *sysAuthToken, *return)
          }
        }
        "#
    }

    fn process_result(
        value: <Self::Output as Extractor>::RustType,
    ) -> Either<SystemDeployUserError, Self::Result> {
        process_result(value)
    }

    fn as_any(&self) -> &dyn std::any::Any { self }

    fn rand(&self) -> Blake2b512Random { self.initial_rand.clone() }

    fn env(&mut self) -> HashMap<String, Par> {
        let mut env = HashMap::new();
        env.insert(
            "sys:casper:burnTargetAddress".to_string(),
            RhoString::create_par(self.target_address.clone()),
        );
        env.insert(
            "sys:casper:burnAmount".to_string(),
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the burned amount reaches
            // Rholang as a BigInt term (D14). It was:
            // RhoNumber::create_par(self.amount),
            RhoBigInt::create_par(&BigInt::from(self.amount)),
        );
        let (key, value) = self.mk_sys_auth_token();
        env.insert(key, value);
        let (key, value) = self.mk_return_channel();
        env.insert(key, value);
        env
    }

    fn return_channel(&mut self) -> Result<Par, CasperError> { return_channel(self.env()) }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use rholang::rust::interpreter::compiler::compiler::Compiler;

    use super::*;

    // Added by the dev merge of 2026-11-18 (DR-138 item 22): the U256 token amount of a literal,
    // for the amounts that were i64 literals.
    fn amount(value: u64) -> U256 { U256::from_u64(value) }

    fn address(tag: u8) -> String {
        rholang::rust::interpreter::util::vault_address::VaultAddress::from_unforgeable(
            &models::rhoapi::GPrivate { id: vec![tag; 32] },
        )
        .to_base58()
    }

    #[test]
    fn cost_system_sources_compile() {
        Compiler::source_to_adt(ApplyCostDeploy::source()).unwrap();
        Compiler::source_to_adt(ProtocolMintDeploy::source()).unwrap();
        Compiler::source_to_adt(ProtocolBurnDeploy::source()).unwrap();
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(128))]

        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the allocation and the
        // settlement amounts are U256 token amounts; they were the literals 1 and 0 and
        // `i64::from(present)`. The cursor fields stay Rholang numbers.
        #[test]
        fn monetary_cursor_transport_preserves_optional_values_through_injection(
            present in any::<bool>(),
            scope in any::<[u8; 32]>(),
            revision in 0_i64..i64::MAX,
            count in 1_usize..1025,
            position in any::<u16>(),
            next_position in any::<u16>(),
        ) {
            use rholang::rust::interpreter::accounting::monetary_allocation::MonetaryCursor;
            use rholang::rust::interpreter::env::Env;
            use rholang::rust::interpreter::util::allocate_new_bindings;

            let mut deploy = ApplyCostDeploy::new(
                scope,
                vec![VaultAllocation::new(address(1), U256::ONE).unwrap()],
                vec![VaultSettlement::new(address(1), U256::ZERO, amount(u64::from(present))).unwrap()],
                address(2),
                Blake2b512Random::create_from_bytes(&scope),
            ).unwrap();
            let count = NonZeroUsize::new(count).unwrap();
            let position = i64::from(position) % count.get() as i64;
            let next_position = i64::from(next_position) % count.get() as i64;
            if present {
                deploy = deploy.with_fee_cursor(
                    MonetaryCursorTransition::new(
                        scope, MonetaryCursor::new(revision, position, count).unwrap(),
                        next_position, count,
                    ).unwrap(), count,
                ).unwrap();
            }
            let key = "sys:casper:costFeeCursor".to_string();
            let transport = deploy.env().remove(&key).unwrap();
            let binding = models::rhoapi::New {
                bind_count: 1,
                uri: vec![key.clone()],
                injections: [(key, transport.clone())].into_iter().collect(),
                ..Default::default()
            };
            let injected = allocate_new_bindings(
                &binding, &Env::new(), &mut deploy.rand(), &HashMap::new(),
            ).unwrap().get(&0).unwrap();
            prop_assert_eq!(&injected, &transport);
            let fields = RhoList::unapply(&injected).unwrap();
            prop_assert_eq!(fields.len(), 1);
            if present {
                let Some(ExprInstance::ETupleBody(tuple)) = &fields[0].exprs[0].expr_instance else {
                    panic!("the present cursor must remain a tuple");
                };
                prop_assert_eq!(tuple.ps.len(), 6);
                prop_assert_eq!(RhoByteArray::unapply(&tuple.ps[0]), Some(scope.to_vec()));
                for (field, expected) in tuple.ps[1..].iter().zip([
                    count.get() as i64, revision, position, revision + 1, next_position,
                ]) {
                    prop_assert_eq!(RhoNumber::unapply(field), Some(expected));
                }
            } else {
                prop_assert_eq!(&fields[0], &RhoNil::create_par());
            }
        }
    }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the amounts are U256 token amounts
    // of the same literals.
    #[test]
    fn allocations_are_sorted_and_coalesced() {
        let first = address(1);
        let second = address(2);
        let deploy = ApplyCostDeploy::new(
            [9; 32],
            vec![
                VaultAllocation::new(second.clone(), amount(3)).unwrap(),
                VaultAllocation::new(first.clone(), amount(2)).unwrap(),
                VaultAllocation::new(second.clone(), amount(4)).unwrap(),
            ],
            vec![
                VaultSettlement::new(first.clone(), U256::ONE, U256::ONE).unwrap(),
                VaultSettlement::new(second.clone(), amount(2), amount(3)).unwrap(),
            ],
            first.clone(),
            Blake2b512Random::create_from_bytes(&[1]),
        )
        .unwrap();
        assert_eq!(deploy.allocations, vec![
            VaultAllocation::new(first, amount(2)).unwrap(),
            VaultAllocation::new(second, amount(7)).unwrap(),
        ]);
    }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the coalesced allocation overflows
    // 2^256-1 (it overflowed i64::MAX), and the other amounts are U256 token amounts of the same
    // literals.
    #[test]
    fn allocation_coalescing_rejects_overflow() {
        let payer = address(1);
        assert!(ApplyCostDeploy::new(
            [9; 32],
            vec![
                VaultAllocation::new(payer.clone(), U256::MAX).unwrap(),
                VaultAllocation::new(payer, U256::ONE).unwrap(),
            ],
            vec![VaultSettlement::new(address(1), U256::ONE, U256::ZERO).unwrap()],
            address(2),
            Blake2b512Random::create_from_bytes(&[1]),
        )
        .is_err());
    }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the amounts are the U256 zero (they
    // were the literal 0); a U256 allocation can only be zero, not negative.
    #[test]
    fn empty_and_non_positive_reservations_are_rejected() {
        assert!(ApplyCostDeploy::new(
            [0; 32],
            Vec::new(),
            vec![VaultSettlement::new(address(1), U256::ZERO, U256::ZERO).unwrap()],
            address(2),
            Blake2b512Random::create_from_bytes(&[1]),
        )
        .is_err());
        assert!(VaultAllocation::new(address(1), U256::ZERO).is_err());
    }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the amounts are U256 token amounts
    // of the same literals, and the case with the negative burn -1 is gone, because a U256 burn is
    // never negative.
    #[test]
    fn settlements_are_sorted_coalesced_and_checked() {
        let first = address(1);
        let second = address(2);
        let deploy = ApplyCostDeploy::new(
            [3; 32],
            vec![
                VaultAllocation::new(first.clone(), amount(12)).unwrap(),
                VaultAllocation::new(second.clone(), amount(29)).unwrap(),
            ],
            vec![
                VaultSettlement::new(second.clone(), amount(2), amount(3)).unwrap(),
                VaultSettlement::new(first.clone(), amount(5), amount(7)).unwrap(),
                VaultSettlement::new(second.clone(), amount(11), amount(13)).unwrap(),
            ],
            first.clone(),
            Blake2b512Random::create_from_bytes(&[2]),
        )
        .unwrap();
        assert_eq!(deploy.settlements, vec![
            VaultSettlement::new(first, amount(5), amount(7)).unwrap(),
            VaultSettlement::new(second, amount(13), amount(16)).unwrap(),
        ]);
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): a U256 burn is never negative,
        // so the type itself refuses this case. It was:
        // assert!(VaultSettlement::new(address(3), -1, 0).is_err());
        assert!(ApplyCostDeploy::new(
            [4; 32],
            vec![VaultAllocation::new(address(4), U256::ONE).unwrap()],
            Vec::new(),
            address(4),
            Blake2b512Random::create_from_bytes(&[3]),
        )
        .is_err());
    }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the amounts are U256 token amounts
    // of the same literals.
    #[test]
    fn custody_roles_remain_distinct_at_one_address() {
        let payer = address(1);
        let deploy = ApplyCostDeploy::new(
            [5; 32],
            vec![
                VaultAllocation::new(payer.clone(), amount(7)).unwrap(),
                VaultAllocation::validator_fuel(payer.clone(), amount(3)).unwrap(),
            ],
            vec![
                VaultSettlement::new(payer.clone(), amount(5), U256::ONE).unwrap(),
                VaultSettlement::validator_fuel(payer.clone(), amount(3)).unwrap(),
            ],
            address(2),
            Blake2b512Random::create_from_bytes(&[5]),
        )
        .unwrap();

        assert_eq!(deploy.allocations.len(), 2);
        assert_eq!(deploy.settlements.len(), 2);
        assert_ne!(deploy.allocations[0].role, deploy.allocations[1].role);
    }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the amounts are U256 token amounts
    // of the same literals.
    #[test]
    fn settlement_roles_must_match_and_fuel_cannot_pay_fees() {
        let payer = address(1);
        assert!(VaultSettlement::with_role(
            payer.clone(),
            VaultRole::ValidatorFuel,
            amount(2),
            U256::ONE,
        )
        .is_err());
        assert!(ApplyCostDeploy::new(
            [6; 32],
            vec![VaultAllocation::validator_fuel(payer.clone(), amount(3)).unwrap()],
            vec![VaultSettlement::new(payer, amount(3), U256::ZERO).unwrap()],
            address(2),
            Blake2b512Random::create_from_bytes(&[6]),
        )
        .is_err());
    }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the burn plus the fee, and the
    // coalesced burns, overflow 2^256-1 (they overflowed i64::MAX).
    #[test]
    fn settlement_coalescing_rejects_overflow() {
        let payer = address(1);
        assert!(VaultSettlement::new(payer.clone(), U256::MAX, U256::ONE).is_err());
        assert!(ApplyCostDeploy::new(
            [3; 32],
            vec![VaultAllocation::new(payer.clone(), U256::MAX).unwrap()],
            vec![
                VaultSettlement::new(payer.clone(), U256::MAX, U256::ZERO).unwrap(),
                VaultSettlement::new(payer.clone(), U256::ONE, U256::ZERO).unwrap(),
            ],
            payer,
            Blake2b512Random::create_from_bytes(&[2]),
        )
        .is_err());
    }

    proptest! {
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the seeds are u64 (they were
        // i64), and the amounts are their U256 token amounts.
        #[test]
        fn atomic_cost_request_is_permutation_invariant(
            first_max in 1u64..10_000,
            second_max in 1u64..10_000,
            first_burn_seed in 0u64..10_000,
            first_fee_seed in 0u64..10_000,
            second_burn_seed in 0u64..10_000,
            second_fee_seed in 0u64..10_000,
        ) {
            let first = address(1);
            let second = address(2);
            let first_burn = first_burn_seed % (first_max + 1);
            let first_fee = first_fee_seed % (first_max - first_burn + 1);
            let second_burn = second_burn_seed % (second_max + 1);
            let second_fee = second_fee_seed % (second_max - second_burn + 1);
            let left = ApplyCostDeploy::new(
                [7; 32],
                vec![
                    VaultAllocation::new(first.clone(), amount(first_max)).unwrap(),
                    VaultAllocation::new(second.clone(), amount(second_max)).unwrap(),
                ],
                vec![
                    VaultSettlement::new(first.clone(), amount(first_burn), amount(first_fee)).unwrap(),
                    VaultSettlement::new(second.clone(), amount(second_burn), amount(second_fee)).unwrap(),
                ],
                first.clone(),
                Blake2b512Random::create_from_bytes(&[7]),
            )
            .unwrap();
            let right = ApplyCostDeploy::new(
                [7; 32],
                vec![
                    VaultAllocation::new(second.clone(), amount(second_max)).unwrap(),
                    VaultAllocation::new(first, amount(first_max)).unwrap(),
                ],
                vec![
                    VaultSettlement::new(second, amount(second_burn), amount(second_fee)).unwrap(),
                    VaultSettlement::new(address(1), amount(first_burn), amount(first_fee)).unwrap(),
                ],
                address(1),
                Blake2b512Random::create_from_bytes(&[7]),
            )
            .unwrap();
            prop_assert_eq!(left.allocations, right.allocations);
            prop_assert_eq!(left.settlements, right.settlements);
        }

        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the seeds are u64 (they were
        // i64), and the amounts are their U256 token amounts.
        #[test]
        fn atomic_cost_request_rejects_realized_overdraw(
            maximum in 1u64..100_000,
            excess in 1u64..100_000,
        ) {
            let payer = address(1);
            let request = ApplyCostDeploy::new(
                [8; 32],
                vec![VaultAllocation::new(payer.clone(), amount(maximum)).unwrap()],
                vec![VaultSettlement::new(payer, amount(maximum + excess), U256::ZERO).unwrap()],
                address(2),
                Blake2b512Random::create_from_bytes(&[8]),
            );
            prop_assert!(request.is_err());
        }
    }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): a U256 burn is never negative, so
    // the case with the burn -1 became a burn of 2^256-1, which is accepted; the other amounts are
    // U256 token amounts of the same literals. The test was:
    // #[test]
    // fn protocol_burn_validates_address_and_amount() {
    //     assert!(
    //         ProtocolBurnDeploy::new(address(1), 0, Blake2b512Random::create_from_bytes(&[4]),)
    //             .is_ok()
    //     );
    //     assert!(
    //         ProtocolBurnDeploy::new(address(1), -1, Blake2b512Random::create_from_bytes(&[5]),)
    //             .is_err()
    //     );
    //     assert!(ProtocolBurnDeploy::new(
    //         "not-a-vault-address".to_string(),
    //         1,
    //         Blake2b512Random::create_from_bytes(&[6]),
    //     )
    //     .is_err());
    // }
    #[test]
    fn protocol_burn_validates_address_and_amount() {
        assert!(ProtocolBurnDeploy::new(
            address(1),
            U256::ZERO,
            Blake2b512Random::create_from_bytes(&[4]),
        )
        .is_ok());
        assert!(ProtocolBurnDeploy::new(
            address(1),
            U256::MAX,
            Blake2b512Random::create_from_bytes(&[5]),
        )
        .is_ok());
        assert!(ProtocolBurnDeploy::new(
            "not-a-vault-address".to_string(),
            U256::ONE,
            Blake2b512Random::create_from_bytes(&[6]),
        )
        .is_err());
    }

    // Added by the dev merge of 2026-11-18 (DR-138 item 22): every amount of a cost request, a mint
    // and a burn reaches Rholang as a BigInt term, never as a GInt (D14), including amounts above
    // 2^64 and 2^256-1 itself.
    #[test]
    fn vault_amounts_reach_rholang_as_bigint_terms() {
        let payer = address(1);
        let reserved = U256::from_u128(1 << 100);
        let burn = U256::from_u128(1 << 99);
        let mut deploy = ApplyCostDeploy::new(
            [10; 32],
            vec![VaultAllocation::new(payer.clone(), reserved).expect("a reservation of 2^100")],
            vec![VaultSettlement::new(payer, burn, U256::ONE).expect("a settlement of 2^99 plus 1")],
            address(2),
            Blake2b512Random::create_from_bytes(&[10]),
        )
        .expect("a settlement within its reservation");
        let env = deploy.env();
        let row = |key: &str| -> Vec<Par> {
            let rows = RhoList::unapply(&env[key]).expect("a list of rows");
            assert_eq!(rows.len(), 1);
            let Some(ExprInstance::ETupleBody(tuple)) = &rows[0].exprs[0].expr_instance else {
                panic!("a row is a tuple");
            };
            tuple.ps.clone()
        };
        let allocation = row("sys:casper:costAllocations");
        assert_eq!(
            RhoBigInt::unapply(&allocation[2]),
            Some(BigInt::from(reserved))
        );
        let settlement = row("sys:casper:costSettlements");
        assert_eq!(RhoBigInt::unapply(&settlement[2]), Some(BigInt::from(burn)));
        assert_eq!(RhoBigInt::unapply(&settlement[3]), Some(BigInt::from(1)));
        assert_eq!(RhoNumber::unapply(&settlement[3]), None);
        let mut mint = ProtocolMintDeploy::new(
            address(3),
            U256::MAX,
            Blake2b512Random::create_from_bytes(&[11]),
        )
        .expect("a mint of 2^256-1");
        assert_eq!(
            RhoBigInt::unapply(&mint.env()["sys:casper:mintAmount"]),
            Some(BigInt::from(U256::MAX))
        );
        let mut burned = ProtocolBurnDeploy::new(
            address(3),
            U256::MAX,
            Blake2b512Random::create_from_bytes(&[12]),
        )
        .expect("a burn of 2^256-1");
        assert_eq!(
            RhoBigInt::unapply(&burned.env()["sys:casper:burnAmount"]),
            Some(BigInt::from(U256::MAX))
        );
    }
}
