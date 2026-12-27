use std::collections::HashMap;
use std::future::Future;
use std::hash::{Hash, Hasher};
use std::ops::Deref;
use std::sync::{Arc, OnceLock, RwLock};

use models::rhoapi::{SealOrigin, SealRecordProto, TaggedContinuation};

use super::owner::WalletOwner;
use super::RevStackError;
use crate::rust::interpreter::accounting::comm_ledger::Surface;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Origin {
    pub envelope: Vec<u8>,
    pub signers: Vec<WalletOwner>,
    pub phlo_price: u64,
    pub phlo_limit: u64,
}

pub fn origin_digest(origin: &SealOrigin) -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend((origin.envelope.len() as u64).to_le_bytes());
    bytes.extend(&origin.envelope);
    bytes.extend(origin.phlo_price.to_le_bytes());
    for signer in &origin.signers {
        bytes.extend((signer.len() as u64).to_le_bytes());
        bytes.extend(signer);
    }
    crypto::rust::hash::blake2b256::Blake2b256::hash(bytes)
}

impl Origin {
    pub fn digest(&self) -> Vec<u8> {
        origin_digest(&SealOrigin {
            envelope: self.envelope.clone(),
            signers: self
                .signers
                .iter()
                .map(WalletOwner::canonical_bytes)
                .collect(),
            phlo_price: self.phlo_price,
            phlo_limit: self.phlo_limit,
        })
    }

    pub fn same_envelope(&self, other: &Origin) -> bool {
        self.envelope == other.envelope
            && self.signers == other.signers
            && self.phlo_price == other.phlo_price
    }

    pub fn matches_proto(&self, proto: &SealOrigin) -> bool {
        self.envelope == proto.envelope
            && self.phlo_price == proto.phlo_price
            && self.signers.len() == proto.signers.len()
            && self
                .signers
                .iter()
                .zip(proto.signers.iter())
                .all(|(signer, bytes)| signer.canonical_bytes() == *bytes)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SealKind {
    Deployment,
    Signed,
    Process,
}

/// What a seal record says. Reached through [`SealRecord`], which shares it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SealData {
    pub owner: WalletOwner,
    pub kind: SealKind,
    pub origin: Origin,
}

struct SealInner {
    data: SealData,
    proto: OnceLock<SealRecordProto>,
    digest: OnceLock<Vec<u8>>,
    surface: OnceLock<Arc<Surface>>,
}

/// A seal record. It is immutable and shared: a clone is a reference-count
/// step, and its stored form, origin digest and ledger surface are each
/// computed at most once.
#[derive(Clone)]
pub struct SealRecord(Arc<SealInner>);

impl Deref for SealRecord {
    type Target = SealData;

    fn deref(&self) -> &SealData { &self.0.data }
}

impl PartialEq for SealRecord {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.0.data == other.0.data
    }
}

impl Eq for SealRecord {}

impl std::fmt::Debug for SealRecord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { self.0.data.fmt(f) }
}

/// The facts a gated firing needs about a continuation body: the owners it
/// names and the owner of its own seal.
pub type BodyFacts = (Vec<WalletOwner>, Option<WalletOwner>);

const TABLE_CAPACITY: usize = 4096;

/// Per-run memo of seal work. It holds only pure functions of stored bytes and
/// of terms, lives for one evaluation, and is dropped with it.
#[derive(Default)]
pub struct SealTable {
    decoded: RwLock<HashMap<u64, Vec<(SealRecordProto, Result<SealRecord, RevStackError>)>>>,
    facts: RwLock<HashMap<Vec<u8>, (SealRecord, BodyFacts)>>,
    entered: RwLock<HashMap<EnteredKey, (SealRecord, SealRecord)>>,
}

type EnteredKey = (usize, Vec<u8>, i32, u64);

fn proto_key(proto: &SealRecordProto) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    proto.owner.hash(&mut hasher);
    proto.kind.hash(&mut hasher);
    if let Some(origin) = &proto.origin {
        origin.envelope.hash(&mut hasher);
        origin.signers.hash(&mut hasher);
        origin.phlo_price.hash(&mut hasher);
        origin.phlo_limit.hash(&mut hasher);
    }
    hasher.finish()
}

