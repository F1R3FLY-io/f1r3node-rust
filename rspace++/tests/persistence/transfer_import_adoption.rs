use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::PermissionsExt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use super::checkpoint_wal::fixture as checkpoint_source_fixture;
use super::durable_publication::install_checkpoint_image;
use super::durable_recovery::{checkpoint_image_for_profile, limits as store_limits};
use super::durable_rspace_authority::{
    Profile, Store, fixture, minimal_publication_limits, poll_checkpoint_with, publication_limits,
    store_files,
};
use super::owner_cross_base_checkpoint::{
    Contents, Step, Trial, View, apply_all, panic_text, read_contents, view_limits,
};
use super::support::{
    PersistenceTrialDir, TEST_SEMANTIC_PROFILE_ID, TestSemanticProfile, empty_roots, encode,
    trial_scratch,
};
use crate::rspace::errors::RootError;
use crate::rspace::hashing::stable_hash_provider::{StableHashSerialize, hash, hash_from_slice};
use crate::rspace::history::history_reader::HistoryReaderBase;
use crate::rspace::hot_store::{DurableHotStoreBootstrapLimits, HotStoreInstances};
use crate::rspace::persistence::checkpoint::{
    CheckpointObjectInventoryV1, GenerationCheckpointDescriptorV1, OrderedObjectInventoryBuilderV1,
};
use crate::rspace::persistence::checksum::crc32c;
use crate::rspace::persistence::closure::RetainedUnionClosureReportV1;
use crate::rspace::persistence::difference::StateDifferenceLimits;
use crate::rspace::persistence::durable::journal_owner_hooks::{self, JournalOwnerHookPoint};
use crate::rspace::persistence::durable::{
    AdoptionModeV1, DurableAdmissionLimitsV1, DurableImportSessionV1, DurablePublishedCoreV1,
    DurableRSpaceAuthorityV1, DurableRSpacePublicationLimitsV1, DurableRSpaceTransactionError,
    DurableStateRootV1, DurableViewReaderV1, JournalPublicationPhaseV1, PREIMAGE_FILE_NAME_V1,
    TransferBindingV1, TransferImportErrorV1, TransferPageLimitsV1, TransferPageViewV1,
    TransferStagingOutcomeV1, TrustedStateCeilingsV1, TrustedSuccessorPolicyV1,
    ViewCheckpointLimitsV1, recover_read_authority,
};
use crate::rspace::persistence::{
    CanonicalDagNode, CanonicalEncode, CanonicalFormatError, ClosureError, DurableAuthorityViewV1,
    LegacyHistoryRoot, LogPackDecodeLimits, ObjectDigest, ObjectRefV1, RetainedStateV1,
    RetentionManifestV1, SemanticProfile, SemanticStateManifestV1, SemanticStateManifestView,
    SemanticValidationLimits, StateVersionV1, StructuralValidationLimits,
};

type Owner = DurableRSpaceAuthorityV1<Profile>;
type PublishedCore = DurablePublishedCoreV1<Profile>;
type StoreFiles = BTreeMap<String, Vec<u8>>;
type StoreImage = BTreeMap<PathBuf, Option<Vec<u8>>>;
type Adoption = Result<DurableStateRootV1, String>;
type AdoptionOutcome =
    Result<(DurableStateRootV1, Option<TransferImportErrorV1>), DurableRSpaceTransactionError>;
type Sealing<S, Q> = Result<S, Box<(DurableImportSessionV1<Q>, TransferImportErrorV1)>>;

const STAGING: &str = "transfer-import.v1";
const MAX_PAGE_BYTES: u64 = 2048;
const MAX_PAGE_OBJECTS: u64 = 6;
const PAGE_HEADER_LEN: usize = 72;
const LENGTH_FIELD_LEN: usize = 8;
const CHECKSUM_LEN: usize = 8;
const CHANNEL_NAMES: [&str; 3] = ["a", "b", "c"];
const ORDERED_GROUPS: [&[&str]; 4] = [&["a"], &["a", "b"], &["b", "a"], &["c", "a", "b"]];
const INTERRUPTION: &str = "the owner task stops at an adoption hook point";
const OWNER_HOOK_POINTS: [JournalOwnerHookPoint; 7] = [
    JournalOwnerHookPoint::AfterCapture,
    JournalOwnerHookPoint::AfterPreparation,
    JournalOwnerHookPoint::BeforeSuccessorPin,
    JournalOwnerHookPoint::AfterSuccessorPin,
    JournalOwnerHookPoint::AfterAcknowledgement,
    JournalOwnerHookPoint::AfterPublishedCoreLoad,
    JournalOwnerHookPoint::BeforeViewInstallation,
];

const fn owner_hook_point_index(point: JournalOwnerHookPoint) -> usize {
    match point {
        JournalOwnerHookPoint::AfterCapture => 0,
        JournalOwnerHookPoint::AfterPreparation => 1,
        JournalOwnerHookPoint::BeforeSuccessorPin => 2,
        JournalOwnerHookPoint::AfterSuccessorPin => 3,
        JournalOwnerHookPoint::AfterAcknowledgement => 4,
        JournalOwnerHookPoint::AfterPublishedCoreLoad => 5,
        JournalOwnerHookPoint::BeforeViewInstallation => 6,
    }
}

