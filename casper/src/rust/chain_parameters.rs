//! The parameters fixed at genesis that consensus rules read, taken from the
//! chain rather than from local configuration: two nodes running different
//! values would judge the same block differently.

use std::num::NonZeroU32;

use num_bigint::BigInt;
use shared::rust::token_amount::TokenAmount;

use crate::rust::economics::bucket_view::LeakyBucketParams;
use crate::rust::economics::reward::{RewardParams, PPM};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChainParameters {
    /// Parts per million in `[-1_000_000, 1_000_000]`; the finalized-floor
    /// oracle decides on this, never on a float.
    pub fault_tolerance_threshold_ppm: i64,
    /// The parent-spread validity bound.
    pub max_parent_depth: i32,
    pub deploy_lifespan: i64,
    pub min_phlo_price: TokenAmount,
    pub epoch_length: i32,
    /// The largest phlo limit a user deploy may declare.
    pub max_phlo_limit: i64,
    pub quarantine_length: i32,
    pub leaky_bucket: LeakyBucketParams,
}

impl ChainParameters {
    /// The parameters `value` answers by name, each checked against the range
    /// a node can run with. Genesis checks what it writes with this, and a
    /// node what it reads back, so genesis cannot write a value the node
    /// refuses.
    ///
    /// * a fault-tolerance ppm outside `[-1e6, 1e6]` breaks the hypothesis of
    ///   `ft_decides_exact` — below it the oracle finalizes on any stake,
    ///   above it nothing ever finalizes — and the decision's `debug_assert!`
    ///   compiles out in release;
    /// * the parent-spread rule takes the depth as `i32`, and the narrowest
    ///   consumer of the lifespan, the expiry threshold, is `i32` too; a
    ///   window of zero inverts the expiry and repeat rules;
    /// * every window a node retains is measured from the parent depth, so
    ///   `i32::MAX`, which would leave parents unbounded, is refused;
    /// * epochs divide block numbers, so an epoch holds at least one block;
    /// * a phlo cap below one admits no deploy;
    /// * a quarantine shorter than [`WindowBasis::minimum_quarantine`] lets a
    ///   validator leave before evidence against it can be judged;
    /// * a zero leak never drains, a zero threshold never ejects, a zero
    ///   breadth exponent makes every reward zero, a zero recency reference
    ///   saturates the recency factor for every block, and a block that may
    ///   carry no vote can never discharge one.
    pub fn checked(value: impl Fn(&str) -> Result<BigInt, String>) -> Result<Self, String> {
        let in_range = |name: &str, low: i64, high: i64| -> Result<i64, String> {
            let found = value(name)?;
            i64::try_from(&found)
                .ok()
                .filter(|found| (low..=high).contains(found))
                .ok_or_else(|| format!("{name} out of range [{low}, {high}]: {found}"))
        };
        let i32_max = i64::from(i32::MAX);
        let ppm = PPM as i64;
        let fault_tolerance_threshold_ppm =
            in_range("faultToleranceThresholdPpm", -1_000_000, 1_000_000)?;
        let basis = WindowBasis {
            max_parent_depth: in_range("maxParentDepth", 1, i32_max - 1)? as i32,
            deploy_lifespan: in_range("deployLifespan", 1, i32_max)?,
            epoch_length: in_range("epochLength", 1, i32_max)? as i32,
        };
        Ok(Self {
            fault_tolerance_threshold_ppm,
            max_parent_depth: basis.max_parent_depth,
            deploy_lifespan: basis.deploy_lifespan,
            min_phlo_price: TokenAmount::new(value("minPhloPrice")?)
                .map_err(|error| format!("minPhloPrice {error}"))?,
            epoch_length: basis.epoch_length,
            max_phlo_limit: in_range("maxPhloLimit", 1, i64::MAX)?,
            quarantine_length: in_range("quarantineLength", basis.minimum_quarantine(), i32_max)?
                as i32,
            leaky_bucket: LeakyBucketParams {
                lambda_ppm: in_range("lambdaBasePpm", 1, ppm)? as u64,
                theta_eject_ppm: in_range("thetaEjectPpm", 1, ppm)? as u64,
                eject_observation_blocks: in_range("ejectObservationBlocks", 1, i64::MAX)? as u64,
                claim_deadline_blocks: basis.claim_deadline_blocks(),
                retention_window_blocks: basis.block_retention_window(),
                evidence_reach_blocks: basis.evidence_reach(),
                vote_list_bound: NonZeroU32::new(
                    in_range("voteListBound", 1, i64::from(u32::MAX))? as u32,
                )
                .expect("the vote list bound is checked to be at least one"),
                reward: RewardParams {
                    reward_rate_ppm: in_range("rewardRatePpm", 0, i64::MAX)? as u64,
                    p_breadth: in_range("breadthExponent", 1, i64::from(u32::MAX))? as u32,
                    y_ref_ppm: in_range("recencyReferencePpm", 1, i64::MAX)? as u64,
                    previous_reach: basis.previous_block_reach(),
                },
            },
        })
    }