impl SealTable {
    fn decode(&self, proto: &SealRecordProto) -> Result<SealRecord, RevStackError> {
        let key = proto_key(proto);
        if let Ok(decoded) = self.decoded.read() {
            if let Some(hit) = decoded
                .get(&key)
                .and_then(|bucket| bucket.iter().find(|(stored, _)| stored == proto))
            {
                return hit.1.clone();
            }
        }
        let result = SealRecord::decode(proto);
        if let Ok(mut decoded) = self.decoded.write() {
            if decoded.len() < TABLE_CAPACITY {
                let bucket = decoded.entry(key).or_default();
                if !bucket.iter().any(|(stored, _)| stored == proto) {
                    bucket.push((proto.clone(), result.clone()));
                }
            }
        }
        result
    }

    fn body_facts(
        &self,
        id: &[u8],
        record: &SealRecord,
        compute: impl FnOnce() -> BodyFacts,
    ) -> BodyFacts {
        if let Ok(facts) = self.facts.read() {
            if let Some((_, hit)) = facts.get(id).filter(|(of, _)| of == record) {
                return hit.clone();
            }
        }
        let computed = compute();
        if let Ok(mut facts) = self.facts.write() {
            if facts.len() < TABLE_CAPACITY {
                facts.insert(id.to_vec(), (record.clone(), computed.clone()));
            }
        }
        computed
    }

    fn entered(&self, key: &EnteredKey) -> Option<SealRecord> {
        self.entered
            .read()
            .ok()?
            .get(key)
            .map(|(_, entered)| entered.clone())
    }

    fn enter(&self, key: EnteredKey, from: &SealRecord, entered: &SealRecord) {
        if let Ok(mut map) = self.entered.write() {
            if map.len() < TABLE_CAPACITY {
                // The key names `from` by address, so the entry keeps it alive.
                map.insert(key, (from.clone(), entered.clone()));
            }
        }
    }
}

pub use crate::rust::interpreter::accounting::membrane::{Funding, MembraneMeter};

tokio::task_local! {
    static SEAL: Option<SealRecord>;
    static FUNDING: Option<Arc<MembraneMeter>>;
    static TABLE: Option<Arc<SealTable>>;
}

fn table() -> Option<Arc<SealTable>> { TABLE.try_with(Clone::clone).ok().flatten() }

// A plain scope, not an async block: an async block that awaits the future it
// captured holds that future twice, which would double every spawned task.
fn keep_table<F: Future>(future: F) -> impl Future<Output = F::Output> {
    TABLE.scope(table(), future)
}

/// The owners a continuation body names and the owner of its own seal,
/// computed once per run for each stored continuation when a table is in
/// scope.
pub fn body_facts(id: &[u8], body: Option<&models::rhoapi::Par>, record: &SealRecord) -> BodyFacts {
    let compute = || {
        (
            body.map(super::region::resolved_owners).unwrap_or_default(),
            crate::rust::interpreter::reduce::own_seal_owner(body, record),
        )
    };
    match table() {
        Some(table) => table.body_facts(id, record, compute),
        None => compute(),
    }
}

fn entered_key(from: &SealRecord, signers: &[u8], kind: i32, phlo_limit: u64) -> EnteredKey {
    (
        Arc::as_ptr(&from.0) as usize,
        signers.to_vec(),
        kind,
        phlo_limit,
    )
}

/// The record that a signature naming only signers by index entered from
/// `from` earlier in this run, if a table is in scope and holds it.
pub(crate) fn entered(
    from: &SealRecord,
    signers: &[u8],
    kind: i32,
    phlo_limit: u64,
) -> Option<SealRecord> {
    table()?.entered(&entered_key(from, signers, kind, phlo_limit))
}

/// Remembers, for this run, the record such a signature entered from `from`
/// once the full check has admitted it.
pub(crate) fn remember_entered(
    from: &SealRecord,
    signers: &[u8],
    kind: i32,
    phlo_limit: u64,
    entered: &SealRecord,
) {
    if let Some(table) = table() {
        table.enter(entered_key(from, signers, kind, phlo_limit), from, entered);
    }
}

pub fn meter() -> Option<Arc<MembraneMeter>> { FUNDING.try_with(Clone::clone).ok().flatten() }

pub(crate) fn comm_records(
    continuation: &TaggedContinuation,
    data: impl IntoIterator<Item = Option<SealRecordProto>>,
) -> Option<(Option<SealRecord>, Vec<SealRecord>)> {
    let receive = of_continuation(continuation).ok()?;
    let sends = data
        .into_iter()
        .flatten()
        .map(|proto| SealRecord::from_proto(&proto).ok())
        .collect::<Option<Vec<_>>>()?;
    Some((receive, sends))
}