const fn stop_at(point: JournalOwnerHookPoint) -> Option<(bool, JournalPublicationPhaseV1)> {
    match point {
        JournalOwnerHookPoint::AfterCapture | JournalOwnerHookPoint::AfterPreparation => {
            Some((false, JournalPublicationPhaseV1::Captured))
        }
        JournalOwnerHookPoint::BeforeSuccessorPin | JournalOwnerHookPoint::AfterSuccessorPin => {
            Some((true, JournalPublicationPhaseV1::AwaitingAck))
        }
        JournalOwnerHookPoint::AfterAcknowledgement => {
            Some((true, JournalPublicationPhaseV1::Invalidated))
        }
        JournalOwnerHookPoint::AfterPublishedCoreLoad |
        JournalOwnerHookPoint::BeforeViewInstallation => None,
    }
}

fn first_source() -> Vec<Step> {
    vec![
        Step::put("a", "v0"),
        Step::put("b", "v1"),
        Step::put("c", "v0"),
        Step::put("c", "v0"),
        Step::install(&["a"], "k1"),
        Step::install(&["a", "b"], "k0"),
        Step::install(&["b", "a"], "k0"),
        Step::install(&["c", "a", "b"], "k1"),
    ]
}

fn second_source() -> Vec<Step> {
    vec![
        Step::take("c", "v0"),
        Step::put("a", "v1"),
        Step::withdraw(&["a", "b"], "k0"),
        Step::install(&["a", "b"], "k1"),
        Step::install(&["c", "a", "b"], "k0"),
    ]
}

pub(super) struct ExportedState {
    manifest: ObjectRefV1,
    binding: TransferBindingV1,
    contents: Contents,
    pages: Vec<Vec<u8>>,
}

impl ExportedState {
    fn root(&self) -> DurableStateRootV1 { DurableStateRootV1::of_manifest(self.manifest) }
}

fn page_limits() -> TransferPageLimitsV1 {
    TransferPageLimitsV1::new(MAX_PAGE_BYTES, MAX_PAGE_OBJECTS)
        .expect("the test page limits admit at least one object")
}

fn recovered<Q: SemanticProfile>(store: &Path) -> DurableAuthorityViewV1<Q> {
    recover_read_authority::<Q>(
        store,
        store_limits(),
        LogPackDecodeLimits::UNBOUNDED,
        DurableAdmissionLimitsV1::UNBOUNDED,
    )
    .expect("restart-grade admission recovers the store")
}

fn exported<Q: SemanticProfile>(
    view: &DurableAuthorityViewV1<Q>,
    manifest: ObjectRefV1,
    contents: Contents,
) -> ExportedState {
    let limits = page_limits();
    let mut session = view
        .open_export(DurableStateRootV1::of_manifest(manifest), limits)
        .expect("open an export of a retained state");
    let binding = session.binding();
    let mut token = session.first_token();
    let mut pages = Vec::new();
    loop {
        let page = session
            .page(token)
            .expect("the export session serves the next position")
            .to_vec();
        let parsed = TransferPageViewV1::parse(&page, limits).expect("an exported page parses");
        let (count, next) = (parsed.object_count(), parsed.next_token());
        pages.push(page);
        match count {
            0 => {
                return ExportedState {
                    manifest,
                    binding,
                    contents,
                    pages,
                };
            }
            _ => token = next,
        }
    }
}

pub(super) fn exported_states(batches: &[Vec<Step>]) -> Vec<ExportedState> {
    let (scratch, hot, gate, mut owner) = fixture();
    let mut contents = Contents::default();
    let mut published = Vec::with_capacity(batches.len());
    for batch in batches {
        apply_all(&hot, &mut contents, batch);
        let state = poll_checkpoint_with(&mut owner, &gate, &hot, publication_limits())
            .expect("the source owner publishes each batch");
        published.push((state.manifest(), contents.clone()));
    }
    drop(owner);
    let view = recovered::<Profile>(scratch.path());
    published
        .into_iter()
        .map(|(manifest, contents)| exported(&view, manifest, contents))
        .collect()
}

fn reference_of(object: &[u8]) -> ObjectRefV1 {
    ObjectRefV1::new(
        ObjectDigest::of_canonical_bytes(object),
        u64::try_from(object.len()).expect("an object's length fits u64"),
    )
    .expect("a canonical object has a valid reference")
}

fn encoded<T: CanonicalEncode>(value: &T) -> (ObjectRefV1, Vec<u8>) {
    let bytes = encode(value);
    (reference_of(&bytes), bytes)
}

fn closure_of(state: &ExportedState) -> Vec<(ObjectRefV1, Vec<u8>)> {
    let limits = page_limits();
    let terminal = state
        .pages
        .last()
        .expect("a stream ends with its terminal page");
    let closure_len = TransferPageViewV1::parse(terminal, limits)
        .expect("an exported page parses")
        .position();
    let mut closure = Vec::with_capacity(
        usize::try_from(closure_len).expect("the object count of a closure fits usize"),
    );
    for page in &state.pages {
        closure.extend(
            TransferPageViewV1::parse(page, limits)
                .expect("an exported page parses")
                .objects()
                .map(|object| (reference_of(object), object.to_vec())),
        );
    }
    closure
}

