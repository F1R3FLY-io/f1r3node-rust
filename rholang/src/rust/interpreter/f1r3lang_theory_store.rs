use crypto::rust::hash::blake2b256::Blake2b256;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::tagged_continuation::TaggedCont;
use models::rhoapi::{
    BindPattern, GPrivate, GUnforgeable, ListParWithRandom, Par, ParWithRandom, TaggedContinuation,
};
use models::rust::utils::new_wildcard_par;

use super::accounting::rev_stack::CellStore;
use super::rho_type::{RhoByteArray, RhoString, RhoTuple2};

pub const THEORY_INSTALL_URN: &str = "rho:f1r3lang:theory:install";
pub const THEORY_NAME_MAX_BYTES: usize = 128;

const NAME_DOMAIN: &[u8] = b"f1r3fly/f1r3lang/theory-name/v1/";
const VALUE_DOMAIN: &[u8] = b"f1r3fly/f1r3lang/theory-value/v1/";
const CLAIM_DOMAIN: &[u8] = b"f1r3fly/f1r3lang/theory-claim/v1/";
const CLAIM_TAG: &str = "f1r3lang-theory-claim";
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

#[derive(Default)]
pub struct TheoryInstallState {
    pub lock: tokio::sync::Mutex<()>,
    bound_refusals: std::sync::Mutex<Vec<String>>,
}

impl TheoryInstallState {
    pub fn note_bound_refusal(&self, name: &str) {
        self.bound_refusals
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(name.to_string());
    }

    pub fn take_bound_refusals(&self) -> Vec<String> {
        std::mem::take(
            &mut *self
                .bound_refusals
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()),
        )
    }
}

pub fn unbound_among(store: &dyn CellStore, names: &[String]) -> Option<String> {
    names
        .iter()
        .find(|name| !matches!(lookup_theory(store, name), Ok(Some(_))))
        .cloned()
}

pub fn valid_theory_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= THEORY_NAME_MAX_BYTES
}

pub fn lookup_theory(
    store: &dyn CellStore,
    name: &str,
) -> Result<Option<StoredTheory>, TheoryStoreError> {
    let Some(bytes) = read_single(store, &theory_name_channel(name), NAME_TAG)? else {
        return Ok(None);
    };
    let hash: [u8; 32] = bytes.as_slice().try_into().map_err(|_| {
        TheoryStoreError::Corrupt("a name is bound to a hash that is not 32 bytes".to_string())
    })?;
    match read_single(store, &theory_value_channel(&hash), VALUE_TAG)? {
        Some(canonical_value) => Ok(Some(StoredTheory {
            hash,
            canonical_value,
        })),
        None => Err(TheoryStoreError::Corrupt(
            "a name is bound to a hash with no stored value".to_string(),
        )),
    }
}

pub fn stored_theory(
    store: &dyn CellStore,
    hash: &[u8; 32],
) -> Result<Option<StoredTheory>, TheoryStoreError> {
    Ok(
        read_single(store, &theory_value_channel(hash), VALUE_TAG)?.map(|canonical_value| {
            StoredTheory {
                hash: *hash,
                canonical_value,
            }
        }),
    )
}

pub fn theory_name_channel(name: &str) -> Par { domain_channel(NAME_DOMAIN, name.as_bytes()) }

pub fn theory_value_channel(hash: &[u8; 32]) -> Par { domain_channel(VALUE_DOMAIN, hash) }

pub fn theory_claim_channel(name: &str) -> Par { domain_channel(CLAIM_DOMAIN, name.as_bytes()) }

pub fn theory_name_datum(name: &str, hash: &[u8; 32]) -> ListParWithRandom {
    single(
        NAME_TAG,
        hash.to_vec(),
        fixed_random(NAME_DOMAIN, name.as_bytes()),
    )
}

pub fn theory_value_datum(theory: &StoredTheory) -> ListParWithRandom {
    single(
        VALUE_TAG,
        theory.canonical_value.clone(),
        fixed_random(VALUE_DOMAIN, &theory.hash),
    )
}

pub fn theory_claim_token(name: &str) -> ListParWithRandom {
    single(
        CLAIM_TAG,
        name.as_bytes().to_vec(),
        fixed_random(CLAIM_DOMAIN, name.as_bytes()),
    )
}

pub fn theory_claim_pattern() -> BindPattern {
    BindPattern {
        patterns: vec![new_wildcard_par(Vec::new(), true)],
        remainder: None,
        free_count: 0,
    }
}

pub fn theory_claim_continuation(name: &str) -> TaggedContinuation {
    let mut random_state = fixed_random(CLAIM_DOMAIN, name.as_bytes());
    random_state.extend_from_slice(b"/continuation");
    TaggedContinuation {
        tagged_cont: Some(TaggedCont::ParBody(ParWithRandom {
            body: Some(Par::default()),
            random_state: Blake2b256::hash(random_state),
        })),
        ..Default::default()
    }
}

fn fixed_random(domain: &[u8], key: &[u8]) -> Vec<u8> {
    let mut preimage = Vec::with_capacity(domain.len() + key.len() + 7);
    preimage.extend_from_slice(domain);
    preimage.extend_from_slice(b"random/");
    preimage.extend_from_slice(key);
    Blake2b256::hash(preimage)
}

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

fn single(tag: &str, bytes: Vec<u8>, random_state: Vec<u8>) -> ListParWithRandom {
    ListParWithRandom {
        pars: vec![RhoTuple2::create_par((
            RhoString::create_par(tag.to_string()),
            RhoByteArray::create_par(bytes),
        ))],
        random_state,
        seal: None,
    }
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
            RhoByteArray::unapply(&value)
                .map(Some)
                .ok_or_else(malformed)
        }
        _ => Err(TheoryStoreError::Corrupt(format!(
            "more than one {tag} datum"
        ))),
    }
}
