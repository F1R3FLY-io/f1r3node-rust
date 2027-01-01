use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

use crypto::rust::private_key::PrivateKey;
use crypto::rust::public_key::PublicKey;
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
use models::rust::identifier::ValidatorId;
use models::rust::string_ops::StringOps;
use regex::Regex;
use shared::rust::token_amount::TokenAmount;

use crate::rust::shard_signer::ShardSigner;

#[derive(Debug, thiserror::Error)]
pub enum BondsParserError {
    #[error("INVALID LINE FORMAT: `<public_key> <stake>`, actual: `{line}`")]
    InvalidLineFormat { line: String },
    #[error("INVALID PUBLIC KEY: `{key}`")]
    InvalidPublicKey { key: String },
    #[error("INVALID STAKE `{stake}`. Please put positive number.")]
    InvalidStake { stake: String },
    #[error("DUPLICATE VALIDATOR KEY `{key}`. Each validator may appear once.")]
    DuplicateKey { key: String },
    #[error("FAILED PARSING BONDS FILE: {path}\n{source}")]
    ParsingFailed {
        path: String,
        #[source]
        source: Box<dyn std::error::Error + Send + Sync>,
    },
    #[error("INVALID KEY SET in `{line}`: {reason}")]
    InvalidKeySet { line: String, reason: String },
    #[error("IO Error: {0}")]
    IoError(#[from] std::io::Error),
}

#[derive(Debug, Clone, PartialEq)]
pub struct KeySetBond {
    pub validator: ValidatorId,
    pub keys: Vec<PublicKey>,
    pub stake: TokenAmount,
}

pub struct BondsParser;

impl BondsParser {
    /// Parser for bonds file used in genesis ceremony to set initial validators.
    ///
    /// TODO: Create async file operations. For now it's ok because it's used only once at genesis.
    pub fn parse(bonds_path: &Path) -> Result<HashMap<PublicKey, TokenAmount>, BondsParserError> {
        tracing::info!("Parsing bonds file {:?}.", bonds_path);

        let content =
            fs::read_to_string(bonds_path).map_err(|e| BondsParserError::ParsingFailed {
                path: bonds_path.to_string_lossy().to_string(),
                source: Box::new(e),
            })?;

        let line_regex = Regex::new(r"^([0-9a-fA-F]+) ([0-9]+)$").unwrap();
        let mut bonds = HashMap::new();

        for line in content.lines() {
            let trimmed_line = line.split_once('#').map_or(line, |(data, _)| data).trim();
            if trimmed_line.is_empty() {
                continue;
            }

            // Parse line format
            let captures = line_regex.captures(trimmed_line).ok_or_else(|| {
                BondsParserError::InvalidLineFormat {
                    line: trimmed_line.to_string(),
                }
            })?;

            let public_key_str = captures
                .get(1)
                .ok_or_else(|| BondsParserError::InvalidLineFormat {
                    line: trimmed_line.to_string(),
                })?
                .as_str();

            let stake_str = captures
                .get(2)
                .ok_or_else(|| BondsParserError::InvalidLineFormat {
                    line: trimmed_line.to_string(),
                })?
                .as_str();

            // Parse public key
            let public_key_bytes =
                StringOps::decode_hex(public_key_str.to_string()).ok_or_else(|| {
                    BondsParserError::InvalidPublicKey {
                        key: public_key_str.to_string(),
                    }
                })?;
            let public_key = PublicKey::from_bytes(&public_key_bytes);

            // Parse stake
            let stake = TokenAmount::parse(stake_str)
                .ok()
                .filter(|stake| !stake.is_zero())
                .ok_or_else(|| BondsParserError::InvalidStake {
                    stake: stake_str.to_string(),
                })?;

            tracing::info!(
                "Bond loaded {} => {}",
                hex::encode(&public_key.bytes),
                stake
            );

            if bonds.insert(public_key, stake).is_some() {
                return Err(BondsParserError::DuplicateKey {
                    key: public_key_str.to_string(),
                });
            }
        }

        Ok(bonds)
    }