fn store_of_current_state<Q: SemanticProfile>(
    closure: Vec<(ObjectRefV1, Vec<u8>)>,
    manifest: ObjectRefV1,
    prefix: &str,
) -> PersistenceTrialDir {
    let current_state = StateVersionV1::new(1, manifest);
    let current_bytes = closure
        .iter()
        .map(|(reference, _)| reference.encoded_len())
        .sum::<u64>();
    let current_objects =
        u64::try_from(closure.len()).expect("the object count of a closure fits u64");
    let retention = encoded(
        &RetentionManifestV1::new(
            RetainedStateV1::new(current_state, current_bytes)
                .expect("the current state claims its closure bytes"),
            Vec::new(),
        )
        .expect("the retention manifest of a current state alone is valid"),
    );
    let retention_reference = retention.0;
    let retained_union = RetainedUnionClosureReportV1 {
        distinct_objects: current_objects,
        canonical_bytes: current_bytes,
    };
    let mut objects = Vec::with_capacity(closure.len() + 1);
    objects.extend(closure);
    objects.push(retention);
    objects.sort_unstable_by_key(|(reference, _)| reference.digest());
    let data_bytes = objects
        .iter()
        .map(|(reference, _)| reference.encoded_len())
        .sum();
    let mut ordered = OrderedObjectInventoryBuilderV1::new(
        u64::try_from(objects.len()).expect("the object count fits u64"),
        data_bytes,
    );
    for (reference, _) in &objects {
        ordered
            .push(*reference)
            .expect("the objects are distinct and digest ordered");
    }
    let inventory = CheckpointObjectInventoryV1::from_test_ordered(
        retained_union,
        retention_reference,
        ordered.finish().expect("the inventory is complete"),
    )
    .expect("the inventory is the retained union plus its retention manifest");
    let mut source = checkpoint_source_fixture();
    source.descriptor = GenerationCheckpointDescriptorV1::from_test_inventory(
        Q::ID,
        current_state,
        retention_reference,
        current_objects,
        current_bytes,
        inventory,
    )
    .expect("the descriptor satisfies the V1 inventory rule");
    source.objects = objects;
    source.sort_objects_by_digest();
    let scratch = trial_scratch(prefix);
    install_checkpoint_image(scratch.path(), &checkpoint_image_for_profile::<Q>(source));
    scratch
}

fn foreign_profile_state(source: &ExportedState) -> ExportedState {
    let mut closure = closure_of(source);
    let position = closure
        .iter()
        .position(|(reference, _)| *reference == source.manifest)
        .expect("a stream carries the manifest of its binding");
    let (_, manifest_bytes) = closure.swap_remove(position);
    let state = SemanticStateManifestView::parse(&manifest_bytes)
        .expect("the root of a stream is its semantic manifest");
    let foreign = encoded(
        &SemanticStateManifestV1::new(
            state.schema_epoch(),
            TEST_SEMANTIC_PROFILE_ID,
            state.roots(),
            state.legacy_history_root(),
        )
        .expect("a manifest of the same roots under the test profile is valid"),
    );
    let manifest = foreign.0;
    closure.push(foreign);
    let scratch = store_of_current_state::<TestSemanticProfile>(
        closure,
        manifest,
        "transfer-import-adoption-foreign-",
    );
    let view = recovered::<TestSemanticProfile>(scratch.path());
    exported(&view, manifest, source.contents.clone())
}

fn encode_page(binding: TransferBindingV1, position: u64, objects: &[&[u8]]) -> Vec<u8> {
    let records = objects
        .iter()
        .map(|object| LENGTH_FIELD_LEN + object.len())
        .sum::<usize>();
    let mut page = Vec::with_capacity(PAGE_HEADER_LEN + records + CHECKSUM_LEN);
    page.extend_from_slice(&1_u64.to_le_bytes());
    page.extend_from_slice(binding.root_digest().as_bytes());
    page.extend_from_slice(binding.profile().as_bytes());
    page.extend_from_slice(&position.to_le_bytes());
    page.extend_from_slice(
        &u64::try_from(objects.len())
            .expect("a page's object count fits u64")
            .to_le_bytes(),
    );
    for object in objects {
        page.extend_from_slice(
            &u64::try_from(object.len())
                .expect("an object's length fits u64")
                .to_le_bytes(),
        );
        page.extend_from_slice(object);
    }
    let checksum = crc32c(&page);
    page.extend_from_slice(&u64::from(checksum).to_le_bytes());
    page
}

fn legacy_rooted_state(source: &ExportedState, legacy_root: LegacyHistoryRoot) -> ExportedState {
    let mut closure = closure_of(source);
    let (first, manifest_bytes) = closure
        .first()
        .cloned()
        .expect("a stream begins with the manifest of its binding");
    assert_eq!(first, source.manifest, "an export streams the manifest of its binding first");
    let state = SemanticStateManifestView::parse(&manifest_bytes)
        .expect("the root of a stream is its semantic manifest");
    let legacy = encoded(
        &SemanticStateManifestV1::new(
            state.schema_epoch(),
            state.profile_id(),
            state.roots(),
            Some(legacy_root),
        )
        .expect("a manifest of the same roots with a legacy-history root is valid"),
    );
    let manifest = legacy.0;
    closure[0] = legacy;
    let binding = TransferBindingV1::new(DurableStateRootV1::of_manifest(manifest), Profile::ID);
    let page_objects = usize::try_from(MAX_PAGE_OBJECTS).expect("the page object limit fits usize");
    let page_bytes = usize::try_from(MAX_PAGE_BYTES).expect("the page byte limit fits usize");
    let mut pages = Vec::with_capacity(closure.len() + 1);
    let mut position = 0_u64;
    let mut batch: Vec<&[u8]> = Vec::with_capacity(page_objects);
    let mut batch_len = PAGE_HEADER_LEN + CHECKSUM_LEN;
    for (_, object) in &closure {
        let record_len = LENGTH_FIELD_LEN + object.len();
        if batch.len() == page_objects || batch_len + record_len > page_bytes {
            pages.push(encode_page(binding, position, &batch));
            position += u64::try_from(batch.len()).expect("a page's object count fits u64");
            batch.clear();
            batch_len = PAGE_HEADER_LEN + CHECKSUM_LEN;
        }
        batch.push(object);
        batch_len += record_len;
    }
    pages.push(encode_page(binding, position, &batch));
    position += u64::try_from(batch.len()).expect("a page's object count fits u64");
    pages.push(encode_page(binding, position, &[]));
    ExportedState {
        manifest,
        binding,
        contents: source.contents.clone(),
        pages,
    }
}