pub fn holds_comm(
    meter: &MembraneMeter,
    continuation: &TaggedContinuation,
    data: impl IntoIterator<Item = Option<SealRecordProto>>,
    channels: usize,
) -> bool {
    match comm_records(continuation, data) {
        Some((receive, sends)) => {
            let named = receive
                .as_ref()
                .filter(|r| meter.gates(r))
                .map(|r| firing_owners(continuation, r))
                .unwrap_or_default();
            meter.hold(&meter.comm_needs(
                receive.as_ref().map(|r| (r, named.as_slice())),
                &sends,
                channels,
            ))
        }
        None => false,
    }
}

pub fn firing_owners(continuation: &TaggedContinuation, record: &SealRecord) -> Vec<WalletOwner> {
    use models::rhoapi::tagged_continuation::TaggedCont;
    let (mut named, own) = match &continuation.tagged_cont {
        Some(TaggedCont::ParBody(body)) => {
            body_facts(&body.random_state, body.body.as_ref(), record)
        }
        _ => (Vec::new(), None),
    };
    named.extend(own);
    named
}

pub fn admits_comm(
    continuation: &TaggedContinuation,
    matched: &[models::rhoapi::ListParWithRandom],
) -> bool {
    let _span = super::super::membrane::AttributionSpan::start();
    let Some(meter) = meter() else {
        return true;
    };
    if meter.is_replay() {
        return true;
    }
    holds_comm(
        &meter,
        continuation,
        matched.iter().map(|datum| datum.seal.clone()),
        matched.len(),
    )
}

pub(crate) async fn funded_by<F: Future>(
    meter: Option<Arc<MembraneMeter>>,
    future: F,
) -> F::Output {
    FUNDING
        .scope(
            meter,
            TABLE.scope(Some(Arc::new(SealTable::default())), future),
        )
        .await
}

pub(crate) fn keep_funding<F: Future>(future: F) -> impl Future<Output = F::Output> {
    FUNDING.scope(meter(), keep_table(future))
}

pub fn current() -> Option<SealRecord> { SEAL.try_with(Clone::clone).ok().flatten() }

pub fn current_owner() -> Option<WalletOwner> { current().map(|record| record.owner.clone()) }

pub fn of_continuation(
    continuation: &TaggedContinuation,
) -> Result<Option<SealRecord>, RevStackError> {
    continuation
        .seal
        .as_ref()
        .map(SealRecord::from_proto)
        .transpose()
}

pub fn purse_of(owner: &WalletOwner) -> Vec<WalletOwner> {
    match owner {
        WalletOwner::Compound(components) => components.clone(),
        single => vec![single.clone()],
    }
}

pub(crate) async fn within<F: Future>(record: Option<SealRecord>, future: F) -> F::Output {
    SEAL.scope(record, future).await
}

pub(crate) fn within_now<R>(record: Option<SealRecord>, f: impl FnOnce() -> R) -> R {
    SEAL.sync_scope(record, f)
}

pub(crate) fn inherit<F: Future>(future: F) -> impl Future<Output = F::Output> {
    SEAL.scope(
        current(),
        keep_funding(crate::rust::interpreter::accounting::membrane::inherit_firing(future)),
    )
}

const KIND_DEPLOYMENT: i32 = 1;
const KIND_SIGNED: i32 = 2;
const KIND_PROCESS: i32 = 3;

impl SealKind {
    fn tag(self) -> i32 {
        match self {
            SealKind::Deployment => KIND_DEPLOYMENT,
            SealKind::Signed => KIND_SIGNED,
            SealKind::Process => KIND_PROCESS,
        }
    }

    pub(crate) fn from_tag(tag: i32) -> Option<Self> {
        match tag {
            KIND_DEPLOYMENT => Some(SealKind::Deployment),
            KIND_SIGNED => Some(SealKind::Signed),
            KIND_PROCESS => Some(SealKind::Process),
            _ => None,
        }
    }
}

impl SealRecord {
    pub fn new(owner: WalletOwner, kind: SealKind, origin: Origin) -> Self {
        SealRecord(Arc::new(SealInner {
            data: SealData {
                owner,
                kind,
                origin,
            },
            proto: OnceLock::new(),
            digest: OnceLock::new(),
            surface: OnceLock::new(),
        }))
    }