    pub fn parse_key_sets(
        bonds_path: &Path,
        signer: &ShardSigner,
    ) -> Result<Vec<KeySetBond>, BondsParserError> {
        let content =
            fs::read_to_string(bonds_path).map_err(|e| BondsParserError::ParsingFailed {
                path: bonds_path.to_string_lossy().to_string(),
                source: Box::new(e),
            })?;

        let line_regex = Regex::new(r"^([0-9a-fA-F]+(?::[0-9a-fA-F]+)*) ([0-9]+)$").unwrap();
        let mut seen = HashSet::new();
        let mut bonds = Vec::new();

        for line in content.lines() {
            let trimmed_line = line.split_once('#').map_or(line, |(data, _)| data).trim();
            if trimmed_line.is_empty() {
                continue;
            }
            let shown = Self::shorten(trimmed_line);
            let captures = line_regex.captures(trimmed_line).ok_or_else(|| {
                BondsParserError::InvalidLineFormat {
                    line: shown.clone(),
                }
            })?;

            let keys = captures[1]
                .split(':')
                .map(|key| {
                    hex::decode(key)
                        .map(|bytes| PublicKey::from_bytes(&bytes))
                        .map_err(|_| BondsParserError::InvalidPublicKey {
                            key: Self::shorten(key),
                        })
                })
                .collect::<Result<Vec<_>, _>>()?;
            if keys.len() != signer.key_count() {
                return Err(BondsParserError::InvalidKeySet {
                    line: shown,
                    reason: format!(
                        "the shard needs {} keys for a validator, not {}",
                        signer.key_count(),
                        keys.len()
                    ),
                });
            }
            let validator = signer
                .identifier(&keys)
                .map(ValidatorId::from_bytes)
                .map_err(|reason| BondsParserError::InvalidKeySet {
                    line: shown.clone(),
                    reason,
                })?;

            let stake = TokenAmount::parse(&captures[2])
                .ok()
                .filter(|stake| !stake.is_zero())
                .ok_or_else(|| BondsParserError::InvalidStake {
                    stake: captures[2].to_string(),
                })?;

            if !seen.insert(validator.clone()) {
                return Err(BondsParserError::DuplicateKey { key: shown });
            }
            bonds.push(KeySetBond {
                validator,
                keys,
                stake,
            });
        }

        Ok(bonds)
    }

    fn shorten(text: &str) -> String {
        const SHOWN: usize = 96;
        if text.len() <= SHOWN {
            text.to_string()
        } else {
            format!("{}... ({} characters)", &text[..SHOWN], text.len())
        }
    }

    pub fn parse_with_autogen(
        bonds_path_str: &str,
        autogen_shard_size: usize,
    ) -> Result<HashMap<PublicKey, TokenAmount>, BondsParserError> {
        let bonds_path = Path::new(bonds_path_str);

        if bonds_path.exists() {
            tracing::info!("Parsing bonds file {:?}.", bonds_path);
            Self::parse(bonds_path)
        } else {
            tracing::warn!(
                "BONDS FILE NOT FOUND: {:?}. Creating file with random bonds.",
                bonds_path
            );
            Self::new_validators(autogen_shard_size, bonds_path)
        }
    }

    fn new_validators(
        autogen_shard_size: usize,
        bonds_file_path: &Path,
    ) -> Result<HashMap<PublicKey, TokenAmount>, BondsParserError> {
        let genesis_folder = bonds_file_path.parent().ok_or_else(|| {
            BondsParserError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "bonds file path has no parent directory",
            ))
        })?;

        // Generate private/public key pairs
        let secp256k1 = Secp256k1;
        let keys: Vec<(PrivateKey, PublicKey)> = (0..autogen_shard_size)
            .map(|_| secp256k1.new_key_pair())
            .collect();

        let mut bonds = HashMap::new();
        for (i, (_, public_key)) in keys.iter().enumerate() {
            bonds.insert(public_key.clone(), TokenAmount::from((i + 1) as u64));
        }

        // Create genesis directory if it doesn't exist
        fs::create_dir_all(genesis_folder)?;

        // Write generated `<public_key>.sk` files with private key as content
        for (private_key, public_key) in &keys {
            let sk = hex::encode(&private_key.bytes);
            let pk = hex::encode(&public_key.bytes);
            let sk_file = genesis_folder.join(format!("{}.sk", pk));
            fs::write(&sk_file, &sk)?;
        }

        // Create bonds file with generated public keys
        let mut bonds_content = String::new();
        for (public_key, stake) in &bonds {
            let pk = hex::encode(&public_key.bytes);
            tracing::info!("Bond generated {} => {}", pk, stake);
            bonds_content.push_str(&format!("{} {}\n", pk, stake));
        }

        fs::write(bonds_file_path, bonds_content)?;

        Ok(bonds)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::TempDir;

    use super::*;