    /// The threshold as a fraction, for display only.
    pub fn fault_tolerance_threshold(&self) -> f32 {
        (self.fault_tolerance_threshold_ppm as f64 / 1_000_000.0) as f32
    }
}

/// The values every window the chain derives rather than fixes is measured
/// from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowBasis {
    pub max_parent_depth: i32,
    pub deploy_lifespan: i64,
    pub epoch_length: i32,
}

impl WindowBasis {
    /// One epoch. A member owes its vote in its next block, and nothing bounds
    /// how many blocks pass before that block, so the parent depth cannot size
    /// this.
    pub fn claim_deadline_blocks(&self) -> i64 { i64::from(self.epoch_length) }

    pub fn ejection_grace_blocks(&self) -> i64 { 2 * i64::from(self.epoch_length) }

    /// How many blocks below a block a node must hold to judge it: a parent
    /// may sit `max_parent_depth` below, and from there the expiry scan reads
    /// back the deploy lifespan, vote checks read back to a claim's opening,
    /// and slash checks read back to evidence from the current epoch.
    pub fn block_retention_window(&self) -> i64 {
        let look_back = self
            .deploy_lifespan
            .max(self.claim_deadline_blocks())
            .max(i64::from(self.epoch_length));
        i64::from(self.max_parent_depth) + look_back
    }

    /// How far below a block its sender's previous block counts for its
    /// reward: a parent depth and one further, which every node judging the
    /// block holds.
    pub fn previous_block_reach(&self) -> i64 { i64::from(self.max_parent_depth) + 1 }

    /// How far below a judging block's floor a nay's evidence counts the
    /// claimant's blocks. A node that can judge a block holds its floor, so
    /// its anchor is at most a parent depth above that floor, and it holds
    /// the retention window below the anchor; each block counted also needs
    /// its parents and its sender's previous block, a parent depth and one
    /// further down.
    pub fn evidence_reach(&self) -> i64 {
        self.block_retention_window() - 2 * i64::from(self.max_parent_depth) - 1
    }

    /// A validator that votes and then unbonds must stay slashable through
    /// the grace of any ejection it voted on and for as long as evidence
    /// against it can still be checked, with an epoch of margin.
    pub fn minimum_quarantine(&self) -> i64 {
        self.ejection_grace_blocks() + self.block_retention_window() + i64::from(self.epoch_length)
    }
}

