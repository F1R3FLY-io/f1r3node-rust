use crypto::rust::public_key::PublicKey;
use models::rhoapi::GPrivate;

use super::RevStackError;
use crate::rust::interpreter::util::vault_address::VaultAddress;

const TAG_ADDRESS: u8 = 0x01;
const TAG_UNFORGEABLE: u8 = 0x02;
const TAG_COMPOUND: u8 = 0x03;
const TAG_PROCESS: u8 = 0x04;
const TAG_GRANT: u8 = 0x05;

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum WalletOwner {
    Address(VaultAddress),
    Unforgeable(Vec<u8>),
    Compound(Vec<WalletOwner>),
    Process(Vec<u8>),
    Grant(Vec<u8>),
}

impl WalletOwner {
    pub fn from_public_key(pk: &PublicKey) -> Result<Self, RevStackError> {
        VaultAddress::from_public_key(pk)
            .map(WalletOwner::Address)
            .ok_or_else(|| RevStackError::InvalidOwner("public key has an invalid length".into()))
    }

    pub fn from_deployer_id(deployer_id: &[u8]) -> Result<Self, RevStackError> {
        Self::from_public_key(&PublicKey::from_bytes(deployer_id))
    }

    pub fn from_ground(ground: &[u8]) -> Result<Self, RevStackError> {
        let key = ground_custody_public_key(ground).ok_or_else(|| {
            RevStackError::InvalidOwner("the ground signature names no secp256k1 key".into())
        })?;
        Self::from_public_key(&PublicKey::from_bytes(key))
    }

    pub fn from_address(address: &str) -> Result<Self, RevStackError> {
        VaultAddress::parse(address)
            .map(WalletOwner::Address)
            .map_err(RevStackError::InvalidOwner)
    }

    pub fn has_funders(&self) -> bool {
        matches!(self, WalletOwner::Process(_) | WalletOwner::Grant(_))
    }

    pub fn from_vault_address(address: VaultAddress) -> Self { WalletOwner::Address(address) }

    pub fn from_unforgeable(name: &GPrivate) -> Self { WalletOwner::Unforgeable(name.id.clone()) }

    pub fn compound(components: Vec<WalletOwner>) -> Result<Self, RevStackError> {
        let mut flat = Vec::with_capacity(components.len());
        for c in components {
            match c {
                WalletOwner::Compound(inner) => flat.extend(inner),
                other => flat.push(other),
            }
        }
        match flat.len() {
            0 => Err(RevStackError::InvalidOwner(
                "compound signature with no components".into(),
            )),
            1 => Ok(flat.pop().expect("one component")),
            _ => {
                flat.sort_by_cached_key(|c| c.canonical_bytes());
                Ok(WalletOwner::Compound(flat))
            }
        }
    }

    pub fn from_canonical_bytes(bytes: &[u8]) -> Option<Self> {
        let (tag, rest) = bytes.split_first()?;
        let owner = match *tag {
            TAG_ADDRESS | TAG_UNFORGEABLE | TAG_PROCESS | TAG_GRANT => {
                let len = u32::from_be_bytes(rest.get(..4)?.try_into().ok()?) as usize;
                let body = rest.get(4..4 + len)?;
                if rest.len() != 4 + len {
                    return None;
                }
                match *tag {
                    TAG_ADDRESS => {
                        WalletOwner::from_address(std::str::from_utf8(body).ok()?).ok()?
                    }
                    TAG_UNFORGEABLE => WalletOwner::Unforgeable(body.to_vec()),
                    TAG_PROCESS => WalletOwner::Process(body.to_vec()),
                    _ => WalletOwner::Grant(body.to_vec()),
                }
            }
            TAG_COMPOUND => {
                let count = u32::from_be_bytes(rest.get(..4)?.try_into().ok()?) as usize;
                let mut at = 4;
                let mut components = Vec::new();
                for _ in 0..count {
                    let len = u32::from_be_bytes(rest.get(at..at + 4)?.try_into().ok()?) as usize;
                    components.push(Self::from_canonical_bytes(rest.get(at + 4..at + 4 + len)?)?);
                    at += 4 + len;
                }
                if at != rest.len() {
                    return None;
                }
                WalletOwner::compound(components).ok()?
            }
            _ => return None,
        };
        (owner.canonical_bytes() == bytes).then_some(owner)
    }