fn unresolvable_refusal(result: &AdoptionOutcome) -> Option<String> {
    match result {
        Err(DurableRSpaceTransactionError::Root(RootError::UnknownRootError(text))) => {
            Some(text.clone())
        }
        Ok(_) | Err(_) => None,
    }
}

struct LegacyDestination {
    hot: Store,
    owner: Owner,
    scratch: PersistenceTrialDir,
}

fn legacy_destination(legacy_root: LegacyHistoryRoot) -> LegacyDestination {
    let empty = encoded(&CanonicalDagNode::empty());
    let manifest = encoded(
        &SemanticStateManifestV1::new(1, Profile::ID, empty_roots(empty.0), Some(legacy_root))
            .expect("a schema-one manifest with a legacy-history root is valid"),
    );
    let reference = manifest.0;
    let scratch = store_of_current_state::<Profile>(
        vec![empty, manifest],
        reference,
        "transfer-import-adoption-legacy-",
    );
    let view = recovered::<Profile>(scratch.path());
    let hot: Store = Arc::new(
        HotStoreInstances::create_from_durable(&view, DurableHotStoreBootstrapLimits::default())
            .expect("the hot store loads the empty current state"),
    );
    let owner = view.into_rspace_authority(&hot).unwrap_or_else(|failure| {
        panic!("the store of a legacy current state hands over its authority: {:?}", failure.1)
    });
    LegacyDestination {
        hot,
        owner,
        scratch,
    }
}

pub(super) fn staged<Q: SemanticProfile>(
    store: &Path,
    state: &ExportedState,
) -> DurableImportSessionV1<Q> {
    let mut session = DurableImportSessionV1::<Q>::begin_import(
        store,
        state.binding,
        page_limits(),
        StructuralValidationLimits::unbounded(),
    )
    .expect("an import of a retained state begins in the store directory of a live owner");
    for page in &state.pages {
        match session.stage_page(page) {
            Ok(TransferStagingOutcomeV1::Staged(_)) => {}
            Ok(TransferStagingOutcomeV1::Complete(_)) => return session,
            Err(error) => panic!("the importer stages every page of an honest stream: {error}"),
        }
    }
    panic!("an honest stream ends with its terminal page")
}

fn resumed<Q: SemanticProfile>(store: &Path, state: &ExportedState) -> DurableImportSessionV1<Q> {
    DurableImportSessionV1::<Q>::resume_import(
        store,
        state.binding,
        page_limits(),
        StructuralValidationLimits::unbounded(),
    )
    .expect("a complete staging that an adoption left behind resumes")
}

pub(super) fn sealed<S, Q: SemanticProfile>(sealing: Sealing<S, Q>) -> S {
    match sealing {
        Ok(sealed) => sealed,
        Err(refused) => {
            panic!("a completely staged honest stream is sealed, not refused: {}", refused.1)
        }
    }
}

fn adoption_of(result: AdoptionOutcome) -> Adoption {
    result
        .map(|(root, _)| root)
        .map_err(|refusal| format!("{refusal:?}"))
}

fn store_image(store: &Path) -> StoreImage {
    let mut image = StoreImage::new();
    let mut pending = vec![store.to_path_buf()];
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(&directory).expect("list a directory of the store") {
            let entry_path = entry.expect("read an entry of the store").path();
            let name = entry_path
                .strip_prefix(store)
                .expect("an entry of the store lies below it")
                .to_path_buf();
            match entry_path.is_dir() {
                true => {
                    image.insert(name, None);
                    pending.push(entry_path);
                }
                false => {
                    image.insert(
                        name,
                        Some(fs::read(&entry_path).expect("read a file of the store")),
                    );
                }
            }
        }
    }
    image
}

fn staging_left(store: &Path) -> bool { store.join(STAGING).exists() }

fn bound_probe(trial: &Trial, current: DurableStateRootV1, contents: Contents) -> View {
    let probe = trial.view(current, contents);
    probe
        .hot
        .bind_journal_authority(trial.slot())
        .expect("a probe of the current state binds to the owner's catalog slot");
    probe
}

pub(super) fn recovered_state(files: &StoreFiles) -> (DurableStateRootV1, u64) {
    let scratch = trial_scratch("transfer-import-adoption-recovered-");
    for (name, bytes) in files {
        let file = scratch.path().join(name);
        fs::write(&file, bytes).expect("write a store file of the image");
        fs::set_permissions(&file, fs::Permissions::from_mode(0o600))
            .expect("restrict a store file of the image to its owner");
    }
    let state = recovered::<Profile>(scratch.path()).state();
    (DurableStateRootV1::of_manifest(state.manifest()), state.generation())
}

fn group_of(names: &[&str]) -> Vec<String> { names.iter().map(|name| (*name).to_owned()).collect() }

fn channel_key(name: &str) -> [u8; 32] {
    hash(&name.to_owned())
        .0
        .try_into()
        .expect("a channel hash has 32 bytes")
}

fn bucket_key(group: &[String]) -> [u8; 32] {
    hash_from_slice(group)
        .0
        .try_into()
        .expect("a bucket key has 32 bytes")
}

#[derive(Debug, Default)]
struct PresentNames {
    channels: BTreeSet<String>,
    groups: BTreeSet<Vec<String>>,
}

