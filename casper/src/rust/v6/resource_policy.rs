use crypto::rust::suite::active::{set_active_digest, DEFAULT_DIGEST};
use crypto::rust::suite::ids::{BackendId, SuiteId};
use crypto::rust::suite::registry;
use serde::{Deserialize, Serialize};

use super::validity::Limits;

pub fn configured_policy(
    protocol_version: i64,
    suite_name: Option<&str>,
) -> Result<Option<ShardResourcePolicy>, String> {
    let suite = configured_suite(protocol_version, suite_name)?;
    Ok(
        uses_resource_policy(protocol_version).then(|| ShardResourcePolicy {
            suite,
            ..Default::default()
        }),
    )
}

pub const DEFAULT_BLOCK_RECORDS: usize = 64;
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
pub const PROTOCOL_V6: i64 = 6;
pub const PROTOCOL_V8: i64 = 8;
const ENCODING_VERSION: u8 = 2;
const ENCODED_LEN: usize = 57;
const SUITE_ENCODING_VERSION: u8 = 3;
const MAX_SUITE_NAME_LEN: usize = 64;

pub fn is_suite_aware(protocol_version: i64) -> bool { protocol_version == PROTOCOL_V8 }

pub fn uses_resource_policy(protocol_version: i64) -> bool {
    protocol_version == PROTOCOL_V6 || is_suite_aware(protocol_version)
}

pub fn configured_suite(
    protocol_version: i64,
    name: Option<&str>,
) -> Result<Option<SuiteId>, String> {
    match (is_suite_aware(protocol_version), name) {
        (true, None) => Err(format!("protocol-version {protocol_version} needs a suite")),
        (false, Some(name)) => Err(format!(
            "suite {name} needs protocol-version {PROTOCOL_V8}, not {protocol_version}"
        )),
        (false, None) => Ok(None),
        (true, Some(name)) => SuiteId::from_name(name).map(Some).ok_or_else(|| {
            format!(
                "unknown suite {name}; expected one of: {}",
                registry::suites()
                    .iter()
                    .map(|suite| suite.id.name())
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        }),
    }
}

pub fn activate_suite(suite: Option<SuiteId>, backend: BackendId) -> Result<(), String> {
    let digest = suite.map_or(DEFAULT_DIGEST, |id| registry::suite(id).digest);
    set_active_digest(digest, backend).map_err(|error| match suite {
        Some(id) => format!("suite {} cannot start in this process: {error}", id.name()),
        None => format!("a shard without a suite cannot start in this process: {error}"),
    })
}

mod suite_name {
    use crypto::rust::suite::ids::SuiteId;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(suite: &Option<SuiteId>, s: S) -> Result<S::Ok, S::Error> {
        match suite {
            Some(id) => s.serialize_some(id.name()),
            None => s.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<SuiteId>, D::Error> {
        match Option::<String>::deserialize(d)? {
            None => Ok(None),
            Some(name) => SuiteId::from_name(&name)
                .map(Some)
                .ok_or_else(|| serde::de::Error::custom(format!("unknown suite {name}"))),
        }
    }
}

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
    #[serde(with = "suite_name")]
    pub suite: Option<SuiteId>,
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
            suite: None,
        }
    }
}

