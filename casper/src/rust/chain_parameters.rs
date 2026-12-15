//! The parameters fixed at genesis that consensus rules read, taken from the
//! chain rather than from local configuration: two nodes running different
//! values would judge the same block differently.

use num_bigint::BigInt;
use shared::rust::token_amount::TokenAmount;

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
    /// * a phlo cap below one admits no deploy.
    pub fn checked(value: impl Fn(&str) -> Result<BigInt, String>) -> Result<Self, String> {
        let in_range = |name: &str, low: i64, high: i64| -> Result<i64, String> {
            let found = value(name)?;
            i64::try_from(&found)
                .ok()
                .filter(|found| (low..=high).contains(found))
                .ok_or_else(|| format!("{name} out of range [{low}, {high}]: {found}"))
        };
        let i32_max = i64::from(i32::MAX);
        Ok(Self {
            fault_tolerance_threshold_ppm: in_range(
                "faultToleranceThresholdPpm",
                -1_000_000,
                1_000_000,
            )?,
            max_parent_depth: in_range("maxParentDepth", 1, i32_max - 1)? as i32,
            deploy_lifespan: in_range("deployLifespan", 1, i32_max)?,
            min_phlo_price: TokenAmount::new(value("minPhloPrice")?)
                .map_err(|error| format!("minPhloPrice {error}"))?,
            epoch_length: in_range("epochLength", 1, i32_max)? as i32,
            max_phlo_limit: in_range("maxPhloLimit", 1, i64::MAX)?,
            quarantine_length: in_range("quarantineLength", i64::from(i32::MIN), i32_max)? as i32,
        })
    }

    /// The threshold as a fraction, for display only.
    pub fn fault_tolerance_threshold(&self) -> f32 {
        (self.fault_tolerance_threshold_ppm as f64 / 1_000_000.0) as f32
    }
}

#[cfg(any(test, feature = "test-utils"))]
impl ChainParameters {
    /// Every parameter at zero and the phlo cap unlimited, for fixtures that
    /// hold no chain state and set only the parameters they exercise. No
    /// chain carries these: `checked` refuses them.
    pub fn unset() -> Self {
        Self {
            fault_tolerance_threshold_ppm: 0,
            max_parent_depth: 0,
            deploy_lifespan: 0,
            min_phlo_price: TokenAmount::zero(),
            epoch_length: 0,
            max_phlo_limit: i64::MAX,
            quarantine_length: 0,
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
    ];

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
        });
    }

    /// Each range the node runs with refuses the value just outside it, and
    /// names the parameter.
    #[test]
    fn a_value_out_of_range_is_refused_by_name() {
        for (name, outside) in [
            ("faultToleranceThresholdPpm", 1_000_001),
            ("faultToleranceThresholdPpm", -1_000_001),
            ("maxParentDepth", 0),
            ("maxParentDepth", i64::from(i32::MAX)),
            ("deployLifespan", 0),
            ("epochLength", 0),
            ("maxPhloLimit", 0),
            ("quarantineLength", i64::from(i32::MAX) + 1),
            ("minPhloPrice", -1),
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
}