    #[test]
    fn genesis_bond_comments_preserve_exact_amounts() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("bonds.txt");
        let public_key = "04f026cc75502aa420f589ba1437d52eb9055ba26701f112ff1b9a0b98cadec54bc3e77bdef9094b33f6afacd59eb1aed78bc1e1320ce714ec9debaabaf0f37ba3";
        fs::write(
            &path,
            format!(
                "# validator bonds\n  {public_key} {} # bootstrap node\n",
                shared::rust::token_amount::MAX_DECIMAL
            ),
        )
        .unwrap();
        let bonds = BondsParser::parse(&path).unwrap();
        assert_eq!(bonds.len(), 1);
        let key = PublicKey::from_bytes(&hex::decode(public_key).unwrap());
        assert_eq!(bonds[&key], TokenAmount::max());
        fs::write(&path, format!("{public_key} 100abc # invalid stake\n")).unwrap();
        assert!(BondsParser::parse(&path).is_err());
    }

    fn suite_keys(
        suite: crypto::rust::suite::ids::SuiteId,
    ) -> (ShardSigner, crypto::rust::suite::context::SuiteCrypto) {
        let crypto = crypto::rust::suite::context::SuiteCrypto::new(
            suite,
            crypto::rust::suite::backend::DEFAULT_BACKEND,
        )
        .unwrap();
        (ShardSigner::Suite(crypto.clone()), crypto)
    }

    fn key_set_line(keys: &[PublicKey], stake: &str) -> String {
        let keys: Vec<String> = keys.iter().map(|key| hex::encode(&key.bytes)).collect();
        format!("{} {stake}", keys.join(":"))
    }

    #[test]
    fn a_bonds_file_of_each_suite_gives_the_key_sets_in_the_order_of_the_file() {
        for suite in crypto::rust::suite::registry::suites() {
            let name = suite.id.name();
            let (signer, crypto) = suite_keys(suite.id);
            let first = crypto.generate().unwrap().public;
            let second = crypto.generate().unwrap().public;
            let dir = TempDir::new().unwrap();
            let path = dir.path().join("bonds.txt");
            fs::write(
                &path,
                format!(
                    "# bonds\n{} # first\n\n  {}\n",
                    key_set_line(&first, "100"),
                    key_set_line(&second, "250")
                ),
            )
            .unwrap();

            let bonds = BondsParser::parse_key_sets(&path, &signer).unwrap();
            assert_eq!(bonds.len(), 2, "{name}");
            assert_eq!(bonds[0].keys, first, "{name}");
            assert_eq!(bonds[1].keys, second, "{name}");
            assert_eq!(bonds[0].stake, TokenAmount::parse("100").unwrap(), "{name}");
            assert_eq!(bonds[1].stake, TokenAmount::parse("250").unwrap(), "{name}");
            assert_eq!(
                bonds[0].validator.as_ref() as &[u8],
                crypto.key_identifier(&first).unwrap().as_slice(),
                "{name}"
            );
            assert_eq!(bonds[0].validator.len(), crypto.digest_len(), "{name}");
        }
    }

    #[test]
    fn a_key_set_line_with_a_wrong_count_of_keys_is_refused() {
        use crypto::rust::suite::ids::SuiteId;

        let (hybrid, hybrid_crypto) = suite_keys(SuiteId::Hybrid1);
        let (pq, pq_crypto) = suite_keys(SuiteId::Pq1);
        let two = hybrid_crypto.generate().unwrap().public;
        let one = pq_crypto.generate().unwrap().public;
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("bonds.txt");

        fs::write(&path, key_set_line(&one, "100")).unwrap();
        assert!(matches!(
            BondsParser::parse_key_sets(&path, &hybrid),
            Err(BondsParserError::InvalidKeySet { .. })
        ));
        fs::write(&path, key_set_line(&two, "100")).unwrap();
        assert!(matches!(
            BondsParser::parse_key_sets(&path, &pq),
            Err(BondsParserError::InvalidKeySet { .. })
        ));
        assert!(BondsParser::parse_key_sets(&path, &hybrid).is_ok());
        assert!(BondsParser::parse(&path).is_err());
    }

    #[test]
    fn a_key_set_file_refuses_a_repeated_validator_a_bad_stake_and_a_bad_line() {
        use crypto::rust::suite::ids::SuiteId;

        let (signer, crypto) = suite_keys(SuiteId::Pq1);
        let keys = crypto.generate().unwrap().public;
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("bonds.txt");

        fs::write(
            &path,
            format!("{}\n{}\n", key_set_line(&keys, "100"), key_set_line(&keys, "200")),
        )
        .unwrap();
        let error = BondsParser::parse_key_sets(&path, &signer).unwrap_err();
        assert!(matches!(error, BondsParserError::DuplicateKey { .. }));
        assert!(error.to_string().len() < 400);

        fs::write(&path, key_set_line(&keys, "0")).unwrap();
        assert!(matches!(
            BondsParser::parse_key_sets(&path, &signer),
            Err(BondsParserError::InvalidStake { .. })
        ));
        fs::write(&path, format!("{}:", key_set_line(&keys, "100"))).unwrap();
        assert!(matches!(
            BondsParser::parse_key_sets(&path, &signer),
            Err(BondsParserError::InvalidLineFormat { .. })
        ));
        fs::write(&path, "0g 100").unwrap();
        assert!(matches!(
            BondsParser::parse_key_sets(&path, &signer),
            Err(BondsParserError::InvalidLineFormat { .. })
        ));
        fs::write(&path, "abc 100").unwrap();
        assert!(matches!(
            BondsParser::parse_key_sets(&path, &signer),
            Err(BondsParserError::InvalidPublicKey { .. })
        ));
        fs::write(&path, "abcd 100").unwrap();
        assert!(matches!(
            BondsParser::parse_key_sets(&path, &signer),
            Err(BondsParserError::InvalidKeySet { .. })
        ));
        assert!(BondsParser::parse_key_sets(&dir.path().join("none.txt"), &signer).is_err());
    }

    #[test]
    fn a_file_with_one_key_on_a_line_reads_the_same_with_a_single_signer() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("bonds.txt");
        let public_key = "04f026cc75502aa420f589ba1437d52eb9055ba26701f112ff1b9a0b98cadec54bc3e77bdef9094b33f6afacd59eb1aed78bc1e1320ce714ec9debaabaf0f37ba3";
        fs::write(&path, format!("{public_key} 7\n")).unwrap();

        let earlier = BondsParser::parse(&path).unwrap();
        let bonds = BondsParser::parse_key_sets(&path, &ShardSigner::Single).unwrap();
        assert_eq!(bonds.len(), 1);
        assert_eq!(bonds[0].keys.len(), 1);
        assert_eq!(earlier[&bonds[0].keys[0]], bonds[0].stake);
        assert_eq!(bonds[0].validator.as_ref() as &[u8], hex::decode(public_key).unwrap());
    }

    #[test]
    fn test_parse_valid_bonds_file() {
        let temp_dir = TempDir::new().unwrap();
        let bonds_file = temp_dir.path().join("bonds.txt");

        let bonds_content = "04f026cc75502aa420f589ba1437d52eb9055ba26701f112ff1b9a0b98cadec54bc3e77bdef9094b33f6afacd59eb1aed78bc1e1320ce714ec9debaabaf0f37ba3 150500000000000\n04ce255756a60b7847e3c8dd6383d8bed9b83933350fb380525e328d9f1e3152e7371ce6f0d02e1cc1fe9ea07877e05a4c42e1b3108721f261cf22ef51d3503d53 150500000000000\n";
        fs::write(&bonds_file, bonds_content).unwrap();

        let result = BondsParser::parse(&bonds_file);
        assert!(result.is_ok());

        let bonds = result.unwrap();
        assert_eq!(bonds.len(), 2);

        for (_, stake) in bonds {
            assert!(!stake.is_zero());
        }
    }

    #[test]
    fn test_parse_invalid_line_format() {
        let temp_dir = TempDir::new().unwrap();
        let bonds_file = temp_dir.path().join("bonds.txt");

        let invalid_content = "xzy 1\nabc 123 7\n";
        fs::write(&bonds_file, invalid_content).unwrap();

        let result = BondsParser::parse(&bonds_file);
        assert!(result.is_err());

        match result.unwrap_err() {
            BondsParserError::InvalidLineFormat { line } => {
                assert_eq!(line, "xzy 1");
            }
            _ => panic!("Expected InvalidLineFormat error"),
        }
    }

    #[test]
    fn test_parse_invalid_public_key() {
        let temp_dir = TempDir::new().unwrap();
        let bonds_file = temp_dir.path().join("bonds.txt");

        let invalid_content = "invalidhexkey 1000\n";
        fs::write(&bonds_file, invalid_content).unwrap();

        let result = BondsParser::parse(&bonds_file);
        assert!(result.is_err());

        match result.unwrap_err() {
            BondsParserError::InvalidLineFormat { line } => {
                assert_eq!(line, "invalidhexkey 1000");
            }
            _ => panic!("Expected InvalidLineFormat error"),
        }
    }

    #[test]
    fn test_parse_invalid_stake() {
        let temp_dir = TempDir::new().unwrap();
        let bonds_file = temp_dir.path().join("bonds.txt");

        let invalid_content = "04f026cc75502aa420f589ba1437d52eb9055ba26701f112ff1b9a0b98cadec54bc3e77bdef9094b33f6afacd59eb1aed78bc1e1320ce714ec9debaabaf0f37ba3 notanumber\n";
        fs::write(&bonds_file, invalid_content).unwrap();

        let result = BondsParser::parse(&bonds_file);
        assert!(result.is_err());

        match result.unwrap_err() {
            BondsParserError::InvalidLineFormat { line } => {
                assert_eq!(line, "04f026cc75502aa420f589ba1437d52eb9055ba26701f112ff1b9a0b98cadec54bc3e77bdef9094b33f6afacd59eb1aed78bc1e1320ce714ec9debaabaf0f37ba3 notanumber");
            }
            _ => panic!("Expected InvalidLineFormat error"),
        }
    }

    #[test]
    fn a_repeated_validator_key_is_refused() {
        let temp_dir = TempDir::new().unwrap();
        let bonds_file = temp_dir.path().join("bonds.txt");
        let key = "04f026cc75502aa420f589ba1437d52eb9055ba26701f112ff1b9a0b98cadec54bc3e77bdef9094b33f6afacd59eb1aed78bc1e1320ce714ec9debaabaf0f37ba3";
        fs::write(&bonds_file, format!("{key} 100\n{key} 7\n")).unwrap();

        let result = BondsParser::parse(&bonds_file);
        assert!(
            matches!(&result, Err(BondsParserError::DuplicateKey { key: k }) if k == key),
            "{result:?}"
        );
    }

    #[test]
    fn a_zero_stake_is_refused() {
        let temp_dir = TempDir::new().unwrap();
        let bonds_file = temp_dir.path().join("bonds.txt");
        fs::write(
            &bonds_file,
            "04f026cc75502aa420f589ba1437d52eb9055ba26701f112ff1b9a0b98cadec54bc3e77bdef9094b33f6afacd59eb1aed78bc1e1320ce714ec9debaabaf0f37ba3 0\n",
        )
        .unwrap();

        let result = BondsParser::parse(&bonds_file);
        assert!(
            matches!(&result, Err(BondsParserError::InvalidStake { stake }) if stake == "0"),
            "{result:?}"
        );
    }

    #[test]
    fn test_parse_with_autogen_existing_file() {
        let temp_dir = TempDir::new().unwrap();
        let bonds_file = temp_dir.path().join("bonds.txt");

        let bonds_content = "04f026cc75502aa420f589ba1437d52eb9055ba26701f112ff1b9a0b98cadec54bc3e77bdef9094b33f6afacd59eb1aed78bc1e1320ce714ec9debaabaf0f37ba3 150500000000000\n";
        fs::write(&bonds_file, bonds_content).unwrap();

        let result = BondsParser::parse_with_autogen(bonds_file.to_str().unwrap(), 5);
        assert!(result.is_ok());

        let bonds = result.unwrap();
        assert_eq!(bonds.len(), 1);
    }

    #[test]
    fn test_parse_with_autogen_missing_file() {
        let temp_dir = TempDir::new().unwrap();
        let bonds_file = temp_dir.path().join("nonexistent_bonds.txt");

        let result = BondsParser::parse_with_autogen(bonds_file.to_str().unwrap(), 3);
        assert!(result.is_ok());

        let bonds = result.unwrap();
        assert_eq!(bonds.len(), 3);

        // Check that bonds file was created
        assert!(bonds_file.exists());

        // Check that .sk files were created
        for (public_key, _) in bonds {
            let pk_hex = hex::encode(&public_key.bytes);
            let sk_file = temp_dir.path().join(format!("{}.sk", pk_hex));
            assert!(sk_file.exists());
        }
    }

    #[test]
    fn test_empty_lines_ignored() {
        let temp_dir = TempDir::new().unwrap();
        let bonds_file = temp_dir.path().join("bonds.txt");

        let bonds_content = "\n04f026cc75502aa420f589ba1437d52eb9055ba26701f112ff1b9a0b98cadec54bc3e77bdef9094b33f6afacd59eb1aed78bc1e1320ce714ec9debaabaf0f37ba3 150500000000000\n\n   \n04ce255756a60b7847e3c8dd6383d8bed9b83933350fb380525e328d9f1e3152e7371ce6f0d02e1cc1fe9ea07877e05a4c42e1b3108721f261cf22ef51d3503d53 150500000000000\n\n";
        fs::write(&bonds_file, bonds_content).unwrap();

        let result = BondsParser::parse(&bonds_file);
        assert!(result.is_ok());

        let bonds = result.unwrap();
        assert_eq!(bonds.len(), 2);
    }
}