    pub fn canonical_bytes(&self) -> Vec<u8> {
        match self {
            WalletOwner::Address(address) => {
                let s = address.to_base58();
                let mut out = Vec::with_capacity(1 + 4 + s.len());
                out.push(TAG_ADDRESS);
                push_len_prefixed(&mut out, s.as_bytes());
                out
            }
            WalletOwner::Unforgeable(id) => {
                let mut out = Vec::with_capacity(1 + 4 + id.len());
                out.push(TAG_UNFORGEABLE);
                push_len_prefixed(&mut out, id);
                out
            }
            WalletOwner::Process(digest) => {
                let mut out = Vec::with_capacity(1 + 4 + digest.len());
                out.push(TAG_PROCESS);
                push_len_prefixed(&mut out, digest);
                out
            }
            WalletOwner::Grant(digest) => {
                let mut out = Vec::with_capacity(1 + 4 + digest.len());
                out.push(TAG_GRANT);
                push_len_prefixed(&mut out, digest);
                out
            }
            WalletOwner::Compound(components) => {
                let mut out = vec![TAG_COMPOUND];
                out.extend_from_slice(&(components.len() as u32).to_be_bytes());
                for c in components {
                    push_len_prefixed(&mut out, &c.canonical_bytes());
                }
                out
            }
        }
    }
}

pub fn purse_of(owner: &WalletOwner) -> Vec<WalletOwner> {
    match owner {
        WalletOwner::Compound(components) => components.clone(),
        single => vec![single.clone()],
    }
}

fn ground_custody_public_key(bytes: &[u8]) -> Option<&[u8]> {
    if PublicKey::validate_secp256k1_bytes(bytes).is_ok() {
        return Some(bytes);
    }
    let (family, encoded) = bytes.split_at_checked(2)?;
    if u16::from_be_bytes(family.try_into().ok()?) != 1 {
        return None;
    }
    let (length, public_key) = encoded.split_at_checked(4)?;
    if usize::try_from(u32::from_be_bytes(length.try_into().ok()?)).ok()? != public_key.len() {
        return None;
    }
    // Changed by the ca-canary merge of 2026-11-25 (F:307): a family-1
    // principal names its key as `GPrincipalId` and `GDeployerId` names do,
    // with the length rule of `VaultAddress`, so one key has one owner in
    // every form. The family tag already marks a key, and only a raw ground
    // needs the curve check to be told apart from other grounds. The check
    // was:
    // PublicKey::validate_secp256k1_bytes(public_key)
    //     .is_ok()
    //     .then_some(public_key)
    Some(public_key)
}

fn push_len_prefixed(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
    out.extend_from_slice(bytes);
}

#[cfg(test)]
mod tests {
    use crypto::rust::public_key::PublicKey;
    use proptest::prelude::*;

    use super::WalletOwner;
    use crate::rust::interpreter::util::vault_address::VaultAddress;

    fn valid_public_key() -> Vec<u8> {
        hex::decode(
            "04fa70d7be5eb750e0915c0f6d19e7085d18bb1c22d030feb2a877ca2cd226d04438aa819359c56c720142fbc66e9da03a5ab960a3d8b75363a226b7c800f60420",
        )
        .expect("a valid hex public key")
    }

