use std::num::NonZeroU32;

use super::reward::RewardParams;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LeakyBucketParams {
    /// Fraction of capacity a bucket loses per observed block.
    pub lambda_ppm: u64,
    /// Level below which a validator is a candidate for ejection, as a
    /// fraction of capacity.
    pub theta_eject_ppm: u64,
    /// How many observed blocks a level must stay below the threshold before
    /// the validator is ejectable.
    pub eject_observation_blocks: u64,
    /// Blocks an ejection claim stays open before the contract lets another be
    /// opened against the same target.
    pub claim_deadline_blocks: i64,
    /// How far below the finalized floor a block can still be judged.
    pub retention_window_blocks: i64,
    /// Most votes one block may carry.
    pub vote_list_bound: NonZeroU32,
    pub reward: RewardParams,
}