fn present_names(core: &PublishedCore, root: DurableStateRootV1) -> PresentNames {
    let (resolved, handle) = core
        .read_handle(Some(root))
        .expect("a retained state takes a read handle");
    let reader = DurableViewReaderV1::new(handle, resolved.roots());
    let mut present = PresentNames::default();
    for names in ORDERED_GROUPS {
        let group = group_of(names);
        if !reader.get_continuations_canonical(&group).is_empty() {
            present.channels.extend(group.iter().cloned());
            present.groups.insert(group);
        }
    }
    for name in CHANNEL_NAMES {
        let channel = name.to_owned();
        if !reader.get_joins_canonical(&channel).is_empty() ||
            !reader.get_data_canonical(&channel).is_empty()
        {
            present.channels.insert(channel);
        }
    }
    present
}

fn assert_preimages_cover(core: &PublishedCore, present: &PresentNames, state: &str) {
    for channel in &present.channels {
        let Some(identity) = core
            .channel_preimage(&channel_key(channel.as_str()))
            .expect("a lookup through the published core of a live owner is answered")
        else {
            panic!("a channel of {state} has no preimage entry: {channel:?}");
        };
        assert_eq!(
            identity,
            channel.stable_hash_bytes(),
            "the preimage of a channel of {state} must be its identity bytes: {channel:?}"
        );
    }
    for group in &present.groups {
        let members: Vec<[u8; 32]> = group
            .iter()
            .map(|channel| channel_key(channel.as_str()))
            .collect();
        assert!(
            core.ordered_group_preimages(&bucket_key(group))
                .expect("a lookup through the published core of a live owner is answered")
                .contains(&members),
            "an ordered group of {state} has no preimage entry: {group:?}"
        );
    }
}

fn adopt_in_order(
    trial: &mut Trial,
    sources: &[ExportedState],
    retained: &mut Vec<(DurableStateRootV1, Contents)>,
    store: &str,
) {
    let generation = trial.slot().state().generation();
    for (adopted_before, source) in (0_u64..).zip(sources) {
        let import = sealed(
            staged::<Profile>(trial.path(), source).seal(SemanticValidationLimits::unbounded()),
        );
        let adopted = adoption_of(trial.owner.adopt_import(
            import,
            AdoptionModeV1::PreserveCurrent,
            view_limits(),
        ));
        assert_eq!(
            (
                adopted,
                trial.owner.current_root(),
                trial.slot().state().generation(),
                staging_left(trial.path()),
            ),
            (Ok(source.root()), source.root(), generation + adopted_before + 1, false),
            "an adoption into {store} must publish the binding root as the next generation and \
             remove its staging"
        );
        assert_eq!(
            read_contents(&trial.owner, source.root()),
            source.contents,
            "typed reads of the state adopted into {store} must equal those of its source"
        );
        let core = trial.owner.published_core();
        let present = present_names(&core, source.root());
        assert_eq!(
            (present.channels.len(), present.groups.len()),
            (CHANNEL_NAMES.len(), ORDERED_GROUPS.len()),
            "the adopted state names every channel and every ordered group of the test universe: \
             {present:?}"
        );
        assert_preimages_cover(&core, &present, &format!("the state adopted into {store}"));
        retained.push((source.root(), source.contents.clone()));
        for (root, contents) in retained.iter() {
            assert_eq!(
                read_contents(&trial.owner, *root),
                *contents,
                "every state of {store} retained before an adoption must stay retained and read \
                 as before: {root}"
            );
        }
    }
}

#[test]
fn an_adopted_state_is_retained_and_reads_equal_the_source() {
    let sources = exported_states(&[first_source(), second_source()]);
    let mut empty = Trial::open();
    let mut retained = empty.states.clone();
    adopt_in_order(&mut empty, &sources, &mut retained, "a store that holds only its genesis");
    let mut held = Trial::open();
    held.publish(&[Step::put("a", "v1"), Step::install(&["a", "b"], "k1")]);
    held.publish(&[Step::put("b", "v0"), Step::take("a", "v1")]);
    let mut retained = held.states.clone();
    adopt_in_order(&mut held, &sources, &mut retained, "a store that holds other states");
}