    fn principal(key_family: u16, declared_length: u32, public_key: &[u8]) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(6 + public_key.len());
        bytes.extend_from_slice(&key_family.to_be_bytes());
        bytes.extend_from_slice(&declared_length.to_be_bytes());
        bytes.extend_from_slice(public_key);
        bytes
    }

    fn key_owner(public_key: &[u8]) -> WalletOwner {
        WalletOwner::Address(
            VaultAddress::from_public_key(&PublicKey::from_bytes(public_key))
                .expect("a valid public key has a vault address"),
        )
    }

    #[test]
    fn a_raw_ground_key_owns_its_vault_address() {
        let key = valid_public_key();
        assert_eq!(
            WalletOwner::from_ground(&key).expect("a raw key"),
            key_owner(&key)
        );
    }

    #[test]
    fn a_family_one_principal_owns_the_vault_address_of_its_key() {
        let key = valid_public_key();
        let encoded = principal(1, key.len() as u32, &key);
        assert_eq!(
            WalletOwner::from_ground(&encoded).expect("a principal"),
            key_owner(&key)
        );
    }

    // Changed by the ca-canary merge of 2026-11-25 (F:307): an off-curve key
    // in a family-1 principal owns the vault address of its key, as its
    // `GPrincipalId` and `GDeployerId` names do. It is no longer malformed;
    // `a_family_one_principal_and_its_names_own_one_wallet` covers it.
    #[test]
    fn malformed_principals_own_no_wallet() {
        let key = valid_public_key();
        let mut trailing = principal(1, key.len() as u32, &key);
        trailing.push(0);
        // let mut off_curve = vec![0; 65];
        // off_curve[0] = 4;
        for ground in [
            principal(2, key.len() as u32, &key),
            // principal(1, 65, &off_curve),
            trailing,
            vec![7; 32],
            Vec::new(),
        ] {
            assert!(WalletOwner::from_ground(&ground).is_err());
        }
    }

    #[test]
    fn a_family_one_principal_and_its_names_own_one_wallet() {
        use models::rhoapi::g_unforgeable::UnfInstance;
        use models::rhoapi::{GDeployerId, GPrincipalId, GUnforgeable, Par};

        use crate::rust::interpreter::accounting::rev_stack::region::name_owner;

        let mut off_curve = vec![0; 65];
        off_curve[0] = 4;
        for key in [valid_public_key(), off_curve, vec![4; 65]] {
            let named = |instance: UnfInstance| {
                name_owner(&Par::default().with_unforgeables(vec![GUnforgeable {
                    unf_instance: Some(instance),
                }]))
            };
            let ground = WalletOwner::from_ground(&principal(1, key.len() as u32, &key))
                .expect("a family-1 principal owns a wallet");
            assert_eq!(ground, key_owner(&key));
            assert_eq!(
                named(UnfInstance::GDeployerIdBody(GDeployerId {
                    public_key: key.clone(),
                })),
                Some(ground.clone())
            );
            assert_eq!(
                named(UnfInstance::GPrincipalIdBody(GPrincipalId {
                    key_family: 1,
                    public_key: key.clone(),
                })),
                Some(ground)
            );
        }
    }

    proptest! {
        #[test]
        fn other_principal_families_own_no_wallet(
            key_family in any::<u16>().prop_filter("family 1 is a key", |family| *family != 1)
        ) {
            let key = valid_public_key();
            prop_assert!(WalletOwner::from_ground(&principal(key_family, key.len() as u32, &key)).is_err());
        }

        #[test]
        fn wrong_declared_lengths_own_no_wallet(
            declared_length in (0u32..=130).prop_filter("65 is the key length", |length| *length != 65)
        ) {
            let key = valid_public_key();
            prop_assert!(WalletOwner::from_ground(&principal(1, declared_length, &key)).is_err());
        }
    }

    #[test]
    fn a_compound_owner_survives_its_canonical_bytes() {
        let a = WalletOwner::Unforgeable(vec![1; 32]);
        let b = WalletOwner::Unforgeable(vec![2; 32]);
        let joint = WalletOwner::compound(vec![b.clone(), a.clone()]).unwrap();
        let bytes = joint.canonical_bytes();
        assert_eq!(WalletOwner::from_canonical_bytes(&bytes), Some(joint));
        assert_eq!(
            WalletOwner::from_canonical_bytes(&bytes[..bytes.len() - 1]),
            None
        );
        assert_eq!(
            WalletOwner::from_canonical_bytes(&a.canonical_bytes()),
            Some(a)
        );
    }
}
