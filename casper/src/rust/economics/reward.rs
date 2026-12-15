/// One million: rates and fractions are integer parts per million, since a
/// reward is recomputed on other nodes from the same public inputs and the
/// results are compared, so they must agree bit for bit.
pub const PPM: u64 = 1_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RewardParams {
    /// The reward rate, in ppm of the proposer's stake per block: a block
    /// credits this for every committee member, since each member proposes
    /// about one block in that many.
    pub reward_rate_ppm: u64,
    /// Exponent of the breadth factor.
    pub p_breadth: u32,
    pub y_ref_ppm: u64,
    /// How far below a block its sender's previous block may sit and still
    /// count as previous: one past the parent depth, which every node judging
    /// the block holds.
    pub previous_reach: i64,
}