#[cfg(any(test, feature = "test-utils"))]
impl ChainParameters {
    /// Every parameter at zero, the vote list bound at one and the phlo cap
    /// unlimited, for fixtures that hold no chain state and set only the
    /// parameters they exercise. No chain carries these: `checked` refuses
    /// them.
    pub fn unset() -> Self {
        Self {
            fault_tolerance_threshold_ppm: 0,
            max_parent_depth: 0,
            deploy_lifespan: 0,
            min_phlo_price: TokenAmount::zero(),
            epoch_length: 0,
            max_phlo_limit: i64::MAX,
            quarantine_length: 0,
            leaky_bucket: LeakyBucketParams {
                lambda_ppm: 0,
                theta_eject_ppm: 0,
                eject_observation_blocks: 0,
                claim_deadline_blocks: 0,
                retention_window_blocks: 0,
                evidence_reach_blocks: 0,
                vote_list_bound: NonZeroU32::MIN,
                reward: RewardParams {
                    reward_rate_ppm: 0,
                    p_breadth: 0,
                    y_ref_ppm: 0,
                    previous_reach: 0,
                },
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answering(names: &'static [(&'static str, i64)]) -> impl Fn(&str) -> Result<BigInt, String> {
        move |name| {
            names
                .iter()
                .find(|(known, _)| *known == name)
                .map(|(_, value)| BigInt::from(*value))
                .ok_or_else(|| format!("no {name}"))
        }
    }

    const VALID: &[(&str, i64)] = &[
        ("faultToleranceThresholdPpm", 670_000),
        ("maxParentDepth", 15),
        ("deployLifespan", 50),
        ("minPhloPrice", 1),
        ("epochLength", 10_000),
        ("maxPhloLimit", 20_000_000),
        ("quarantineLength", 50_000),
        ("lambdaBasePpm", 140),
        ("thetaEjectPpm", 900_000),
        ("ejectObservationBlocks", 60),
        ("breadthExponent", 2),
        ("recencyReferencePpm", 1_000_000),
        ("voteListBound", 32),
        ("rewardRatePpm", 630),
    ];

    fn basis(max_parent_depth: i32, deploy_lifespan: i64, epoch_length: i32) -> WindowBasis {
        WindowBasis {
            max_parent_depth,
            deploy_lifespan,
            epoch_length,
        }
    }

    #[test]
    fn every_parameter_is_read_by_name() {
        let read = ChainParameters::checked(answering(VALID)).expect("valid");
        assert_eq!(read, ChainParameters {
            fault_tolerance_threshold_ppm: 670_000,
            max_parent_depth: 15,
            deploy_lifespan: 50,
            min_phlo_price: 1.into(),
            epoch_length: 10_000,
            max_phlo_limit: 20_000_000,
            quarantine_length: 50_000,
            leaky_bucket: LeakyBucketParams {
                lambda_ppm: 140,
                theta_eject_ppm: 900_000,
                eject_observation_blocks: 60,
                claim_deadline_blocks: 10_000,
                retention_window_blocks: 10_015,
                evidence_reach_blocks: 10_015 - 2 * 15 - 1,
                vote_list_bound: NonZeroU32::new(32).expect("positive"),
                reward: RewardParams {
                    reward_rate_ppm: 630,
                    p_breadth: 2,
                    y_ref_ppm: 1_000_000,
                    previous_reach: 16,
                },
            },
        });
    }

    /// Each range the node runs with refuses the value just outside it, and
    /// names the parameter.
    #[test]
    fn a_value_out_of_range_is_refused_by_name() {
        let u32_max = i64::from(u32::MAX);
        for (name, outside) in [
            ("faultToleranceThresholdPpm", 1_000_001),
            ("faultToleranceThresholdPpm", -1_000_001),
            ("maxParentDepth", 0),
            ("maxParentDepth", i64::from(i32::MAX)),
            ("deployLifespan", 0),
            ("epochLength", 0),
            ("maxPhloLimit", 0),
            ("quarantineLength", i64::from(i32::MAX) + 1),
            ("quarantineLength", 40_014),
            ("minPhloPrice", -1),
            ("lambdaBasePpm", 0),
            ("lambdaBasePpm", 1_000_001),
            ("thetaEjectPpm", 0),
            ("thetaEjectPpm", 1_000_001),
            ("ejectObservationBlocks", 0),
            ("breadthExponent", 0),
            ("breadthExponent", u32_max + 1),
            ("recencyReferencePpm", 0),
            ("voteListBound", 0),
            ("voteListBound", u32_max + 1),
            ("rewardRatePpm", -1),
        ] {
            let error = ChainParameters::checked(|asked| {
                if asked == name {
                    Ok(BigInt::from(outside))
                } else {
                    answering(VALID)(asked)
                }
            })
            .expect_err(name);
            assert!(error.starts_with(name), "{name}: {error}");
        }
    }

    /// The parent reach and the look-back compose: the deepest block this node
    /// may be asked to judge sits a parent depth down, and its checks read
    /// further back from there. Whichever look-back is longest governs.
    #[test]
    fn the_window_adds_the_parent_depth_to_the_longest_look_back() {
        assert_eq!(basis(15, 50, 10_000).block_retention_window(), 10_015);
        assert_eq!(basis(15, 500, 100).block_retention_window(), 515);
        assert_eq!(basis(15, 50, 700).block_retention_window(), 715);
        assert_eq!(
            basis(25, 300, 10_000).evidence_reach(),
            9_974,
            "the window less a parent depth for the judge and one for what it reads"
        );
    }

    /// Grace, then the retention window, then an epoch of margin; the shortest
    /// quarantine is accepted.
    #[test]
    fn the_minimum_quarantine_is_grace_window_and_an_epoch() {
        let shipped = basis(15, 50, 10_000);
        assert_eq!(shipped.claim_deadline_blocks(), 10_000);
        assert_eq!(shipped.ejection_grace_blocks(), 20_000);
        assert_eq!(shipped.minimum_quarantine(), 20_000 + 10_015 + 10_000);
        let read = ChainParameters::checked(|asked| match asked {
            "quarantineLength" => Ok(BigInt::from(40_015)),
            _ => answering(VALID)(asked),
        })
        .expect("the minimum itself is enough");
        assert_eq!(read.quarantine_length, 40_015);
    }
}
