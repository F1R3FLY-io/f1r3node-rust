use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::Arc;

use super::durable_rspace_authority::Profile;
use super::durable_rspace_checkpoint::{
    CHANNELS, Contents, DurableStore, GROUPS, Observed, Operation, consume, durable_authority,
    expected, first_poll, hard_checkpoint, observe_root, open_view, owner_slot, produce,
    published_root, run,
};
use super::support::trial_scratch;
use crate::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use crate::rspace::hashing::stable_hash_provider::{hash, hash_from_slice};
use crate::rspace::history::durable_history_repository::{
    DAG_TRANSFER_PAGE_MAX_BYTES, DAG_TRANSFER_PAGE_MAX_OBJECTS, DurableRSpaceExporterV1,
};
use crate::rspace::persistence::durable::{
    DurableStateRootV1, TransferBindingV1, TransferImportErrorV1, TransferPageLimitsV1,
    TransferPageViewV1,
};
use crate::rspace::persistence::{
    CATALOG_IMAGE_LEN, CatalogAuthorityTokenV1, SemanticProfile, SemanticProfileId,
};
use crate::rspace::rspace::RSpace;
use crate::rspace::rspace_interface::ISpace;
use crate::rspace::shared::trie_exporter::{
    NodePath, Value, dag_transfer_cursor, parse_dag_transfer_cursor,
};
use crate::rspace::state::import_session::{
    StateImportActivation, StateImportError, StateImportPage, StateImportPageReceipt,
    StateImportPublication, StateImportPublicationMode, StateImportPublicationWitness,
    StateImportSession, StateImportSpec,
};
use crate::rspace::state::rspace_exporter::{
    RSpaceExporter, StateTransferFormat, StateTransferPage,
};
use crate::rspace::state::rspace_importer::RSpaceImporter;
use crate::rspace::state::rspace_state_authority::DurableOwnerSlotV1;

type Space = RSpace<String, String, String, String>;
type Slot = Arc<DurableOwnerSlotV1<Profile>>;
type ExportedPage = (NodePath, StateTransferPage);
type Item = (Blake2b256Hash, Value);

const TEST_CRC32C: crc::Crc<u32> = crc::Crc::<u32>::new(&crc::CRC_32_ISCSI);
const STAGING: &str = "transfer-import.v1";
const OBJECTS: &str = "objects.v1";
const FRONTIER: &str = "frontier.v1";
const CATALOG: &str = "catalog.v1";
const WRITER_LOCK: &str = "writer.lock.v1";
const DIGEST_LEN: usize = 32;
const POSITION_LEN: usize = 8;
const FRONTIER_ROOT_OFFSET: usize = 16;
const FRONTIER_POSITION_OFFSET: usize = 64;
const PAGE_PROFILE_OFFSET: usize = 40;
const PROFILE_LEN: usize = 16;
const CHECKSUM_LEN: usize = 8;
const FOREIGN_PROFILE: [u8; PROFILE_LEN] = [0xA5; PROFILE_LEN];
const ONE_OBJECT_PAGE_BYTES: u64 = 1 << 20;
const FOLLOWED_PAGE_BUDGET: usize = 4_096;
const LEGACY_PAGE_STAGED: &str = "a legacy page was staged by the durable importer";
const WRONG_CURSOR_STAGED: &str = "a page with a wrong advertised cursor was staged";

struct ImportingStore {
    view: Space,
    slot: Slot,
}

impl ImportingStore {
    fn open(directory: &Path) -> Self {
        let authority = durable_authority(directory);
        Self {
            view: open_view(&authority),
            slot: owner_slot(&authority),
        }
    }

    fn importer(&self) -> Arc<dyn RSpaceImporter> { self.view.get_history_repository().importer() }
}

#[derive(Debug, PartialEq, Eq)]
struct HashKeyedReads {
    data: Vec<Vec<Vec<u8>>>,
    joins: Vec<Vec<Vec<u8>>>,
    continuations: Vec<Vec<Vec<u8>>>,
}

impl HashKeyedReads {
    fn holds_every_kind(&self) -> bool {
        [&self.data, &self.joins, &self.continuations]
            .iter()
            .all(|kind| kind.iter().any(|records| !records.is_empty()))
    }
}

fn first_operations() -> [Operation; 5] {
    [
        produce("a", "v0"),
        produce("c", "v1"),
        consume(&["a", "b"], &["v1", "v1"], "k1"),
        consume(&["b", "c"], &["v0", "v0"], "k0"),
        produce("b", "v0"),
    ]
}

fn second_operations() -> [Operation; 2] { [produce("a", "v1"), consume(&["c"], &["v0"], "k1")] }

fn published_states(batches: &[&[Operation]]) -> (DurableStore, Vec<(Blake2b256Hash, Contents)>) {
    let source = DurableStore::open("transfer-trait-source-");
    let mut contents = Contents::default();
    let mut states = Vec::with_capacity(batches.len());
    for batch in batches {
        run(&source.view, &mut contents, batch);
        let root = hard_checkpoint(&source.view).root;
        assert_eq!(
            observe_root(&source.slot, &root),
            expected(&contents),
            "the source does not hold the state it published"
        );
        states.push((root, contents.clone()));
    }
    (source, states)
}