#[test]
fn only_a_sealed_import_of_the_binding_root_is_published() {
    let sources = exported_states(&[first_source()]);
    let source = &sources[0];
    let foreign = foreign_profile_state(source);
    assert!(
        foreign.binding.profile() == TEST_SEMANTIC_PROFILE_ID && foreign.root() != source.root(),
        "the foreign import binds the roots of the source state under the test profile"
    );

    let mut moved = Trial::open();
    moved.publish(&[Step::put("c", "v1")]);
    let import =
        sealed(staged::<Profile>(moved.path(), source).seal(SemanticValidationLimits::unbounded()));
    moved.publish(&[Step::put("b", "v0"), Step::install(&["a"], "k0")]);
    let (after_seal, after_seal_contents) = moved
        .states
        .last()
        .cloned()
        .expect("the trial records its current state");
    let generation = moved.slot().state().generation();
    let adopted = adoption_of(moved.owner.adopt_import(
        import,
        AdoptionModeV1::PreserveCurrent,
        view_limits(),
    ));
    let reached = moved.owner.current_root();
    assert!(
        reached == source.root(),
        "a state other than the binding root was published: {reached} instead of {}",
        source.root()
    );
    assert_eq!(
        (
            adopted,
            moved.slot().state().generation(),
            read_contents(&moved.owner, source.root()) == source.contents,
            read_contents(&moved.owner, after_seal) == after_seal_contents,
        ),
        (Ok(source.root()), generation + 1, true, true),
        "an import sealed before the current state moved must be published on the state that is \
         current when the owner is called, exactly at its binding root"
    );

    let generation = moved.slot().state().generation();
    let import = sealed(
        staged::<TestSemanticProfile>(moved.path(), &foreign)
            .seal(SemanticValidationLimits::unbounded()),
    );
    let image = store_image(moved.path());
    let refused = moved
        .owner
        .adopt_import(import, AdoptionModeV1::PreserveCurrent, view_limits());
    let reached = moved.owner.current_root();
    assert!(
        reached == source.root(),
        "a state other than the binding root was published: {reached} instead of {}",
        foreign.root()
    );
    assert!(
        matches!(
            &refused,
            Err(DurableRSpaceTransactionError::Inheritance { current, base })
                if current.profile_id() == Profile::ID &&
                    base.profile_id() == TEST_SEMANTIC_PROFILE_ID &&
                    current.schema_epoch() == base.schema_epoch() &&
                    current.legacy_history_root().is_none() &&
                    base.legacy_history_root().is_none()
        ),
        "a sealed import of another profile whose roots are those of the current state must be \
         refused as an inheritance mismatch: {refused:?}"
    );
    assert_eq!(
        (
            store_image(moved.path()) == image,
            moved.owner.pending_terminal(),
            moved.slot().state().generation(),
            staging_left(moved.path()),
        ),
        (true, None, generation, true),
        "the refusal of an import of another profile with the roots of the current state must \
         write nothing and leave its staging"
    );

    let mut other = Trial::open();
    other.publish(&[Step::put("c", "v1")]);
    let before = other.owner.current_root();
    let generation = other.slot().state().generation();
    let import = sealed(
        staged::<TestSemanticProfile>(other.path(), &foreign)
            .seal(SemanticValidationLimits::unbounded()),
    );
    let image = store_image(other.path());
    let refused = other
        .owner
        .adopt_import(import, AdoptionModeV1::PreserveCurrent, view_limits());
    let reached = other.owner.current_root();
    assert!(
        reached == before,
        "a state other than the binding root was published: {reached} instead of {}",
        foreign.root()
    );
    assert!(
        matches!(
            &refused,
            Err(DurableRSpaceTransactionError::Inheritance { current, base })
                if current.profile_id() == Profile::ID &&
                    base.profile_id() == TEST_SEMANTIC_PROFILE_ID &&
                    current.schema_epoch() == base.schema_epoch() &&
                    current.legacy_history_root().is_none() &&
                    base.legacy_history_root().is_none()
        ),
        "a sealed import of another profile must be refused as an inheritance mismatch: \
         {refused:?}"
    );
    assert_eq!(
        (
            store_image(other.path()) == image,
            other.owner.pending_terminal(),
            other.slot().state().generation(),
            staging_left(other.path()),
        ),
        (true, None, generation, true),
        "the refusal of an import of another profile must write nothing and leave its staging"
    );

    let legacy_root = LegacyHistoryRoot::from_array([0x33; 32]);
    let mut legacy = legacy_destination(legacy_root);
    let before = legacy.owner.current_root();
    let import = sealed(
        staged::<Profile>(legacy.scratch.path(), source)
            .seal(SemanticValidationLimits::unbounded()),
    );
    let image = store_image(legacy.scratch.path());
    let refused = legacy
        .owner
        .adopt_import(import, AdoptionModeV1::PreserveCurrent, view_limits());
    let reached = legacy.owner.current_root();
    assert!(
        reached == before,
        "a state other than the binding root was published: {reached} instead of {}",
        source.root()
    );
    assert!(
        matches!(
            &refused,
            Err(DurableRSpaceTransactionError::Inheritance { current, base })
                if current.legacy_history_root() == Some(legacy_root) &&
                    base.legacy_history_root().is_none() &&
                    current.profile_id() == base.profile_id() &&
                    current.schema_epoch() == base.schema_epoch()
        ),
        "a store whose current manifest carries a legacy-history root must refuse an import \
         without one as an inheritance mismatch: {refused:?}"
    );
    assert_eq!(
        (store_image(legacy.scratch.path()) == image, legacy.owner.phase(&legacy.hot)),
        (true, JournalPublicationPhaseV1::Ready),
        "the refusal of an import into a store of a legacy current state must write nothing and \
         leave no record pending"
    );

    let rooted = legacy_rooted_state(source, legacy_root);
    let mut inherited = legacy_destination(legacy_root);
    let before = inherited.owner.current_root();
    let import = sealed(
        staged::<Profile>(inherited.scratch.path(), &rooted)
            .seal(SemanticValidationLimits::unbounded()),
    );
    let image = store_image(inherited.scratch.path());
    let refused =
        inherited
            .owner
            .adopt_import(import, AdoptionModeV1::PreserveCurrent, view_limits());
    assert_eq!(
        (
            inherited.owner.current_root(),
            store_image(inherited.scratch.path()) == image,
            inherited.owner.phase(&inherited.hot),
            unresolvable_refusal(&refused),
        ),
        (
            before,
            true,
            JournalPublicationPhaseV1::Ready,
            Some(format!(
                "durable state root {} names a manifest with a legacy history provenance root",
                rooted.root()
            )),
        ),
        "an import whose manifest carries the legacy-history root of the current state must be \
         refused before any write, since the store cannot resolve the state it would publish: \
         {refused:?}"
    );
}