    pub(crate) fn deployment(owner: WalletOwner, origin: Origin) -> Self {
        SealRecord::new(owner, SealKind::Deployment, origin)
    }

    pub(crate) fn enter(&self, owner: WalletOwner, kind: SealKind) -> Self {
        SealRecord::new(owner, kind, self.origin.clone())
    }

    /// The digest of this record's origin, computed once.
    pub fn origin_digest(&self) -> &[u8] { self.0.digest.get_or_init(|| self.origin.digest()) }

    /// This record's ledger surface, built once.
    pub fn surface(&self) -> &Arc<Surface> {
        self.0.surface.get_or_init(|| {
            Arc::new(Surface {
                owner: self.owner.canonical_bytes(),
                envelope: self.origin.envelope.clone(),
                phlo_price: self.origin.phlo_price,
            })
        })
    }

    pub fn purse(&self) -> Vec<WalletOwner> { purse_of(&self.owner) }

    pub fn price(&self) -> u64 { self.origin.phlo_price }

    pub fn shares_membrane(&self, other: &SealRecord) -> bool {
        self.owner == other.owner && self.origin.same_envelope(&other.origin)
    }

    pub(crate) fn with_limit(self, phlo_limit: u64) -> Self {
        if self.origin.phlo_limit == phlo_limit {
            return self;
        }
        SealRecord::new(self.owner.clone(), self.kind, Origin {
            phlo_limit,
            ..self.origin.clone()
        })
    }

    /// This record's stored form, encoded once.
    pub fn to_proto(&self) -> SealRecordProto { self.0.proto.get_or_init(|| self.encode()).clone() }

    fn encode(&self) -> SealRecordProto {
        SealRecordProto {
            owner: self.owner.canonical_bytes(),
            kind: self.kind.tag(),
            origin: Some(SealOrigin {
                envelope: self.origin.envelope.clone(),
                signers: self
                    .origin
                    .signers
                    .iter()
                    .map(WalletOwner::canonical_bytes)
                    .collect(),
                phlo_price: self.origin.phlo_price,
                phlo_limit: self.origin.phlo_limit,
            }),
        }
    }

    /// The record a stored form names. With a table in scope each distinct
    /// stored form is decoded once per run; a refusal is remembered too.
    pub fn from_proto(proto: &SealRecordProto) -> Result<Self, RevStackError> {
        match table() {
            Some(table) => table.decode(proto),
            None => Self::decode(proto),
        }
    }