fn one_object_pages() -> TransferPageLimitsV1 {
    TransferPageLimitsV1::new(ONE_OBJECT_PAGE_BYTES, 1)
        .expect("one object fits a page of one mebibyte")
}

fn importer_page_limits() -> TransferPageLimitsV1 {
    TransferPageLimitsV1::new(DAG_TRANSFER_PAGE_MAX_BYTES, DAG_TRANSFER_PAGE_MAX_OBJECTS)
        .expect("the DAG transfer page limits admit at least one object")
}

fn exported_pages(exporter: &dyn RSpaceExporter, start: NodePath) -> Vec<ExportedPage> {
    let mut pages = Vec::with_capacity(16);
    let mut cursor = start;
    loop {
        assert!(pages.len() < FOLLOWED_PAGE_BUDGET, "the exported stream did not end");
        let page = exporter
            .get_transfer_page(&cursor)
            .unwrap_or_else(|refusal| {
                panic!("the source refused the page at {cursor:?}: {refusal:?}")
            });
        let (next, terminal) = (page.next_cursor.clone(), page.terminal);
        pages.push((cursor, page));
        match terminal {
            true => return pages,
            false => cursor = next,
        }
    }
}

fn exported_state(exporter: &dyn RSpaceExporter, root: &Blake2b256Hash) -> Vec<ExportedPage> {
    let pages = exported_pages(exporter, dag_transfer_cursor(root, 0));
    assert!(
        pages.len() >= 3,
        "the state of {root} was exported in {} pages; the trial needs at least two that hold \
         objects",
        pages.len()
    );
    pages
}

fn position(cursor: &NodePath) -> u64 {
    parse_dag_transfer_cursor(cursor)
        .expect("an exported cursor parses")
        .1
}

fn import_page(
    start: &NodePath,
    next: &NodePath,
    history: Vec<Item>,
    data: Vec<Item>,
) -> StateImportPage {
    StateImportPage {
        start_path: start.clone(),
        advertised_next_path: next.clone(),
        skip: 0,
        take: 1,
        history_items: history,
        data_items: data,
    }
}

fn offered(root: &Blake2b256Hash, (start, page): &ExportedPage) -> StateImportPage {
    import_page(start, &page.next_cursor, vec![(root.clone(), page.bytes.clone())], Vec::new())
}

fn expected_receipts(pages: &[ExportedPage]) -> Vec<StateImportPageReceipt> {
    pages
        .iter()
        .map(|(start, page)| StateImportPageReceipt {
            next_path: page.next_cursor.clone(),
            terminal: page.terminal,
            history_objects_staged: usize::try_from(position(&page.next_cursor) - position(start))
                .expect("a page's object count fits usize"),
            cold_leaves_staged: 0,
        })
        .collect()
}

fn stage_pages(
    session: &mut dyn StateImportSession,
    root: &Blake2b256Hash,
    pages: &[ExportedPage],
) -> Vec<StateImportPageReceipt> {
    pages
        .iter()
        .map(|exported| {
            session
                .validate_and_stage_page(offered(root, exported))
                .unwrap_or_else(|refusal| {
                    panic!(
                        "the importer refused the exported page at {:?}: {refusal:?}",
                        exported.0
                    )
                })
        })
        .collect()
}

fn publish(session: Box<dyn StateImportSession>, spec: &StateImportSpec) -> StateImportPublication {
    let sealed = session.seal().expect("a complete staging seals");
    assert_eq!(sealed.spec(), spec, "the sealed import lost its specification");
    let witness = StateImportPublicationWitness::new();
    let publication = sealed.publish(&witness).expect("a sealed import publishes");
    assert!(
        witness.authoritative_publication_observed(),
        "the publication returned without recording its witness"
    );
    publication
}

fn publication_modes(root: &Blake2b256Hash) -> [StateImportPublicationMode; 2] {
    [
        StateImportPublicationMode::PreserveCurrent,
        StateImportPublicationMode::Activate(root.clone()),
    ]
}

fn one_root(root: &Blake2b256Hash, mode: StateImportPublicationMode) -> StateImportSpec {
    StateImportSpec::new([root.clone()], mode).expect("a one-root import specification")
}

fn durable_root(root: &Blake2b256Hash) -> DurableStateRootV1 {
    DurableStateRootV1::try_from(root).expect("a checkpoint root is a durable state root")
}

fn binding_of(root: &Blake2b256Hash) -> TransferBindingV1 {
    TransferBindingV1::new(durable_root(root), Profile::ID)
}

fn transfer_refusal(refusal: TransferImportErrorV1) -> StateImportError {
    StateImportError::DagTransfer(refusal.to_string())
}

fn with_advertised_cursor(
    root: &Blake2b256Hash,
    (start, page): &ExportedPage,
    advertised: NodePath,
) -> (StateImportPage, StateImportError) {
    let refusal = StateImportError::AdvertisedCursorMismatch {
        advertised: advertised.clone(),
        authenticated: page.next_cursor.clone(),
    };
    (import_page(start, &advertised, vec![(root.clone(), page.bytes.clone())], Vec::new()), refusal)
}

