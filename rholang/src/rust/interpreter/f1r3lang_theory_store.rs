use crypto::rust::hash::blake2b256::Blake2b256;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::{GPrivate, GUnforgeable, ListParWithRandom, Par};
use rspace_plus_plus::rspace::internal::Datum;
use rspace_plus_plus::rspace::trace::event::Produce;

use super::accounting::rev_stack::CellStore;
use super::matcher::r#match::data_size;
use super::rho_type::{RhoByteArray, RhoString, RhoTuple2};

pub const THEORY_INSTALL_URN: &str = "rho:f1r3lang:theory:install";
pub const THEORY_NAME_MAX_BYTES: usize = 128;

const NAME_DOMAIN: &[u8] = b"f1r3fly/f1r3lang/theory-name/v1/";
const VALUE_DOMAIN: &[u8] = b"f1r3fly/f1r3lang/theory-value/v1/";
const NAME_TAG: &str = "f1r3lang-theory-name";
const VALUE_TAG: &str = "f1r3lang-theory-value";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredTheory {
    pub hash: [u8; 32],
    pub canonical_value: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TheoryStoreError {
    Corrupt(String),
}

impl std::fmt::Display for TheoryStoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TheoryStoreError::Corrupt(reason) => write!(f, "f1r3lang theory store: {reason}"),
        }
    }
}

impl std::error::Error for TheoryStoreError {}

pub fn valid_theory_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= THEORY_NAME_MAX_BYTES
}

pub fn lookup_theory(
    store: &dyn CellStore,
    name: &str,
) -> Result<Option<StoredTheory>, TheoryStoreError> {
    let Some(bytes) = read_single(store, &name_channel(name), NAME_TAG)? else {
        return Ok(None);
    };
    let hash: [u8; 32] = bytes.as_slice().try_into().map_err(|_| {
        TheoryStoreError::Corrupt("a name is bound to a hash that is not 32 bytes".to_string())
    })?;
    match read_single(store, &value_channel(&hash), VALUE_TAG)? {
        Some(canonical_value) => Ok(Some(StoredTheory {
            hash,
            canonical_value,
        })),
        None => Err(TheoryStoreError::Corrupt(
            "a name is bound to a hash with no stored value".to_string(),
        )),
    }
}

pub fn bind_theory_once(
    store: &dyn CellStore,
    name: &str,
    theory: &StoredTheory,
) -> Result<bool, TheoryStoreError> {
    let name_channel = name_channel(name);
    if read_single(store, &name_channel, NAME_TAG)?.is_some() {
        return Ok(false);
    }
    let value_channel = value_channel(&theory.hash);
    match read_single(store, &value_channel, VALUE_TAG)? {
        Some(existing) if existing == theory.canonical_value => {}
        Some(_) => {
            return Err(TheoryStoreError::Corrupt(
                "a different value is stored under the same hash".to_string(),
            ))
        }
        None => write_single(store, &value_channel, VALUE_TAG, theory.canonical_value.clone()),
    }
    write_single(store, &name_channel, NAME_TAG, theory.hash.to_vec());
    Ok(true)
}

fn name_channel(name: &str) -> Par { domain_channel(NAME_DOMAIN, name.as_bytes()) }

fn value_channel(hash: &[u8; 32]) -> Par { domain_channel(VALUE_DOMAIN, hash) }

fn domain_channel(domain: &[u8], key: &[u8]) -> Par {
    let mut preimage = Vec::with_capacity(domain.len() + key.len());
    preimage.extend_from_slice(domain);
    preimage.extend_from_slice(key);
    Par::default().with_unforgeables(vec![GUnforgeable {
        unf_instance: Some(UnfInstance::GPrivateBody(GPrivate {
            id: Blake2b256::hash(preimage),
        })),
    }])
}

fn write_single(store: &dyn CellStore, channel: &Par, tag: &str, bytes: Vec<u8>) {
    let a = ListParWithRandom {
        pars: vec![RhoTuple2::create_par((
            RhoString::create_par(tag.to_string()),
            RhoByteArray::create_par(bytes),
        ))],
        random_state: Vec::new(),
        seal: None,
    };
    let source = Produce::create(channel, &a, false);
    let size = data_size(&a);
    store.put_datum(channel, Datum {
        a,
        persist: false,
        source,
        size,
    });
}

fn read_single(
    store: &dyn CellStore,
    channel: &Par,
    tag: &str,
) -> Result<Option<Vec<u8>>, TheoryStoreError> {
    let malformed = || TheoryStoreError::Corrupt(format!("the {tag} datum is malformed"));
    let data = store.get_data(channel);
    match data.as_slice() {
        [] => Ok(None),
        [datum] => {
            let [par] = datum.a.pars.as_slice() else {
                return Err(malformed());
            };
            let (t, value) = RhoTuple2::unapply(par).ok_or_else(malformed)?;
            if RhoString::unapply(&t).as_deref() != Some(tag) || datum.persist {
                return Err(malformed());
            }
            RhoByteArray::unapply(&value).map(Some).ok_or_else(malformed)
        }
        _ => Err(TheoryStoreError::Corrupt(format!("more than one {tag} datum"))),
    }
}