fn crash_and_adopt_again(
    source: &ExportedState,
    point: JournalOwnerHookPoint,
    committed: bool,
    phase: JournalPublicationPhaseV1,
    intervening: bool,
) {
    let mut trial = Trial::open();
    trial.publish(&[Step::put("c", "v1"), Step::install(&["a"], "k0")]);
    let (previous, previous_contents) = trial
        .states
        .last()
        .cloned()
        .expect("the trial records its current state");
    let generation = trial.slot().state().generation();
    let probe = bound_probe(&trial, previous, previous_contents.clone());
    let previous_files = store_files(trial.path());
    let import =
        sealed(staged::<Profile>(trial.path(), source).seal(SemanticValidationLimits::unbounded()));
    let crash_files: Rc<RefCell<Option<StoreFiles>>> = Rc::new(RefCell::new(None));
    let hook = journal_owner_hooks::arm(point, {
        let crash_files = Rc::clone(&crash_files);
        let directory = trial.path().to_path_buf();
        move || {
            crash_files.replace(Some(store_files(&directory)));
            panic!("{INTERRUPTION}");
        }
    });
    let interruption = match catch_unwind(AssertUnwindSafe(|| {
        adoption_of(trial.owner.adopt_import(
            import,
            AdoptionModeV1::PreserveCurrent,
            view_limits(),
        ))
    })) {
        Ok(completed) => format!("completed with {completed:?}"),
        Err(payload) => panic_text(payload.as_ref()).to_owned(),
    };
    drop(hook);
    let recovered = match committed {
        false => (previous, generation),
        true => (source.root(), generation + 1),
    };
    let crashed = crash_files.borrow_mut().take();
    assert_eq!(
        (
            interruption.as_str(),
            crashed.as_ref().map(recovered_state),
            crashed.as_ref().map(|files| *files == previous_files),
            trial.owner.phase(&probe.hot),
            trial
                .owner
                .pending_terminal()
                .map(|slot| slot.state().generation()),
            staging_left(trial.path()),
        ),
        (
            INTERRUPTION,
            Some(recovered),
            Some(!committed),
            phase,
            (phase == JournalPublicationPhaseV1::AwaitingAck).then_some(generation + 1),
            true,
        ),
        "the store files copied when an adoption stops at {point:?} must recover the previous \
         state, byte for byte the files before the call, or the binding root one generation \
         later, and the staging must stay"
    );

    let reconciled = trial
        .owner
        .reconcile(publication_limits())
        .map(|state| (DurableStateRootV1::of_manifest(state.manifest()), state.generation()))
        .map_err(|refusal| format!("{refusal:?}"));
    assert_eq!(
        (reconciled, trial.owner.pending_terminal(), trial.owner.current_root()),
        (Ok(recovered), None, recovered.0),
        "reconciliation after a stop at {point:?} must settle the adoption at the state that the \
         crash image recovers"
    );

    let mut expected_root = source.root();
    let mut expected_generation = generation + 1;
    if intervening {
        let contents = match committed {
            false => previous_contents,
            true => source.contents.clone(),
        };
        let mut view = trial.view(recovered.0, contents);
        apply_all(&view.hot, &mut view.contents, &[Step::put("a", "v1")]);
        let between = trial
            .checkpoint_with(view.base, &view.hot, view_limits())
            .expect("a view of the settled state publishes between the two adoptions")
            .root();
        expected_generation += 1;
        if committed {
            expected_root = between;
        }
    }

    let import = sealed(
        resumed::<Profile>(trial.path(), source).seal(SemanticValidationLimits::unbounded()),
    );
    let second = adoption_of(trial.owner.adopt_import(
        import,
        AdoptionModeV1::PreserveCurrent,
        view_limits(),
    ));
    assert_eq!(
        (
            second,
            trial.owner.current_root(),
            trial.slot().state().generation(),
            staging_left(trial.path()),
            read_contents(&trial.owner, source.root()) == source.contents,
        ),
        (Ok(source.root()), expected_root, expected_generation, false, true),
        "after a stop at {point:?} (a publication between the two calls: {intervening}), the \
         second adoption of the resumed and sealed staging must leave the binding root retained \
         and published once, and remove the staging"
    );
}

fn completes_without_passing(source: &ExportedState, point: JournalOwnerHookPoint) {
    let mut trial = Trial::open();
    trial.publish(&[Step::put("c", "v1")]);
    let generation = trial.slot().state().generation();
    let import =
        sealed(staged::<Profile>(trial.path(), source).seal(SemanticValidationLimits::unbounded()));
    let passed = Rc::new(Cell::new(false));
    let hook = journal_owner_hooks::arm(point, {
        let passed = Rc::clone(&passed);
        move || passed.set(true)
    });
    let adopted = adoption_of(trial.owner.adopt_import(
        import,
        AdoptionModeV1::PreserveCurrent,
        view_limits(),
    ));
    drop(hook);
    assert_eq!(
        (adopted, passed.get(), trial.slot().state().generation(), staging_left(trial.path())),
        (Ok(source.root()), false, generation + 1, false),
        "an adoption must publish its binding root without passing {point:?}"
    );
}

#[test]
fn adoption_is_idempotent_across_a_crash_at_each_owner_hook() {
    assert!(
        OWNER_HOOK_POINTS
            .iter()
            .enumerate()
            .all(|(index, point)| owner_hook_point_index(*point) == index),
        "the hook point list must hold every journal owner hook point once"
    );
    let sources = exported_states(&[first_source()]);
    let source = &sources[0];
    for point in OWNER_HOOK_POINTS {
        match stop_at(point) {
            Some((committed, phase)) => {
                for intervening in [false, true] {
                    crash_and_adopt_again(source, point, committed, phase, intervening);
                }
            }
            None => completes_without_passing(source, point),
        }
    }
}

fn limit_refusal(result: &AdoptionOutcome) -> String {
    match result {
        Err(DurableRSpaceTransactionError::Adoption(ClosureError::Format(
            CanonicalFormatError::ResourceLimit { resource, .. },
        ))) => format!("the limit of the {resource}"),
        Err(DurableRSpaceTransactionError::Transaction(_)) => "the transaction limits".to_owned(),
        Err(DurableRSpaceTransactionError::Preparation(_)) => {
            "the trusted successor policy".to_owned()
        }
        other => format!("another outcome: {other:?}"),
    }
}