impl ShardResourcePolicy {
    pub fn check(&self) -> Result<(), String> {
        if self.block_records == 0 {
            return Err("block-records must be positive".to_string());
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
        let mut out = Vec::with_capacity(ENCODED_LEN + 1 + MAX_SUITE_NAME_LEN);
        out.push(if self.suite.is_some() {
            SUITE_ENCODING_VERSION
        } else {
            ENCODING_VERSION
        });
        out.extend_from_slice(&(self.block_records as u64).to_be_bytes());
        out.extend_from_slice(&(self.block_record_bytes as u64).to_be_bytes());
        out.extend_from_slice(&(self.max_envelopes as u64).to_be_bytes());
        out.extend_from_slice(&self.demand_cap.to_be_bytes());
        out.extend_from_slice(&self.log_millibytes_per_phlo.to_be_bytes());
        out.extend_from_slice(&self.entry_overhead_bytes.to_be_bytes());
        out.extend_from_slice(&self.block_overhead_bytes.to_be_bytes());
        if let Some(suite) = self.suite {
            let name = suite.name().as_bytes();
            out.push(name.len() as u8);
            out.extend_from_slice(name);
        }
        out
    }

    fn decode_suite_name(bytes: &[u8]) -> Result<SuiteId, String> {
        let malformed = || "a resource policy has a malformed suite name".to_string();
        let (name_len, name) = bytes.split_first().ok_or_else(malformed)?;
        let name_len = *name_len as usize;
        if name_len == 0 || name_len > MAX_SUITE_NAME_LEN || name.len() != name_len {
            return Err(malformed());
        }
        let name = std::str::from_utf8(name).map_err(|_| malformed())?;
        SuiteId::from_name(name).ok_or_else(|| format!("unknown suite {name}"))
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        let suite = if bytes.len() > ENCODED_LEN && bytes[0] == SUITE_ENCODING_VERSION {
            Some(Self::decode_suite_name(&bytes[ENCODED_LEN..])?)
        } else {
            if bytes.len() != ENCODED_LEN {
                return Err(format!(
                    "a resource policy is {ENCODED_LEN} bytes, not {}",
                    bytes.len()
                ));
            }
            if bytes[0] != ENCODING_VERSION {
                return Err(format!("unknown resource policy encoding {}", bytes[0]));
            }
            None
        };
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
            suite,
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
            suite: None,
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
    fn a_policy_without_a_suite_keeps_its_57_bytes() {
        let bytes = ShardResourcePolicy::default().encode();
        assert_eq!(bytes.len(), ENCODED_LEN);
        assert_eq!(bytes[0], ENCODING_VERSION);
        assert_eq!(
            hex::encode(&bytes),
            "02\
             0000000000000040\
             0000000000800000\
             0000000000000100\
             0000000000593333\
             00000000000004e2\
             0000000000001000\
             0000000000008000"
        );
        assert_eq!(ShardResourcePolicy::decode(&bytes).unwrap().suite, None);
    }

    #[test]
    fn a_policy_with_a_suite_round_trips_for_every_suite() {
        for suite in [
            SuiteId::Classical1,
            SuiteId::Pq1,
            SuiteId::Cnsa2V1,
            SuiteId::Hybrid1,
        ] {
            let policy = ShardResourcePolicy {
                suite: Some(suite),
                ..ShardResourcePolicy::default()
            };
            let bytes = policy.encode();
            let plain = ShardResourcePolicy::default().encode();
            assert_eq!(bytes[0], SUITE_ENCODING_VERSION);
            assert_eq!(&bytes[1..ENCODED_LEN], &plain[1..]);
            assert_eq!(bytes[ENCODED_LEN] as usize, suite.name().len());
            assert_eq!(&bytes[ENCODED_LEN + 1..], suite.name().as_bytes());
            assert_eq!(ShardResourcePolicy::decode(&bytes), Ok(policy));
        }
    }

    #[test]
    fn a_malformed_suite_name_is_refused() {
        let policy = ShardResourcePolicy {
            suite: Some(SuiteId::Pq1),
            ..ShardResourcePolicy::default()
        };
        let bytes = policy.encode();

        let mut unknown = bytes.clone();
        let last = unknown.len() - 1;
        unknown[last] = b'9';
        assert_eq!(
            ShardResourcePolicy::decode(&unknown),
            Err("unknown suite pq-9".to_string())
        );

        let mut short = bytes.clone();
        short.pop();
        assert!(ShardResourcePolicy::decode(&short).is_err());

        let mut long = bytes.clone();
        long.push(b'x');
        assert!(ShardResourcePolicy::decode(&long).is_err());

        let mut empty = bytes[..ENCODED_LEN].to_vec();
        empty.push(0);
        assert!(ShardResourcePolicy::decode(&empty).is_err());

        let mut old_version_with_a_suite = bytes.clone();
        old_version_with_a_suite[0] = ENCODING_VERSION;
        assert!(ShardResourcePolicy::decode(&old_version_with_a_suite).is_err());

        let new_version_without_a_suite = {
            let mut plain = ShardResourcePolicy::default().encode();
            plain[0] = SUITE_ENCODING_VERSION;
            plain
        };
        assert!(ShardResourcePolicy::decode(&new_version_without_a_suite).is_err());
    }

    #[test]
    fn the_suite_is_read_from_configuration_by_name() {
        let policy: ShardResourcePolicy = serde_json::from_str(r#"{"suite": "cnsa2-1"}"#).unwrap();
        assert_eq!(policy.suite, Some(SuiteId::Cnsa2V1));
        let policy: ShardResourcePolicy = serde_json::from_str("{}").unwrap();
        assert_eq!(policy.suite, None);
        assert!(serde_json::from_str::<ShardResourcePolicy>(r#"{"suite": "pq-9"}"#).is_err());
        let written = serde_json::to_string(&ShardResourcePolicy {
            suite: Some(SuiteId::Hybrid1),
            ..ShardResourcePolicy::default()
        })
        .unwrap();
        assert!(written.contains(r#""suite":"hybrid-1""#), "{written}");
    }

    #[test]
    fn the_master_and_the_validator_get_the_same_policy_from_one_configuration() {
        let cases = [
            (1, None, None),
            (PROTOCOL_V6, None, Some(ShardResourcePolicy::default())),
            (
                PROTOCOL_V8,
                Some("classical-1"),
                Some(ShardResourcePolicy {
                    suite: Some(SuiteId::Classical1),
                    ..Default::default()
                }),
            ),
            (
                PROTOCOL_V8,
                Some("hybrid-1"),
                Some(ShardResourcePolicy {
                    suite: Some(SuiteId::Hybrid1),
                    ..Default::default()
                }),
            ),
        ];
        for (version, name, expected) in cases {
            let validator = configured_policy(version, name);
            let suite = configured_suite(version, name).unwrap();
            let master = configured_policy(version, suite.map(|suite| suite.name()));
            assert_eq!(validator, Ok(expected), "protocol {version}");
            assert_eq!(master, validator, "protocol {version}");
        }
        assert_eq!(
            configured_policy(PROTOCOL_V8, None),
            Err("protocol-version 8 needs a suite".to_string())
        );
        assert_eq!(
            configured_policy(PROTOCOL_V6, Some("pq-1")),
            Err("suite pq-1 needs protocol-version 8, not 6".to_string())
        );
    }

    #[test]
    fn the_configured_suite_must_agree_with_the_protocol_version() {
        assert_eq!(configured_suite(1, None), Ok(None));
        assert_eq!(configured_suite(PROTOCOL_V6, None), Ok(None));
        assert_eq!(
            configured_suite(PROTOCOL_V8, Some("hybrid-1")),
            Ok(Some(SuiteId::Hybrid1))
        );
        assert_eq!(
            configured_suite(PROTOCOL_V8, None),
            Err("protocol-version 8 needs a suite".to_string())
        );
        assert_eq!(
            configured_suite(PROTOCOL_V6, Some("pq-1")),
            Err("suite pq-1 needs protocol-version 8, not 6".to_string())
        );
        assert_eq!(
            configured_suite(PROTOCOL_V8, Some("pq-9")),
            Err(
                "unknown suite pq-9; expected one of: classical-1, pq-1, cnsa2-1, hybrid-1"
                    .to_string()
            )
        );
    }

    #[test]
    fn a_suite_with_another_digest_cannot_start_after_the_default_digest_is_in_use() {
        assert_eq!(activate_suite(None, BackendId::AwsLc), Ok(()));
        assert_eq!(
            activate_suite(Some(SuiteId::Classical1), BackendId::AwsLc),
            Ok(())
        );
        assert_eq!(
            activate_suite(Some(SuiteId::Pq1), BackendId::RustCrypto),
            Ok(())
        );
        let error = activate_suite(Some(SuiteId::Cnsa2V1), BackendId::AwsLc).unwrap_err();
        assert!(
            error.starts_with("suite cnsa2-1 cannot start in this process"),
            "{error}"
        );
    }

    #[test]
    fn version_6_uses_the_policy_and_only_version_8_has_a_suite() {
        assert!(uses_resource_policy(PROTOCOL_V6));
        assert!(uses_resource_policy(PROTOCOL_V8));
        assert!(!uses_resource_policy(1));
        assert!(!uses_resource_policy(7));
        assert!(is_suite_aware(PROTOCOL_V8));
        assert!(!is_suite_aware(PROTOCOL_V6));
        assert!(!is_suite_aware(1));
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