    fn decode(proto: &SealRecordProto) -> Result<Self, RevStackError> {
        let corrupt = |what: &str| RevStackError::CorruptWallet(format!("a seal record {what}"));
        let owner = WalletOwner::from_canonical_bytes(&proto.owner)
            .ok_or_else(|| corrupt("names no owner"))?;
        let kind = SealKind::from_tag(proto.kind).ok_or_else(|| corrupt("has no kind"))?;
        let origin = proto
            .origin
            .as_ref()
            .ok_or_else(|| corrupt("has no origin"))?;
        let signers = origin
            .signers
            .iter()
            .map(|bytes| WalletOwner::from_canonical_bytes(bytes))
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| corrupt("names a signer that is no owner"))?;
        Ok(SealRecord::new(owner, kind, Origin {
            envelope: origin.envelope.clone(),
            signers,
            phlo_price: origin.phlo_price,
            phlo_limit: origin.phlo_limit,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(owner: u8, kind: SealKind) -> SealRecord {
        SealRecord::new(WalletOwner::Unforgeable(vec![owner; 32]), kind, Origin {
            envelope: vec![9; 64],
            signers: vec![
                WalletOwner::Unforgeable(vec![1; 32]),
                WalletOwner::Unforgeable(vec![2; 32]),
            ],
            phlo_price: 3,
            phlo_limit: 11,
        })
    }

    fn priced(r: &SealRecord, phlo_price: u64) -> SealRecord {
        SealRecord::new(r.owner.clone(), r.kind, Origin {
            phlo_price,
            ..r.origin.clone()
        })
    }

    #[test]
    fn a_record_round_trips_through_its_proto() {
        for kind in [SealKind::Deployment, SealKind::Signed, SealKind::Process] {
            let r = record(5, kind);
            assert_eq!(SealRecord::from_proto(&r.to_proto()), Ok(r));
        }
        let mut bad = record(5, SealKind::Signed).to_proto();
        bad.kind = 0;
        assert!(SealRecord::from_proto(&bad).is_err());
        let mut bad = record(5, SealKind::Signed).to_proto();
        bad.origin = None;
        assert!(SealRecord::from_proto(&bad).is_err());
    }

    #[test]
    fn the_purse_is_the_owners_wallet_and_the_price_is_the_origins() {
        let r = record(5, SealKind::Signed);
        assert_eq!(r.purse(), vec![WalletOwner::Unforgeable(vec![5; 32])]);
        assert_eq!(r.price(), 3);
        let pair = vec![
            WalletOwner::Unforgeable(vec![1; 32]),
            WalletOwner::Unforgeable(vec![2; 32]),
        ];
        let joint = r.enter(WalletOwner::Compound(pair.clone()), SealKind::Process);
        assert_eq!(joint.purse(), pair);
        assert_eq!(joint.price(), 3);
        let dearer = priced(&r, 4);
        assert_eq!(dearer.purse(), r.purse());
        assert_eq!(dearer.price(), 4);
    }

    #[test]
    fn a_membrane_is_one_owner_under_one_origin() {
        let r = record(5, SealKind::Deployment);
        assert!(r.shares_membrane(&r.enter(r.owner.clone(), SealKind::Signed)));
        assert!(!r.shares_membrane(&record(6, SealKind::Deployment)));
        let elsewhere = SealRecord::new(r.owner.clone(), r.kind, Origin {
            envelope: vec![8; 64],
            ..r.origin.clone()
        });
        assert!(!r.shares_membrane(&elsewhere));
        let dearer = priced(&r, 4);
        assert!(!r.shares_membrane(&dearer));
    }

    #[tokio::test]
    async fn the_record_is_scoped_and_spawned_tasks_inherit_it() {
        assert_eq!(current(), None);
        let outer = record(5, SealKind::Deployment);
        let inner = outer.enter(WalletOwner::Unforgeable(vec![6; 32]), SealKind::Signed);
        let seen = within(Some(outer.clone()), async {
            let before = current();
            let nested = within(Some(inner.clone()), async { current() }).await;
            let cleared = within(None, async { current() }).await;
            let spawned = tokio::spawn(inherit(async { current() })).await.unwrap();
            let bare = tokio::spawn(async { current() }).await.unwrap();
            (before, nested, cleared, spawned, bare, current())
        })
        .await;
        assert_eq!(
            seen,
            (
                Some(outer.clone()),
                Some(inner.clone()),
                None,
                Some(outer.clone()),
                None,
                Some(outer)
            )
        );
        assert_eq!(inner.origin.phlo_price, 3);
        assert_eq!(current(), None);
    }

    fn address_record() -> SealRecord {
        let owner = WalletOwner::from_public_key(&crypto::rust::public_key::PublicKey::from_bytes(
            &[7u8; 65],
        ))
        .expect("an owner");
        SealRecord::new(owner.clone(), SealKind::Signed, Origin {
            envelope: vec![9; 64],
            signers: vec![owner, WalletOwner::Unforgeable(vec![2; 32])],
            phlo_price: 3,
            phlo_limit: 11,
        })
    }

    #[test]
    fn a_record_computes_its_stored_form_digest_and_surface_once_and_rightly() {
        let r = address_record();
        assert_eq!(r.to_proto(), r.encode());
        assert_eq!(r.to_proto(), r.to_proto());
        assert_eq!(r.origin_digest(), r.origin.digest().as_slice());
        assert_eq!(r.surface().owner, r.owner.canonical_bytes());
        assert_eq!(r.surface().envelope, r.origin.envelope);
        assert_eq!(r.surface().phlo_price, 3);
        assert!(Arc::ptr_eq(r.surface(), r.clone().surface()));
        let same = r.clone().with_limit(11);
        assert!(Arc::ptr_eq(&same.0, &r.0));
        let other = r.clone().with_limit(12);
        assert_eq!(other.origin.phlo_limit, 12);
        assert_eq!(other.owner, r.owner);
        assert_eq!(other.origin_digest(), r.origin_digest());
        assert_ne!(other, r);
    }

    #[tokio::test]
    async fn a_table_decodes_each_stored_form_once_and_as_the_plain_decode_does() {
        let protos: Vec<SealRecordProto> = [record(5, SealKind::Process), address_record()]
            .iter()
            .flat_map(|r| {
                let good = r.to_proto();
                let mut forms = vec![good.clone()];
                // every single-byte change to the owner and to the first signer
                for at in 0..good.owner.len() {
                    let mut bad = good.clone();
                    bad.owner[at] ^= 0x01;
                    forms.push(bad);
                }
                let signer = good.origin.as_ref().unwrap().signers[0].clone();
                for at in 0..signer.len() {
                    let mut bad = good.clone();
                    bad.origin.as_mut().unwrap().signers[0][at] ^= 0x01;
                    forms.push(bad);
                }
                let mut bad = good.clone();
                bad.kind = 0;
                forms.push(bad);
                let mut bad = good.clone();
                bad.origin = None;
                forms.push(bad);
                let mut bad = good.clone();
                bad.owner.push(0);
                forms.push(bad);
                forms
            })
            .collect();
        assert!(protos.iter().any(|p| SealRecord::decode(p).is_err()));
        funded_by(None, async {
            for proto in &protos {
                let plain = SealRecord::decode(proto);
                let first = SealRecord::from_proto(proto);
                let again = SealRecord::from_proto(proto);
                assert_eq!(first, plain);
                assert_eq!(again, plain);
                if let (Ok(a), Ok(b)) = (&first, &again) {
                    assert!(Arc::ptr_eq(&a.0, &b.0), "a second decode shares the first");
                }
            }
        })
        .await;
    }

    #[tokio::test]
    async fn a_table_lasts_one_run_and_spawned_tasks_share_it() {
        let proto = record(5, SealKind::Process).to_proto();
        let outside = SealRecord::from_proto(&proto).unwrap();
        let p = proto.clone();
        let (first, spawned, kept) = funded_by(None, async move {
            let first = SealRecord::from_proto(&p).unwrap();
            let q = p.clone();
            let spawned = tokio::spawn(inherit(async move { SealRecord::from_proto(&q).unwrap() }))
                .await
                .unwrap();
            let q = p.clone();
            let kept = tokio::spawn(keep_funding(
                async move { SealRecord::from_proto(&q).unwrap() },
            ))
            .await
            .unwrap();
            (first, spawned, kept)
        })
        .await;
        assert!(Arc::ptr_eq(&first.0, &spawned.0));
        assert!(Arc::ptr_eq(&first.0, &kept.0));
        let p = proto.clone();
        let next = funded_by(None, async move { SealRecord::from_proto(&p).unwrap() }).await;
        assert_eq!(next, first);
        assert!(!Arc::ptr_eq(&next.0, &first.0), "a new run decodes afresh");
        assert!(!Arc::ptr_eq(&outside.0, &first.0));
        let bare = SealRecord::from_proto(&proto).unwrap();
        assert!(
            !Arc::ptr_eq(&bare.0, &outside.0),
            "without a table nothing is shared"
        );
    }

    #[tokio::test]
    async fn carrying_the_table_to_a_task_does_not_copy_the_tasks_future() {
        use crate::rust::interpreter::accounting::membrane::inherit_firing;
        async fn work(payload: [u8; 4096]) -> u8 {
            tokio::task::yield_now().await;
            payload[0]
        }
        let bare = std::mem::size_of_val(&work([0; 4096]));
        let funded = std::mem::size_of_val(&FUNDING.scope(meter(), work([0; 4096])));
        let kept = std::mem::size_of_val(&keep_funding(work([0; 4096])));
        assert!(funded >= bare);
        assert!(
            kept <= funded + 64,
            "the table grew a {funded}-byte funded future to {kept}"
        );
        // `inherit` as it was before the table, against `inherit` with it.
        let before = std::mem::size_of_val(&SEAL.scope(
            current(),
            FUNDING.scope(meter(), inherit_firing(work([0; 4096]))),
        ));
        let inherited = std::mem::size_of_val(&inherit(work([0; 4096])));
        assert!(
            inherited <= before + 64,
            "the table grew a {before}-byte inherited future to {inherited}"
        );
    }

    #[test]
    fn a_table_computes_body_facts_once_per_continuation_and_record() {
        let table = SealTable::default();
        let (alice, bob) = (record(5, SealKind::Process), record(6, SealKind::Process));
        let calls = std::cell::Cell::new(0);
        let facts = |owner: u8| {
            calls.set(calls.get() + 1);
            (vec![WalletOwner::Unforgeable(vec![owner; 32])], None)
        };
        let first = table.body_facts(b"k", &alice, || facts(1));
        assert_eq!(table.body_facts(b"k", &alice, || facts(2)), first);
        assert_eq!(calls.get(), 1);
        // another record under the same continuation is not served the first's facts
        let other = table.body_facts(b"k", &bob, || facts(3));
        assert_ne!(other, first);
        assert_eq!(table.body_facts(b"j", &alice, || facts(4)).0, vec![
            WalletOwner::Unforgeable(vec![4; 32])
        ]);
        assert_eq!(calls.get(), 3);
    }

    #[tokio::test]
    async fn an_entered_record_is_remembered_for_its_run_record_signers_kind_and_limit() {
        let from = record(5, SealKind::Deployment);
        let into = from.enter(WalletOwner::Unforgeable(vec![1; 32]), SealKind::Signed);
        assert_eq!(entered(&from, &[0], 2, 7), None);
        remember_entered(&from, &[0], 2, 7, &into);
        assert_eq!(
            entered(&from, &[0], 2, 7),
            None,
            "without a table nothing is remembered"
        );
        let (f, i) = (from.clone(), into.clone());
        funded_by(None, async move {
            assert_eq!(entered(&f, &[0], 2, 7), None);
            remember_entered(&f, &[0], 2, 7, &i);
            assert_eq!(entered(&f, &[0], 2, 7), Some(i.clone()));
            assert_eq!(entered(&f, &[1], 2, 7), None);
            assert_eq!(entered(&f, &[0], 3, 7), None);
            assert_eq!(entered(&f, &[0], 2, 8), None);
            // an equal record that is not the same shared record misses
            let twin = f.enter(f.owner.clone(), f.kind);
            assert_eq!(twin, f);
            assert_eq!(entered(&twin, &[0], 2, 7), None);
        })
        .await;
        let f = from.clone();
        funded_by(
            None,
            async move { assert_eq!(entered(&f, &[0], 2, 7), None) },
        )
        .await;
    }

    struct Only(u8);

    impl Funding for Only {
        fn gates(&self, _record: &SealRecord) -> bool { true }

        fn limit(
            &self,
            wallet: &WalletOwner,
        ) -> crate::rust::interpreter::accounting::rev_stack::RevAmount {
            if *wallet == WalletOwner::Unforgeable(vec![self.0; 32]) {
                1_000u64.into()
            } else {
                0u64.into()
            }
        }
    }

    fn only(n: u8) -> Option<Arc<MembraneMeter>> { Some(MembraneMeter::play(Arc::new(Only(n)))) }

    fn admits(continuation: &TaggedContinuation) -> bool { admits_comm(continuation, &[]) }

    #[tokio::test]
    async fn the_meter_is_scoped_and_spawned_tasks_keep_it() {
        let stored = |r: &SealRecord| TaggedContinuation {
            seal: Some(r.to_proto()),
            ..TaggedContinuation::default()
        };
        let poor = stored(&record(5, SealKind::Process));
        let rich = stored(&record(7, SealKind::Process));
        assert!(admits(&poor));
        let seen = funded_by(only(7), async {
            let here = (admits(&poor), admits(&rich));
            let p = poor.clone();
            let inherited = tokio::spawn(inherit(async move { admits(&p) }))
                .await
                .unwrap();
            let p = poor.clone();
            let kept = tokio::spawn(keep_funding(async move { admits(&p) }))
                .await
                .unwrap();
            let p = poor.clone();
            let bare = tokio::spawn(async move { admits(&p) }).await.unwrap();
            (
                here,
                inherited,
                kept,
                bare,
                admits(&TaggedContinuation::default()),
            )
        })
        .await;
        assert_eq!(seen, ((false, true), false, false, true, true));
    }

    #[tokio::test]
    async fn a_charge_made_for_another_record_sees_that_record_only_while_it_runs() {
        let running = record(5, SealKind::Deployment);
        let payer = record(7, SealKind::Signed);
        let seen = within(Some(running.clone()), async {
            let during = within_now(Some(payer.clone()), current);
            let cleared = within_now(None, current);
            (during, cleared, current())
        })
        .await;
        assert_eq!(seen, (Some(payer), None, Some(running)));
    }
}