#[test]
fn a_difference_beyond_the_limits_is_refused_before_any_write() {
    let sources = exported_states(&[first_source()]);
    let source = &sources[0];
    let mut trial = Trial::open();
    trial.publish(&[Step::put("a", "v1")]);
    let (previous, previous_contents) = trial
        .states
        .last()
        .cloned()
        .expect("the trial records its current state");
    let generation = trial.slot().state().generation();
    let probe = bound_probe(&trial, previous, previous_contents);
    let preimages = trial.path().join(PREIMAGE_FILE_NAME_V1);
    let preimages_before = fs::read(&preimages).expect("read the store's preimage index");
    let cases = [
        (
            "a difference beyond its object reads",
            ViewCheckpointLimitsV1 {
                difference: StateDifferenceLimits {
                    max_object_reads: 2,
                    max_object_read_bytes: u64::MAX,
                },
                ..view_limits()
            },
            "the limit of the state difference object reads",
        ),
        (
            "a difference beyond its object read bytes",
            ViewCheckpointLimitsV1 {
                difference: StateDifferenceLimits {
                    max_object_reads: u64::MAX,
                    max_object_read_bytes: 64,
                },
                ..view_limits()
            },
            "the limit of the state difference object read bytes",
        ),
        (
            "a transaction beyond its limits",
            ViewCheckpointLimitsV1 {
                publication: DurableRSpacePublicationLimitsV1 {
                    transaction: minimal_publication_limits().transaction,
                    ..publication_limits()
                },
                ..view_limits()
            },
            "the transaction limits",
        ),
        (
            "a successor beyond the trusted state ceilings",
            ViewCheckpointLimitsV1 {
                publication: DurableRSpacePublicationLimitsV1 {
                    trusted: TrustedSuccessorPolicyV1 {
                        state: TrustedStateCeilingsV1 {
                            max_state_objects: 1,
                            ..TrustedStateCeilingsV1::UNBOUNDED
                        },
                        ..TrustedSuccessorPolicyV1::UNBOUNDED
                    },
                    ..publication_limits()
                },
                ..view_limits()
            },
            "the trusted successor policy",
        ),
    ];
    for (index, (case, limits, expected)) in cases.into_iter().enumerate() {
        let session = match index {
            0 => staged::<Profile>(trial.path(), source),
            _ => resumed::<Profile>(trial.path(), source),
        };
        let import = sealed(session.seal(SemanticValidationLimits::unbounded()));
        let image = store_image(trial.path());
        let refused = trial
            .owner
            .adopt_import(import, AdoptionModeV1::PreserveCurrent, limits);
        assert_eq!(
            (
                store_image(trial.path()) == image,
                trial.owner.current_root(),
                trial.owner.phase(&probe.hot),
                trial.owner.pending_terminal(),
                limit_refusal(&refused),
            ),
            (true, previous, JournalPublicationPhaseV1::Ready, None, expected.to_owned()),
            "{case} must be refused before any write, with no record left pending: {refused:?}"
        );
    }
    let import = sealed(
        resumed::<Profile>(trial.path(), source).seal(SemanticValidationLimits::unbounded()),
    );
    let adopted = adoption_of(trial.owner.adopt_import(
        import,
        AdoptionModeV1::PreserveCurrent,
        view_limits(),
    ));
    assert_eq!(
        (
            adopted,
            trial.slot().state().generation(),
            staging_left(trial.path()),
            fs::read(&preimages).expect("read the store's preimage index") != preimages_before,
        ),
        (Ok(source.root()), generation + 1, false, true),
        "the same staging, sealed again, must be adopted within the limits and record the \
         channels that are new to the store"
    );
}

#[test]
fn an_acknowledged_adoption_returns_the_published_state_beside_a_failed_staging_removal() {
    let sources = exported_states(&[first_source()]);
    let source = &sources[0];
    let mut trial = Trial::open();
    trial.publish(&[Step::put("c", "v1"), Step::install(&["a"], "k0")]);
    let generation = trial.slot().state().generation();
    let import =
        sealed(staged::<Profile>(trial.path(), source).seal(SemanticValidationLimits::unbounded()));
    let staging = trial.path().join(STAGING);
    let obstruction = staging.join("obstruction");
    let hook = journal_owner_hooks::arm(JournalOwnerHookPoint::AfterAcknowledgement, {
        let obstruction = obstruction.clone();
        move || {
            fs::write(&obstruction, b"an entry that the staging removal does not own")
                .expect("plant an entry in the import staging");
        }
    });
    let adopted = trial
        .owner
        .adopt_import(import, AdoptionModeV1::PreserveCurrent, view_limits());
    drop(hook);
    let reported = match &adopted {
        Ok((
            root,
            Some(TransferImportErrorV1::StagingDirectory {
                action,
                path,
                source: failure,
            }),
        )) => Some((*root, *action, path.clone(), failure.kind())),
        Ok(_) | Err(_) => None,
    };
    assert_eq!(
        (
            reported,
            obstruction.exists(),
            staging_left(trial.path()),
            trial.owner.current_root(),
            trial.owner.pending_terminal(),
            recovered_state(&store_files(trial.path())),
        ),
        (
            Some((source.root(), "remove", staging, ErrorKind::DirectoryNotEmpty)),
            true,
            true,
            source.root(),
            None,
            (source.root(), generation + 1),
        ),
        "an adoption that passes AfterAcknowledgement and then cannot remove its staging must \
         return the published state with the clean-up failure beside it: {adopted:?}"
    );
    assert_eq!(
        read_contents(&trial.owner, source.root()),
        source.contents,
        "typed reads of the state published by an adoption whose staging was not removed must \
         equal those of its source"
    );
}
