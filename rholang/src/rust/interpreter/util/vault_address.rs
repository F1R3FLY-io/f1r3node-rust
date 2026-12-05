use crypto::rust::public_key::PublicKey;
use crypto::rust::signatures::registry::DEFAULT_PUBLIC_KEY_LENGTH;
use hex;
use models::rhoapi::GPrivate;

use super::address_tools::{Address, AddressTools};

// See rholang/src/main/scala/coop/rchain/rholang/interpreter/util/VaultAddress.scala
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct VaultAddress {
    address: Address,
}

pub const COIN_ID: &str = "000000";

pub const VERSION: &str = "00";

fn prefix() -> Vec<u8> {
    hex::decode(format!("{}{}", COIN_ID, VERSION)).expect("Invalid hex string")
}

fn tools() -> AddressTools {
    AddressTools {
        prefix: prefix(),
        key_length: DEFAULT_PUBLIC_KEY_LENGTH,
        checksum_length: 4,
    }
}

impl VaultAddress {
    pub fn to_base58(&self) -> String { self.address.to_base58() }

    pub fn as_base58(&self) -> &str { self.address.as_base58() }

    pub fn from_deployer_id(deployer_id: Vec<u8>) -> Option<VaultAddress> {
        VaultAddress::from_public_key(&PublicKey::from_bytes(&deployer_id))
    }

    pub fn from_public_key(pk: &PublicKey) -> Option<VaultAddress> {
        tools()
            .from_public_key(pk)
            .map(|address| VaultAddress { address })
    }

    pub fn from_eth_address(eth_address: &str) -> Option<VaultAddress> {
        tools()
            .from_eth_address(eth_address)
            .map(|address| VaultAddress { address })
    }

    pub fn from_unforgeable(gprivate: &GPrivate) -> VaultAddress {
        VaultAddress {
            address: { tools().from_unforgeable(gprivate) },
        }
    }

    pub fn parse(address: &str) -> Result<VaultAddress, String> {
        match tools().parse(address) {
            Ok(address) => Ok(VaultAddress { address }),
            Err(err) => Err(err),
        }
    }

    pub fn is_valid(address: &str) -> bool { VaultAddress::parse(address).is_ok() }
}

#[cfg(test)]
mod golden_vectors {
    use super::*;

    const PUBLIC_KEY: &str = "04f700a417754b775d95421973bdbdadb2d23c8a5af46f1829b1431f5c136e549e8a0d61aa0c793f1a614f8e437711c7758473c6ceb0859ac7e9e07911ca66b5c4";
    const ADDRESS: &str = "11112VYAt8rUGNRRZX3eJdgagaAhtWTK8Js7F7X5iqddMVqyDTtYau";

    fn public_key() -> Vec<u8> { hex::decode(PUBLIC_KEY).expect("the public key is valid hex") }

    #[test]
    fn the_address_of_a_public_key_is_unchanged() {
        let address = VaultAddress::from_public_key(&PublicKey::from_bytes(&public_key()))
            .expect("a full-length key has an address");
        assert_eq!(address.to_base58(), ADDRESS);
        assert!(VaultAddress::is_valid(ADDRESS));
        assert_eq!(
            VaultAddress::from_deployer_id(public_key()).map(|a| a.to_base58()),
            Some(ADDRESS.to_string())
        );
    }

    #[test]
    fn a_key_of_another_length_has_no_address() {
        let key = public_key();
        for length in [0, 32, 33, 64, 66] {
            let mut bytes = key.clone();
            bytes.resize(length, 0x04);
            assert!(
                VaultAddress::from_public_key(&PublicKey::from_bytes(&bytes)).is_none(),
                "{length}"
            );
        }
    }
}
