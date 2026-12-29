use serde::{Deserialize, Serialize};

use super::validity::Limits;

pub const DEFAULT_BLOCK_RECORDS: usize = 64;
pub const MIN_BLOCK_RECORDS: usize = 3;
pub const DEFAULT_BLOCK_RECORD_BYTES: usize = 8 * 1024 * 1024;
pub const DEFAULT_MAX_ENVELOPES: usize = 256;
pub const DEFAULT_LOG_MILLIBYTES_PER_PHLO: u64 = 1_250;
pub const DEFAULT_ENTRY_OVERHEAD_BYTES: u64 = 4_096;
pub const DEFAULT_BLOCK_OVERHEAD_BYTES: u64 = 32_768;
pub const DEFAULT_DEMAND_CAP: i64 = ((DEFAULT_BLOCK_RECORD_BYTES as u64
    - DEFAULT_MAX_ENVELOPES as u64 * DEFAULT_ENTRY_OVERHEAD_BYTES
    - DEFAULT_BLOCK_OVERHEAD_BYTES)
    * 1_000
    / DEFAULT_LOG_MILLIBYTES_PER_PHLO) as i64;
pub const PROTOCOL_V1: i64 = 1;
pub const PROTOCOL_V7: i64 = 7;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivationApproval {
    Pending,
    Testing,
    Approved {
        date: &'static str,
        record: &'static str,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProtocolActivation {
    pub version: i64,
    pub mode: &'static str,
    pub approval: ActivationApproval,
}

pub const PROTOCOL_V7_ACTIVATION: ProtocolActivation = ProtocolActivation {
    version: PROTOCOL_V7,
    mode: "fresh genesis after FIP approval",
    approval: ActivationApproval::Testing,
};

pub const fn activation_pending(version: i64) -> bool {
    version == PROTOCOL_V7_ACTIVATION.version
        && matches!(PROTOCOL_V7_ACTIVATION.approval, ActivationApproval::Pending)
}

pub const fn default_genesis_protocol() -> i64 {
    if activation_pending(PROTOCOL_V7) {
        PROTOCOL_V1
    } else {
        PROTOCOL_V7
    }
}

pub fn check_genesis_activation(
    activation: &ProtocolActivation,
    protocol_version: i64,
    allow_pending_protocol: bool,
) -> Result<Option<String>, String> {
    if protocol_version != activation.version {
        return Ok(None);
    }
    match activation.approval {
        ActivationApproval::Approved { .. } => Ok(None),
        ActivationApproval::Testing => Ok(Some(format!(
            "protocol {protocol_version} awaits FIP approval: this build exercises it, so \
            the genesis is for test shards only"
        ))),
        ActivationApproval::Pending if allow_pending_protocol => Ok(Some(format!(
            "protocol {protocol_version} awaits FIP approval: this genesis is for test \
            shards only"
        ))),
        ActivationApproval::Pending => Err(format!(
            "protocol {protocol_version} awaits FIP approval: a genesis of this protocol \
            needs casper.genesis-block-data.allow-pending-protocol = true"
        )),
    }
}

pub fn check_protocol_version(version: i64) -> Result<(), String> {
    match version {
        PROTOCOL_V1 | PROTOCOL_V7 => Ok(()),
        6 => Err(format!(
            "protocol 6 is not supported: protocol {PROTOCOL_V7} replaces it, and a shard \
            moves to protocol {PROTOCOL_V7} only with a fresh genesis"
        )),
        other => Err(format!(
            "protocol {other} is not supported: the supported protocols are {PROTOCOL_V1} \
            and {PROTOCOL_V7}"
        )),
    }
}
const ENCODING_VERSION: u8 = 2;
const ENCODED_LEN: usize = 57;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", default)]
pub struct ShardResourcePolicy {
    pub block_records: usize,
    pub block_record_bytes: usize,
    pub max_envelopes: usize,
    pub demand_cap: i64,
    pub log_millibytes_per_phlo: u64,
    pub entry_overhead_bytes: u64,
    pub block_overhead_bytes: u64,
}

impl Default for ShardResourcePolicy {
    fn default() -> Self {
        ShardResourcePolicy {
            block_records: DEFAULT_BLOCK_RECORDS,
            block_record_bytes: DEFAULT_BLOCK_RECORD_BYTES,
            max_envelopes: DEFAULT_MAX_ENVELOPES,
            demand_cap: DEFAULT_DEMAND_CAP,
            log_millibytes_per_phlo: DEFAULT_LOG_MILLIBYTES_PER_PHLO,
            entry_overhead_bytes: DEFAULT_ENTRY_OVERHEAD_BYTES,
            block_overhead_bytes: DEFAULT_BLOCK_OVERHEAD_BYTES,
        }
    }
}

impl ShardResourcePolicy {
    pub fn check(&self) -> Result<(), String> {
        if self.block_records < MIN_BLOCK_RECORDS {
            return Err(format!(
                "block-records {} is less than {MIN_BLOCK_RECORDS}: the owner and one backup cite each record, so a smaller block cannot keep the record backlog bounded",
                self.block_records
            ));
        }
        if self.block_record_bytes == 0 {
            return Err("block-record-bytes must be positive".to_string());
        }
        if self.max_envelopes == 0 {
            return Err("max-envelopes must be positive".to_string());
        }
        if self.demand_cap <= 0 {
            return Err("demand-cap must be positive".to_string());
        }
        if self.log_millibytes_per_phlo == 0 {
            return Err("log-millibytes-per-phlo must be positive".to_string());
        }
        let bound = self.record_bound(self.demand_cap as u64, self.max_envelopes as u64);
        if bound.is_none_or(|b| b > self.block_record_bytes as u128) {
            return Err(format!(
                "demand-cap {} does not fit the record bytes: {} x {} millibytes per phlo plus {} envelopes x {} bytes plus {} bytes exceeds block-record-bytes {}",
                self.demand_cap,
                self.demand_cap,
                self.log_millibytes_per_phlo,
                self.max_envelopes,
                self.entry_overhead_bytes,
                self.block_overhead_bytes,
                self.block_record_bytes
            ));
        }
        Ok(())
    }

    pub fn record_bound(&self, demand: u64, envelopes: u64) -> Option<u128> {
        let log = (demand as u128).checked_mul(self.log_millibytes_per_phlo as u128)?;
        let log = log.div_ceil(1_000);
        log.checked_add((envelopes as u128).checked_mul(self.entry_overhead_bytes as u128)?)?
            .checked_add(self.block_overhead_bytes as u128)
    }

    pub fn largest_demand_cap(&self) -> i64 {
        let fixed = self.max_envelopes as u128 * self.entry_overhead_bytes as u128
            + self.block_overhead_bytes as u128;
        let room = (self.block_record_bytes as u128).saturating_sub(fixed);
        (room * 1_000 / self.log_millibytes_per_phlo.max(1) as u128).min(i64::MAX as u128) as i64
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(ENCODED_LEN);
        out.push(ENCODING_VERSION);
        out.extend_from_slice(&(self.block_records as u64).to_be_bytes());
        out.extend_from_slice(&(self.block_record_bytes as u64).to_be_bytes());
        out.extend_from_slice(&(self.max_envelopes as u64).to_be_bytes());
        out.extend_from_slice(&self.demand_cap.to_be_bytes());
        out.extend_from_slice(&self.log_millibytes_per_phlo.to_be_bytes());
        out.extend_from_slice(&self.entry_overhead_bytes.to_be_bytes());
        out.extend_from_slice(&self.block_overhead_bytes.to_be_bytes());
        out
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() != ENCODED_LEN {
            return Err(format!(
                "a resource policy is {ENCODED_LEN} bytes, not {}",
                bytes.len()
            ));
        }
        if bytes[0] != ENCODING_VERSION {
            return Err(format!("unknown resource policy encoding {}", bytes[0]));
        }
        let word = |i: usize| {
            let mut w = [0u8; 8];
            w.copy_from_slice(&bytes[1 + 8 * i..9 + 8 * i]);
            w
        };
        let size = |i: usize| {
            usize::try_from(u64::from_be_bytes(word(i)))
                .map_err(|_| "a resource policy cap does not fit this platform".to_string())
        };
        let policy = ShardResourcePolicy {
            block_records: size(0)?,
            block_record_bytes: size(1)?,
            max_envelopes: size(2)?,
            demand_cap: i64::from_be_bytes(word(3)),
            log_millibytes_per_phlo: u64::from_be_bytes(word(4)),
            entry_overhead_bytes: u64::from_be_bytes(word(5)),
            block_overhead_bytes: u64::from_be_bytes(word(6)),
        };
        policy.check()?;
        Ok(policy)
    }

    pub fn limits(&self) -> Limits {
        Limits {
            demand_cap: self.demand_cap,
            max_envelopes: self.max_envelopes,
            max_records: self.block_records,
            max_record_bytes: self.block_record_bytes,
            ordered_only: true,
            min_phlo_price: 0.into(),
        }
    }

    pub fn effective_max_phlo_limit(&self, max_phlo_limit: i64) -> i64 {
        max_phlo_limit.min(self.demand_cap)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_policy_sets_the_structural_limits() {
        let policy = ShardResourcePolicy {
            block_records: 7,
            block_record_bytes: 1024,
            max_envelopes: 9,
            demand_cap: 11,
            ..ShardResourcePolicy::default()
        };
        let limits = policy.limits();
        assert_eq!(limits.max_records, 7);
        assert_eq!(limits.max_envelopes, 9);
        assert_eq!(limits.demand_cap, 11);
        assert_eq!(limits.max_record_bytes, 1024);
        assert_eq!(Limits::default().max_records, DEFAULT_BLOCK_RECORDS);
    }

    #[test]
    fn the_ca_build_exercises_protocol_7_as_the_default() {
        assert_eq!(PROTOCOL_V7_ACTIVATION.version, PROTOCOL_V7);
        assert_eq!(PROTOCOL_V7_ACTIVATION.approval, ActivationApproval::Testing);
        assert!(!activation_pending(PROTOCOL_V7));
        assert_eq!(default_genesis_protocol(), PROTOCOL_V7);
        assert_eq!(crate::rust::casper::CASPER_PROTOCOL_VERSION, PROTOCOL_V7);
    }

    #[test]
    fn each_activation_state_decides_a_protocol_7_genesis() {
        let row = |approval| ProtocolActivation {
            version: PROTOCOL_V7,
            mode: "fresh genesis after FIP approval",
            approval,
        };
        let pending = row(ActivationApproval::Pending);
        let err = check_genesis_activation(&pending, PROTOCOL_V7, false).unwrap_err();
        assert!(err.contains("allow-pending-protocol"), "{err}");
        let warning = check_genesis_activation(&pending, PROTOCOL_V7, true).unwrap();
        assert!(warning.unwrap().contains("awaits FIP approval"));

        let testing = row(ActivationApproval::Testing);
        for allow in [false, true] {
            let warning = check_genesis_activation(&testing, PROTOCOL_V7, allow).unwrap();
            assert!(warning.unwrap().contains("test shards only"));
        }

        let approved = row(ActivationApproval::Approved {
            date: "2027-01-01",
            record: "FIP record",
        });
        assert_eq!(
            check_genesis_activation(&approved, PROTOCOL_V7, false),
            Ok(None)
        );

        for state in [pending, testing, approved] {
            assert_eq!(
                check_genesis_activation(&state, PROTOCOL_V1, false),
                Ok(None)
            );
        }
    }

    #[test]
    fn only_protocols_1_and_7_are_supported() {
        assert_eq!(check_protocol_version(PROTOCOL_V1), Ok(()));
        assert_eq!(check_protocol_version(PROTOCOL_V7), Ok(()));
        let six = check_protocol_version(6).unwrap_err();
        assert!(six.contains("fresh genesis"), "{six}");
        for other in [0, 2, 5, 8, -1] {
            let err = check_protocol_version(other).unwrap_err();
            assert!(
                err.contains(&format!("protocol {other} is not supported")),
                "{err}"
            );
        }
    }

    #[test]
    fn the_effective_phlo_cap_is_the_smaller_of_the_shard_cap_and_the_demand_cap() {
        let policy = ShardResourcePolicy::default();
        assert_eq!(
            policy.effective_max_phlo_limit(20_000_000),
            DEFAULT_DEMAND_CAP
        );
        assert_eq!(
            policy.effective_max_phlo_limit(DEFAULT_DEMAND_CAP),
            DEFAULT_DEMAND_CAP
        );
        assert_eq!(policy.effective_max_phlo_limit(500_000), 500_000);
    }

    #[test]
    fn missing_fields_take_their_defaults() {
        let policy: ShardResourcePolicy = serde_json::from_str(r#"{"block-records": 8}"#).unwrap();
        assert_eq!(policy.block_records, 8);
        assert_eq!(policy.block_record_bytes, DEFAULT_BLOCK_RECORD_BYTES);
        assert!(policy.check().is_ok());
    }

    #[test]
    fn the_encoding_round_trips() {
        let policy = ShardResourcePolicy {
            block_records: 7,
            block_record_bytes: 1 << 40,
            max_envelopes: 9,
            demand_cap: 1_000_000,
            log_millibytes_per_phlo: 1_100,
            entry_overhead_bytes: 2_048,
            block_overhead_bytes: 1_024,
        };
        let bytes = policy.encode();
        assert_eq!(bytes.len(), ENCODED_LEN);
        assert_eq!(ShardResourcePolicy::decode(&bytes), Ok(policy));
    }

    #[test]
    fn malformed_encodings_are_refused() {
        let bytes = ShardResourcePolicy::default().encode();
        assert!(ShardResourcePolicy::decode(&bytes[..ENCODED_LEN - 1]).is_err());
        let mut wrong_version = bytes.clone();
        wrong_version[0] = 1;
        assert!(ShardResourcePolicy::decode(&wrong_version).is_err());
        let zero = ShardResourcePolicy {
            block_records: 0,
            ..ShardResourcePolicy::default()
        };
        assert!(ShardResourcePolicy::decode(&zero.encode()).is_err());
    }

    #[test]
    fn the_demand_cap_fits_the_record_bytes() {
        let policy = ShardResourcePolicy::default();
        assert!(policy.check().is_ok());
        assert_eq!(policy.demand_cap, policy.largest_demand_cap());
        let bound = policy
            .record_bound(policy.demand_cap as u64, policy.max_envelopes as u64)
            .unwrap();
        assert!(bound <= policy.block_record_bytes as u128);
        let over = ShardResourcePolicy {
            demand_cap: policy.largest_demand_cap() + 1,
            ..policy
        };
        assert!(over
            .check()
            .unwrap_err()
            .contains("does not fit the record bytes"));
        let small = ShardResourcePolicy {
            block_record_bytes: 1 << 20,
            max_envelopes: 32,
            ..policy
        };
        assert_eq!(
            small.largest_demand_cap(),
            ((1 << 20) - 32 * 4_096 - 32_768) * 1_000 / 1_250
        );
        assert!(ShardResourcePolicy {
            log_millibytes_per_phlo: 0,
            ..policy
        }
        .check()
        .is_err());
    }

    #[test]
    fn a_policy_with_fewer_block_records_than_the_minimum_is_refused() {
        for block_records in 0..MIN_BLOCK_RECORDS {
            let policy = ShardResourcePolicy {
                block_records,
                ..ShardResourcePolicy::default()
            };
            let err = policy.check().unwrap_err();
            assert!(err.contains("block-records"), "{err}");
            assert!(ShardResourcePolicy::decode(&policy.encode()).is_err());
        }
        let policy = ShardResourcePolicy {
            block_records: MIN_BLOCK_RECORDS,
            ..ShardResourcePolicy::default()
        };
        assert_eq!(ShardResourcePolicy::decode(&policy.encode()), Ok(policy));
    }

    #[test]
    fn zero_caps_are_refused() {
        let policy = ShardResourcePolicy {
            block_records: 0,
            ..ShardResourcePolicy::default()
        };
        assert!(policy.check().is_err());
        let policy = ShardResourcePolicy {
            demand_cap: 0,
            ..ShardResourcePolicy::default()
        };
        assert!(policy.check().is_err());
    }
}