fn refused_before_staging<const N: usize>(
    session: &mut dyn StateImportSession,
    staging: &Path,
    cases: [(&'static str, StateImportPage, StateImportError); N],
) {
    let before = tree_image(staging);
    let mut staged = Vec::with_capacity(N);
    let mut refusals = Vec::with_capacity(N);
    let mut expected_refusals = Vec::with_capacity(N);
    for (case, page, refusal) in cases {
        expected_refusals.push((case, refusal));
        match session.validate_and_stage_page(page) {
            Ok(receipt) => staged.push((case, receipt)),
            Err(error) => refusals.push((case, error)),
        }
    }
    assert!(staged.is_empty(), "{WRONG_CURSOR_STAGED}: {staged:?}");
    assert_eq!(refusals, expected_refusals);
    assert_eq!(tree_image(staging), before, "a refused page changed the staging");
}

fn catalog_generation(store: &Path) -> u64 {
    let image: [u8; CATALOG_IMAGE_LEN] = fs::read(store.join(CATALOG))
        .expect("read the catalog file")
        .try_into()
        .expect("the catalog file holds exactly two slots");
    CatalogAuthorityTokenV1::select(image)
        .expect("the catalog image decodes")
        .expect("the catalog selects a slot")
        .slot()
        .state()
        .generation()
}

fn collect_image(directory: &Path, prefix: &str, image: &mut BTreeMap<String, Vec<u8>>) {
    for entry in fs::read_dir(directory).expect("list a store directory") {
        let entry = entry.expect("read a store directory entry");
        let name = format!(
            "{prefix}{}",
            entry
                .file_name()
                .into_string()
                .expect("store file names are UTF-8")
        );
        let is_directory = entry
            .file_type()
            .expect("read the type of a store entry")
            .is_dir();
        match (is_directory, name.as_str()) {
            (true, _) => collect_image(&entry.path(), &format!("{name}/"), image),
            (false, WRITER_LOCK) => {}
            (false, _) => {
                image.insert(name, fs::read(entry.path()).expect("read a store file"));
            }
        }
    }
}

fn tree_image(directory: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut image = BTreeMap::new();
    collect_image(directory, "", &mut image);
    image
}

fn staged_frontier(store: &Path) -> (Vec<u8>, u64) {
    let record = fs::read(store.join(STAGING).join(FRONTIER)).expect("read the staged frontier");
    let root = record[FRONTIER_ROOT_OFFSET..FRONTIER_ROOT_OFFSET + DIGEST_LEN].to_vec();
    let position = u64::from_le_bytes(
        record[FRONTIER_POSITION_OFFSET..FRONTIER_POSITION_OFFSET + POSITION_LEN]
            .try_into()
            .expect("a frontier position is eight bytes"),
    );
    (root, position)
}

fn staged_log_len(store: &Path) -> u64 {
    fs::metadata(store.join(STAGING).join(OBJECTS))
        .expect("read the staged log's metadata")
        .len()
}

fn with_profile(page: &[u8], profile: SemanticProfileId) -> Vec<u8> {
    let mut patched = page.to_vec();
    patched[PAGE_PROFILE_OFFSET..PAGE_PROFILE_OFFSET + PROFILE_LEN]
        .copy_from_slice(profile.as_bytes());
    let body_len = patched.len() - CHECKSUM_LEN;
    let checksum = TEST_CRC32C.checksum(&patched[..body_len]);
    patched[body_len..].copy_from_slice(&u64::from(checksum).to_le_bytes());
    patched
}

fn hash_keyed_reads(view: &Space, root: &Blake2b256Hash) -> HashKeyedReads {
    let reader = view
        .get_history_repository()
        .get_history_reader(root)
        .expect("the store opens a history reader at the state");
    let mut data = Vec::with_capacity(CHANNELS.len());
    let mut joins = Vec::with_capacity(CHANNELS.len());
    for name in CHANNELS {
        let key = hash(&name.to_owned());
        data.push(
            reader
                .get_data_proj_binary(&key)
                .expect("read the data records of a channel"),
        );
        joins.push(
            reader
                .get_joins_proj_binary(&key)
                .expect("read the join records of a channel"),
        );
    }
    let mut continuations = Vec::with_capacity(GROUPS.len());
    for members in GROUPS {
        let channels = members
            .iter()
            .map(|&member| CHANNELS[member].to_owned())
            .collect::<Vec<_>>();
        continuations.push(
            reader
                .get_continuations_proj_binary(&hash_from_slice(&channels))
                .expect("read the continuation records of a group"),
        );
    }
    HashKeyedReads {
        data,
        joins,
        continuations,
    }
}

#[test]
fn a_state_moved_through_the_traits_has_the_same_root_and_contents() {
    let (source, states) = published_states(&[&first_operations()]);
    let (root, contents) = &states[0];
    let exporter = source.view.get_history_repository().exporter();
    assert_eq!(exporter.transfer_format(), StateTransferFormat::DagStreamV1);
    let pages = exported_pages(exporter.as_ref(), dag_transfer_cursor(root, 0));
    assert!(pages.len() >= 2, "the source exported no page that holds objects");
    let source_reads = hash_keyed_reads(&source.view, root);
    assert!(
        source_reads.holds_every_kind(),
        "the trial state lacks data, joins or continuations: {source_reads:?}"
    );
    for mode in publication_modes(root) {
        let scratch = trial_scratch("transfer-trait-target-");
        let target = ImportingStore::open(scratch.path());
        let importer = target.importer();
        assert_eq!(importer.transfer_format(), StateTransferFormat::DagStreamV1);
        let generation = catalog_generation(scratch.path());
        let spec = one_root(root, mode.clone());
        let mut session = importer
            .begin_import(spec.clone())
            .expect("an empty durable store begins an import");
        assert_eq!((session.spec(), session.resume_path()), (&spec, None));
        assert_eq!(
            stage_pages(session.as_mut(), root, &pages),
            expected_receipts(&pages),
            "the receipts do not follow the exported cursors ({mode:?})"
        );
        let publication = publish(session, &spec);
        let published = catalog_generation(scratch.path());
        assert_eq!(published, generation + 1, "the adoption did not publish one generation");
        let activation = match &mode {
            StateImportPublicationMode::Activate(target_root) => Some(StateImportActivation {
                root: target_root.clone(),
                generation: published,
            }),
            StateImportPublicationMode::PreserveCurrent => None,
        };
        assert_eq!(publication, StateImportPublication {
            verified_roots: vec![root.clone()],
            activation,
        });
        assert_eq!(published_root(&target.slot), *root);
        assert_eq!(observe_root(&target.slot, root), expected(contents));
        assert_eq!(hash_keyed_reads(&target.view, root), source_reads);
        assert!(
            target
                .view
                .get_history_repository()
                .contains_verified_root(root)
                .expect("the store answers whether it holds a root"),
            "the importing store does not hold the imported root ({mode:?})"
        );
        assert!(!scratch.path().join(STAGING).exists(), "the adoption left its staging behind");
    }
}

#[test]
fn an_interrupted_and_resumed_transfer_equals_an_uninterrupted_one() {
    let (source, states) = published_states(&[&first_operations()]);
    let (root, contents) = &states[0];
    let exporter =
        DurableRSpaceExporterV1::with_limits(source.slot.published_core(), one_object_pages());
    let pages = exported_state(&exporter, root);
    let interruption = pages.len() / 2;
    let spec = one_root(root, StateImportPublicationMode::Activate(root.clone()));

    let uninterrupted_scratch = trial_scratch("transfer-trait-uninterrupted-");
    let uninterrupted = ImportingStore::open(uninterrupted_scratch.path());
    let generation = catalog_generation(uninterrupted_scratch.path());
    let mut session = uninterrupted
        .importer()
        .begin_import(spec.clone())
        .expect("an empty durable store begins an import");
    let receipts = stage_pages(session.as_mut(), root, &pages);
    let reference: (Vec<StateImportPageReceipt>, StateImportPublication, Observed) =
        (receipts, publish(session, &spec), observe_root(&uninterrupted.slot, root));

    let interrupted_scratch = trial_scratch("transfer-trait-interrupted-");
    let mut receipts = {
        let store = ImportingStore::open(interrupted_scratch.path());
        assert_eq!(catalog_generation(interrupted_scratch.path()), generation);
        let mut session = store
            .importer()
            .begin_import(spec.clone())
            .expect("an empty durable store begins an import");
        assert_eq!(session.resume_path(), None);
        stage_pages(session.as_mut(), root, &pages[..interruption])
    };
    let frontier = position(&pages[interruption].0);
    assert!(frontier > 0, "the interruption precedes the first staged object");
    assert_eq!(
        staged_frontier(interrupted_scratch.path()),
        (root.bytes(), frontier),
        "the closed store did not keep the staging at its frontier"
    );
    let reopened = ImportingStore::open(interrupted_scratch.path());
    let mut resumed = reopened
        .importer()
        .begin_import(spec.clone())
        .expect("the reopened store resumes its staging");
    let resume_path = resumed
        .resume_path()
        .expect("a resumed session reports the cursor of its frontier");
    assert_eq!(resume_path, dag_transfer_cursor(root, frontier));
    let rest = exported_pages(&exporter, resume_path);
    assert_eq!(rest, pages[interruption..], "the source served another stream after the cursor");
    receipts.extend(stage_pages(resumed.as_mut(), root, &rest));
    assert_eq!(
        (receipts, publish(resumed, &spec), observe_root(&reopened.slot, root)),
        reference,
        "the resumed transfer differs from the uninterrupted one"
    );
    assert_eq!(reference.2, expected(contents));
    assert_eq!(published_root(&reopened.slot), *root);
    assert!(!interrupted_scratch.path().join(STAGING).exists(), "the adoption left its staging");
}

#[test]
fn a_legacy_page_is_refused_before_anything_is_staged() {
    let (source, states) = published_states(&[&first_operations(), &second_operations()]);
    let (other_root, _) = &states[0];
    let (root, contents) = &states[1];
    let exporter =
        DurableRSpaceExporterV1::with_limits(source.slot.published_core(), one_object_pages());
    let pages = exported_state(&exporter, root);
    let other_pages = exported_state(&exporter, other_root);
    let scratch = trial_scratch("transfer-trait-legacy-");
    let target = ImportingStore::open(scratch.path());
    let spec = one_root(root, StateImportPublicationMode::PreserveCurrent);
    let mut session = target
        .importer()
        .begin_import(spec.clone())
        .expect("an empty durable store begins an import");
    let first = stage_pages(session.as_mut(), root, &pages[..1]);
    assert_eq!(first, expected_receipts(&pages[..1]));
    let (frontier_cursor, next) = &pages[1];
    let frontier = position(frontier_cursor);
    let staging = tree_image(&scratch.path().join(STAGING));

    let honest: Item = (root.clone(), next.bytes.clone());
    let datum: Item = (hash(&"a".to_owned()), b"a legacy cold leaf".to_vec());
    let radix_node = b"a legacy radix node".to_vec();
    let radix_key = Blake2b256Hash::new(&radix_node);
    let foreign = SemanticProfileId::from_array(FOREIGN_PROFILE);
    let beyond = dag_transfer_cursor(root, frontier + 1);
    let malformed: NodePath = Vec::new();
    let at_frontier = |history: Vec<Item>, data: Vec<Item>| {
        import_page(frontier_cursor, &next.next_cursor, history, data)
    };
    let cases: Vec<(&str, StateImportPage, StateImportError)> = vec![
        (
            "data items beside the next transfer page",
            at_frontier(vec![honest.clone()], vec![datum.clone()]),
            StateImportError::NotDagTransferPage {
                history_items: 1,
                data_items: 1,
            },
        ),
        (
            "a legacy page of data items only",
            at_frontier(Vec::new(), vec![datum]),
            StateImportError::NotDagTransferPage {
                history_items: 0,
                data_items: 1,
            },
        ),
        (
            "two history items",
            at_frontier(vec![honest.clone(), honest.clone()], Vec::new()),
            StateImportError::NotDagTransferPage {
                history_items: 2,
                data_items: 0,
            },
        ),
        (
            "a page without items",
            at_frontier(Vec::new(), Vec::new()),
            StateImportError::NotDagTransferPage {
                history_items: 0,
                data_items: 0,
            },
        ),
        (
            "a legacy radix node under its own hash",
            at_frontier(vec![(radix_key.clone(), radix_node.clone())], Vec::new()),
            StateImportError::PageRootOutsideImport(radix_key),
        ),
        (
            "a legacy radix node under the root",
            at_frontier(vec![(root.clone(), radix_node.clone())], Vec::new()),
            transfer_refusal(TransferImportErrorV1::Page(
                TransferPageViewV1::parse(&radix_node, importer_page_limits())
                    .expect_err("a radix node is not a transfer page"),
            )),
        ),
        (
            "a transfer page of another state",
            at_frontier(vec![(root.clone(), other_pages[1].1.bytes.clone())], Vec::new()),
            transfer_refusal(TransferImportErrorV1::PageBinding {
                session: binding_of(root),
                page: binding_of(other_root),
            }),
        ),
        (
            "a transfer page of another profile",
            at_frontier(vec![(root.clone(), with_profile(&next.bytes, foreign))], Vec::new()),
            transfer_refusal(TransferImportErrorV1::PageBinding {
                session: binding_of(root),
                page: TransferBindingV1::new(durable_root(root), foreign),
            }),
        ),
        (
            "a start cursor of another state",
            import_page(
                &dag_transfer_cursor(other_root, frontier),
                &next.next_cursor,
                vec![honest.clone()],
                Vec::new(),
            ),
            StateImportError::PageRootOutsideImport(other_root.clone()),
        ),
        (
            "a start cursor beyond the frontier",
            import_page(&beyond, &next.next_cursor, vec![honest.clone()], Vec::new()),
            StateImportError::UnexpectedStartPath(beyond.clone()),
        ),
        (
            "a malformed start cursor",
            import_page(&malformed, &next.next_cursor, vec![honest], Vec::new()),
            StateImportError::InvalidStartPath(
                parse_dag_transfer_cursor(&malformed)
                    .expect_err("an empty cursor does not parse")
                    .to_string(),
            ),
        ),
        (
            "the staged page again",
            at_frontier(vec![(root.clone(), pages[0].1.bytes.clone())], Vec::new()),
            transfer_refusal(TransferImportErrorV1::PositionMismatch {
                expected: frontier,
                found: 0,
            }),
        ),
        (
            "a later page at the frontier's cursor",
            at_frontier(vec![(root.clone(), pages[2].1.bytes.clone())], Vec::new()),
            transfer_refusal(TransferImportErrorV1::PositionMismatch {
                expected: frontier,
                found: position(&pages[2].0),
            }),
        ),
    ];
    let mut staged = Vec::with_capacity(cases.len());
    let mut refusals = Vec::with_capacity(cases.len());
    let mut expected_refusals = Vec::with_capacity(cases.len());
    for (case, page, refusal) in cases {
        expected_refusals.push((case, refusal));
        match session.validate_and_stage_page(page) {
            Ok(receipt) => staged.push((case, receipt)),
            Err(error) => refusals.push((case, error)),
        }
    }
    assert!(staged.is_empty(), "{LEGACY_PAGE_STAGED}: {staged:?}");
    assert_eq!(refusals, expected_refusals);
    assert_eq!(
        tree_image(&scratch.path().join(STAGING)),
        staging,
        "a refused page changed the staging"
    );
    assert_eq!(
        stage_pages(session.as_mut(), root, &pages[1..]),
        expected_receipts(&pages[1..]),
        "the session does not continue the honest stream after the refusals"
    );
    let publication = publish(session, &spec);
    assert_eq!(publication.verified_roots, vec![root.clone()]);
    assert_eq!(observe_root(&target.slot, root), expected(contents));
}

#[test]
fn a_page_with_a_wrong_advertised_cursor_is_refused_before_staging() {
    let (source, states) = published_states(&[&first_operations(), &second_operations()]);
    let (other_root, _) = &states[0];
    let (root, contents) = &states[1];
    let exporter =
        DurableRSpaceExporterV1::with_limits(source.slot.published_core(), one_object_pages());
    let pages = exported_state(&exporter, root);
    let scratch = trial_scratch("transfer-trait-advertised-");
    let staging = scratch.path().join(STAGING);
    let target = ImportingStore::open(scratch.path());
    let spec = one_root(root, StateImportPublicationMode::PreserveCurrent);
    let mut session = target
        .importer()
        .begin_import(spec.clone())
        .expect("an empty durable store begins an import");
    let first = &pages[0];
    let next = position(&first.1.next_cursor);
    refused_before_staging(
        session.as_mut(),
        &staging,
        [
            ("the start cursor, which claims that the stream ends", first.0.clone()),
            ("the cursor of the position after the next", dag_transfer_cursor(root, next + 1)),
            ("the next position under the other root", dag_transfer_cursor(other_root, next)),
            ("an empty cursor", Vec::new()),
        ]
        .map(|(case, advertised)| {
            let (page, refusal) = with_advertised_cursor(root, first, advertised);
            (case, page, refusal)
        }),
    );
    assert_eq!(
        stage_pages(session.as_mut(), root, &pages[..1]),
        expected_receipts(&pages[..1]),
        "the first page with its own cursor was not staged after the refusals"
    );
    let (terminal, objects) = pages
        .split_last()
        .expect("an exported stream ends with a page");
    assert_eq!(
        stage_pages(session.as_mut(), root, &objects[1..]),
        expected_receipts(&objects[1..])
    );
    let beyond_terminal = dag_transfer_cursor(root, position(&terminal.0) + 1);
    let (page, refusal) = with_advertised_cursor(root, terminal, beyond_terminal);
    refused_before_staging(session.as_mut(), &staging, [(
        "the terminal page with the cursor after its start",
        page,
        refusal,
    )]);
    let terminal = std::slice::from_ref(terminal);
    assert_eq!(stage_pages(session.as_mut(), root, terminal), expected_receipts(terminal));
    let publication = publish(session, &spec);
    assert_eq!(publication.verified_roots, vec![root.clone()]);
    assert_eq!(observe_root(&target.slot, root), expected(contents));
}

#[test]
fn a_specification_with_two_roots_is_refused() {
    let (_source, states) = published_states(&[&first_operations(), &second_operations()]);
    let roots = [states[0].0.clone(), states[1].0.clone()];
    let scratch = trial_scratch("transfer-trait-two-roots-");
    let target = ImportingStore::open(scratch.path());
    let importer = target.importer();
    let store = tree_image(scratch.path());
    let refused = publication_modes(&roots[1]).map(|mode| {
        importer
            .begin_import(
                StateImportSpec::new(roots.clone(), mode).expect("a two-root specification"),
            )
            .err()
    });
    let two_roots = StateImportError::MultipleTargetRoots { roots: 2 };
    assert_eq!(refused, [Some(two_roots.clone()), Some(two_roots)]);
    assert_eq!(tree_image(scratch.path()), store, "a refused specification changed the store");
    let repeated = StateImportSpec::new(
        [roots[0].clone(), roots[0].clone()],
        StateImportPublicationMode::PreserveCurrent,
    )
    .expect("a specification that repeats one root");
    assert_eq!(repeated.roots().len(), 1);
    let session = importer
        .begin_import(repeated)
        .expect("a one-root specification begins after the refusals");
    assert_eq!(session.resume_path(), None);
    assert_eq!(staged_frontier(scratch.path()), (roots[0].bytes(), 0));
}

#[test]
fn an_abandoned_staging_of_another_root_is_replaced_and_a_live_one_is_not() {
    let (source, states) = published_states(&[&first_operations(), &second_operations()]);
    let (root_a, contents_a) = &states[0];
    let (root_b, _) = &states[1];
    let exporter =
        DurableRSpaceExporterV1::with_limits(source.slot.published_core(), one_object_pages());
    let pages_a = exported_state(&exporter, root_a);
    let scratch = trial_scratch("transfer-trait-replaced-");
    let staging_path = scratch.path().join(STAGING);
    let target = ImportingStore::open(scratch.path());
    let importer = target.importer();
    let spec_a = one_root(root_a, StateImportPublicationMode::PreserveCurrent);
    let spec_b = one_root(root_b, StateImportPublicationMode::Activate(root_b.clone()));

    let mut abandoned = importer
        .begin_import(spec_a.clone())
        .expect("an empty durable store begins an import");
    stage_pages(abandoned.as_mut(), root_a, &pages_a[..1]);
    drop(abandoned);
    assert_eq!(staged_frontier(scratch.path()), (root_a.bytes(), position(&pages_a[1].0)));
    assert!(staged_log_len(scratch.path()) > 0, "the abandoned session staged no object");

    let mut replacing = importer
        .begin_import(spec_b.clone())
        .expect("an abandoned staging of another root is replaced");
    assert_eq!(replacing.resume_path(), None);
    assert_eq!(staged_frontier(scratch.path()), (root_b.bytes(), 0));
    assert_eq!(
        staged_log_len(scratch.path()),
        0,
        "the staged objects of the abandoned root survived"
    );
    assert_eq!(
        replacing
            .validate_and_stage_page(offered(root_a, &pages_a[1]))
            .err(),
        Some(StateImportError::PageRootOutsideImport(root_a.clone()))
    );
    drop(replacing);

    fs::remove_dir_all(&staging_path).expect("remove the staging of the replacing session");
    fs::create_dir(&staging_path)
        .expect("leave an incomplete staging, as a crash after its creation");
    let mut live = importer
        .begin_import(spec_a.clone())
        .expect("an incomplete staging is replaced");
    assert_eq!(live.resume_path(), None);
    assert_eq!(staged_frontier(scratch.path()), (root_a.bytes(), 0));
    stage_pages(live.as_mut(), root_a, &pages_a[..1]);
    let staging_of_a = tree_image(&staging_path);
    assert_eq!(
        [importer.begin_import(spec_b).err(), importer.begin_import(spec_a.clone()).err()],
        [Some(StateImportError::StagingInUse), Some(StateImportError::StagingInUse)],
        "a live staging was not refused to a new session"
    );
    assert_eq!(tree_image(&staging_path), staging_of_a, "a refused begin changed the live staging");
    assert_eq!(stage_pages(live.as_mut(), root_a, &pages_a[1..]), expected_receipts(&pages_a[1..]));
    let publication = publish(live, &spec_a);
    assert_eq!(publication, StateImportPublication {
        verified_roots: vec![root_a.clone()],
        activation: None,
    });
    assert_eq!(observe_root(&target.slot, root_a), expected(contents_a));
    assert!(!staging_path.exists(), "the adoption left its staging behind");
}

fn catalog_state(store: &Path) -> (Blake2b256Hash, u64) {
    let image: [u8; CATALOG_IMAGE_LEN] = fs::read(store.join(CATALOG))
        .expect("read the catalog file")
        .try_into()
        .expect("the catalog file holds exactly two slots");
    let state = CatalogAuthorityTokenV1::select(image)
        .expect("the catalog image decodes")
        .expect("the catalog selects a slot")
        .slot()
        .state();
    (Blake2b256Hash::from(DurableStateRootV1::of_manifest(state.manifest())), state.generation())
}

fn changed_files(store: &Path, before: &BTreeMap<String, Vec<u8>>) -> Vec<String> {
    let after = tree_image(store);
    before
        .keys()
        .chain(after.keys().filter(|name| !before.contains_key(*name)))
        .filter(|name| before.get(*name) != after.get(*name))
        .cloned()
        .collect()
}

fn import_state(
    target: &ImportingStore,
    root: &Blake2b256Hash,
    mode: StateImportPublicationMode,
    pages: &[ExportedPage],
) -> StateImportPublication {
    let spec = one_root(root, mode);
    let mut session = target
        .importer()
        .begin_import(spec.clone())
        .expect("the durable store begins an import");
    assert_eq!(
        stage_pages(session.as_mut(), root, pages),
        expected_receipts(pages),
        "the receipts do not follow the exported cursors ({:?})",
        spec.publication_mode()
    );
    publish(session, &spec)
}

fn checkpoint_onto(
    target: &ImportingStore,
    (base, contents): &(Blake2b256Hash, Contents),
    operations: &[Operation],
) -> (Blake2b256Hash, Contents) {
    first_poll(target.view.reset(base))
        .expect("the importing view resets to a state that its store holds");
    let mut moved = contents.clone();
    run(&target.view, &mut moved, operations);
    (hard_checkpoint(&target.view).root, moved)
}

fn activated(root: &Blake2b256Hash, generation: u64) -> StateImportPublication {
    StateImportPublication {
        verified_roots: vec![root.clone()],
        activation: Some(StateImportActivation {
            root: root.clone(),
            generation,
        }),
    }
}

fn preserved(root: &Blake2b256Hash) -> StateImportPublication {
    StateImportPublication {
        verified_roots: vec![root.clone()],
        activation: None,
    }
}

#[test]
fn an_activation_of_a_held_root_publishes_it_as_the_current_state() {
    let (source, states) = published_states(&[&first_operations(), &second_operations()]);
    let (root, contents) = &states[0];
    let (other_root, other_contents) = &states[1];
    let exporter = source.view.get_history_repository().exporter();
    let pages = exported_pages(exporter.as_ref(), dag_transfer_cursor(root, 0));
    let scratch = trial_scratch("transfer-trait-activate-held-");
    let target = ImportingStore::open(scratch.path());
    let activate = StateImportPublicationMode::Activate(root.clone());
    let generation = catalog_state(scratch.path()).1;
    assert_eq!(
        import_state(&target, root, activate.clone(), &pages),
        activated(root, generation + 1),
        "the first activation of the root did not publish it as the next generation"
    );
    assert_eq!(
        checkpoint_onto(&target, &states[0], &second_operations()),
        states[1],
        "the importing store did not publish the source's second state"
    );
    assert_eq!(
        catalog_state(scratch.path()),
        (other_root.clone(), generation + 2),
        "the checkpoint did not make the other state current"
    );
    let publication = import_state(&target, root, activate, &pages);
    assert_eq!(
        (publication, catalog_state(scratch.path()), published_root(&target.slot)),
        (activated(root, generation + 3), (root.clone(), generation + 3), root.clone()),
        "an activation of a held root that is not current must publish it as the current state \
         and report the generation of that publication"
    );
    assert_eq!(observe_root(&target.slot, root), expected(contents));
    assert_eq!(observe_root(&target.slot, other_root), expected(other_contents));
    assert!(!scratch.path().join(STAGING).exists(), "the adoption left its staging behind");
}

#[test]
fn an_activation_of_the_current_root_publishes_nothing() {
    let (source, states) = published_states(&[&first_operations()]);
    let (root, contents) = &states[0];
    let exporter = source.view.get_history_repository().exporter();
    let pages = exported_pages(exporter.as_ref(), dag_transfer_cursor(root, 0));
    let scratch = trial_scratch("transfer-trait-activate-current-");
    let target = ImportingStore::open(scratch.path());
    let activate = StateImportPublicationMode::Activate(root.clone());
    let generation = catalog_state(scratch.path()).1 + 1;
    assert_eq!(
        import_state(&target, root, activate.clone(), &pages),
        activated(root, generation),
        "the first activation of the root did not publish it as the next generation"
    );
    let store = tree_image(scratch.path());
    let publication = import_state(&target, root, activate, &pages);
    assert_eq!(
        (publication, catalog_state(scratch.path()), changed_files(scratch.path(), &store)),
        (activated(root, generation), (root.clone(), generation), Vec::<String>::new()),
        "an activation of the current root must publish nothing and report its generation"
    );
    assert_eq!(published_root(&target.slot), *root);
    assert_eq!(observe_root(&target.slot, root), expected(contents));
}

#[test]
fn a_held_root_imported_under_preserve_current_publishes_nothing() {
    let (source, states) = published_states(&[&first_operations(), &second_operations()]);
    let (root, contents) = &states[0];
    let (other_root, other_contents) = &states[1];
    let exporter = source.view.get_history_repository().exporter();
    let pages = exported_pages(exporter.as_ref(), dag_transfer_cursor(root, 0));
    let scratch = trial_scratch("transfer-trait-preserve-held-");
    let target = ImportingStore::open(scratch.path());
    let preserve = StateImportPublicationMode::PreserveCurrent;
    let generation = catalog_state(scratch.path()).1;
    let publication = import_state(&target, root, preserve.clone(), &pages);
    assert_eq!(
        (publication, catalog_state(scratch.path())),
        (preserved(root), (root.clone(), generation + 1)),
        "an import of a root that the store does not hold did not publish it"
    );
    let store = tree_image(scratch.path());
    let publication = import_state(&target, root, preserve.clone(), &pages);
    assert_eq!(
        (publication, catalog_state(scratch.path()), changed_files(scratch.path(), &store)),
        (preserved(root), (root.clone(), generation + 1), Vec::<String>::new()),
        "a preserving import of the current root must publish nothing"
    );
    assert_eq!(
        checkpoint_onto(&target, &states[0], &second_operations()),
        states[1],
        "the importing store did not publish the source's second state"
    );
    let store = tree_image(scratch.path());
    let publication = import_state(&target, root, preserve, &pages);
    assert_eq!(
        (
            publication,
            catalog_state(scratch.path()),
            published_root(&target.slot),
            changed_files(scratch.path(), &store),
        ),
        (
            preserved(root),
            (other_root.clone(), generation + 2),
            other_root.clone(),
            Vec::<String>::new(),
        ),
        "a preserving import of a held root that is not current must publish nothing and keep the \
         current state"
    );
    assert_eq!(observe_root(&target.slot, root), expected(contents));
    assert_eq!(observe_root(&target.slot, other_root), expected(other_contents));
}
