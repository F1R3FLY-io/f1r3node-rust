use models::rust::casper::protocol::casper_message::{StoreItemsCursorProtocol, StoreItemsMessage};
use prost::bytes::Bytes;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::shared::trie_exporter::{
    parse_dag_transfer_cursor, StateExportError,
};
use rspace_plus_plus::rspace::state::rspace_exporter::{
    RSpaceExporter, StateTransferFormat, StateTransferPage,
};
use tokio::sync::{Semaphore, SemaphorePermit};

use crate::rust::errors::CasperError;

pub(crate) const MAX_PAGE_WORK_ITEMS: i32 = 1_024;

/// This post-encode ceiling rejects oversized responses before transport, but cannot bound
/// storage reads or materialization because a single authenticated cold object is indivisible.
/// The PathMap-DAG streaming exporter must frame authenticated objects and apply the configured
/// transport byte budget before materialization without silently splitting an object.
pub(crate) const MAX_RESPONSE_BYTES: usize = 255 * 1024 * 1024;

pub(crate) struct StateExportConcurrencyGate {
    slot: Semaphore,
}

impl StateExportConcurrencyGate {
    pub(crate) fn new() -> Self {
        Self {
            slot: Semaphore::new(1),
        }
    }

    pub(crate) fn try_enter(&self) -> Result<SemaphorePermit<'_>, CasperError> {
        self.slot.try_acquire().map_err(|_| {
            CasperError::RuntimeError(
                "state-export capacity is busy; retry the request later".to_string(),
            )
        })
    }
}

fn admission_error(message: impl Into<String>) -> CasperError {
    CasperError::StateExportError(StateExportError::InvalidPath(message.into()))
}

pub(crate) fn unserved_cursor_protocol_error(
    cursor_protocol: StoreItemsCursorProtocol,
) -> CasperError {
    admission_error(format!(
        "state-export cursor protocol {cursor_protocol:?} is not served by this node"
    ))
}

pub(crate) fn validate_request(
    start_path: &[(Blake2b256Hash, Option<u8>)],
    skip: i32,
    take: i32,
    cursor_protocol: StoreItemsCursorProtocol,
    transfer_format: StateTransferFormat,
) -> Result<(&Blake2b256Hash, StoreItemsCursorProtocol), CasperError> {
    let cursor_protocol = cursor_protocol
        .require_supported()
        .map_err(admission_error)?;
    if take < 1 {
        return Err(admission_error(format!(
            "state-export take must be positive, found {take}"
        )));
    }
    match (transfer_format, cursor_protocol) {
        (StateTransferFormat::LegacyRadix, StoreItemsCursorProtocol::LegacyEmptyTerminal) => {
            if skip < 0 {
                return Err(admission_error(format!(
                    "legacy state-export skip must be nonnegative, found {skip}"
                )));
            }
            let page_work = skip
                .checked_add(take)
                .ok_or_else(|| admission_error("legacy state-export skip + take overflowed"))?;
            if page_work > MAX_PAGE_WORK_ITEMS {
                return Err(admission_error(format!(
                    "legacy state-export skip + take must not exceed the per-page work budget \
                     {MAX_PAGE_WORK_ITEMS}, found {page_work}"
                )));
            }
        }
        (StateTransferFormat::LegacyRadix, StoreItemsCursorProtocol::AuthenticatedTerminal) => {
            if skip != 0 {
                return Err(admission_error(format!(
                    "authenticated state-export skip must be 0, found {skip}"
                )));
            }
            if take > MAX_PAGE_WORK_ITEMS {
                return Err(admission_error(format!(
                    "authenticated state-export take must not exceed the per-page work budget \
                     {MAX_PAGE_WORK_ITEMS}, found {take}"
                )));
            }
        }
        (StateTransferFormat::DagStreamV1, StoreItemsCursorProtocol::DagStream) => {
            if skip != 0 {
                return Err(admission_error(format!(
                    "DAG stream state-export skip must be 0, found {skip}"
                )));
            }
            if take > MAX_PAGE_WORK_ITEMS {
                return Err(admission_error(format!(
                    "DAG stream state-export take must not exceed the per-page work budget \
                     {MAX_PAGE_WORK_ITEMS}, found {take}"
                )));
            }
            parse_dag_transfer_cursor(start_path)?;
        }
        (StateTransferFormat::LegacyRadix, StoreItemsCursorProtocol::DagStream)
        | (
            StateTransferFormat::DagStreamV1,
            StoreItemsCursorProtocol::LegacyEmptyTerminal
            | StoreItemsCursorProtocol::AuthenticatedTerminal,
        ) => {
            return Err(unserved_cursor_protocol_error(cursor_protocol));
        }
        (_, StoreItemsCursorProtocol::Unspecified | StoreItemsCursorProtocol::Unknown(_)) => {
            unreachable!("require_supported rejected an unavailable cursor protocol")
        }
    }
    let root = start_path
        .first()
        .map(|(root, _)| root)
        .ok_or_else(|| admission_error("state-export cursor has no root component"))?;
    if root.bytes().len() != 32 {
        return Err(admission_error(format!(
            "state-export root must contain 32 bytes, found {}",
            root.bytes().len()
        )));
    }
    Ok((root, cursor_protocol))
}

pub(crate) fn require_verified_root(
    root: &Blake2b256Hash,
    contains_root: bool,
) -> Result<(), CasperError> {
    if contains_root {
        Ok(())
    } else {
        Err(admission_error(format!(
            "state-export root {root} is not in the verified-root catalog"
        )))
    }
}

pub(crate) fn dag_stream_response(
    exporter: &dyn RSpaceExporter,
    start_path: Vec<(Blake2b256Hash, Option<u8>)>,
) -> Result<StoreItemsMessage, CasperError> {
    let root = parse_dag_transfer_cursor(&start_path)?.0.clone();
    let StateTransferPage {
        bytes,
        next_cursor,
        terminal,
    } = exporter.get_transfer_page(&start_path)?;
    let last_path = match terminal {
        true => start_path.clone(),
        false => next_cursor,
    };
    Ok(StoreItemsMessage {
        start_path,
        last_path,
        history_items: vec![(root, Bytes::from(bytes))],
        data_items: Vec::new(),
        cursor_protocol: StoreItemsCursorProtocol::DagStream,
        terminal,
    })
}

pub(crate) fn validate_response(
    history_items: usize,
    data_items: usize,
    take: i32,
    encoded_bytes: usize,
) -> Result<(), CasperError> {
    if take < 1 || history_items > take as usize {
        return Err(admission_error(format!(
            "state-export response contains {history_items} history items for take {take}"
        )));
    }
    let _total_items = history_items
        .checked_add(data_items)
        .ok_or_else(|| admission_error("state-export response item count overflowed"))?;
    if encoded_bytes > MAX_RESPONSE_BYTES {
        return Err(admission_error(format!(
            "state-export response contains {encoded_bytes} encoded bytes; protocol maximum is \
             {MAX_RESPONSE_BYTES}"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Mutex;

    use prost::Message;
    use rspace_plus_plus::rspace::errors::{AuthorityBackendMismatch, RootError};
    use rspace_plus_plus::rspace::history::cold_store::ColdLeafAddress;
    use rspace_plus_plus::rspace::shared::trie_exporter::{
        dag_transfer_cursor, AuthenticatedTraversalPage, KeyHash, NodePath, TrieExporter, Value,
    };

    use super::*;

    fn root() -> Blake2b256Hash { Blake2b256Hash::from_bytes(vec![7; 32]) }

    fn radix_cursor() -> NodePath {
        let mut cursor = Vec::with_capacity(6);
        cursor.push((root(), None));
        cursor.extend((1..=5).map(|seed| (Blake2b256Hash::from_bytes(vec![seed; 32]), None)));
        cursor
    }

    struct PagedTransferExporter {
        pages: HashMap<NodePath, StateTransferPage>,
        cursor_log: Mutex<Vec<NodePath>>,
    }

    impl PagedTransferExporter {
        fn new(pages: [(NodePath, StateTransferPage); 2]) -> Self {
            Self {
                pages: HashMap::from(pages),
                cursor_log: Mutex::new(Vec::with_capacity(3)),
            }
        }

        fn requested_cursors(&self) -> Vec<NodePath> {
            self.cursor_log
                .lock()
                .expect("the cursor log of the test exporter is not poisoned")
                .clone()
        }
    }

    impl TrieExporter for PagedTransferExporter {
        fn get_page(
            &self,
            _start_path: NodePath,
            _skip: i32,
            _take: i32,
        ) -> Result<AuthenticatedTraversalPage<KeyHash>, StateExportError> {
            Err(StateExportError::BackendMismatch(
                AuthorityBackendMismatch::History,
            ))
        }

        fn get_history_items(
            &self,
            _keys: Vec<KeyHash>,
        ) -> Result<Vec<(KeyHash, Value)>, StateExportError> {
            Err(StateExportError::BackendMismatch(
                AuthorityBackendMismatch::History,
            ))
        }

        fn get_data_items(
            &self,
            _addresses: Vec<ColdLeafAddress>,
        ) -> Result<Vec<(KeyHash, Value)>, StateExportError> {
            Err(StateExportError::BackendMismatch(
                AuthorityBackendMismatch::Cold,
            ))
        }
    }

    impl RSpaceExporter for PagedTransferExporter {
        fn get_root(&self) -> Result<KeyHash, RootError> { Ok(root()) }

        fn transfer_format(&self) -> StateTransferFormat { StateTransferFormat::DagStreamV1 }

        fn get_transfer_page(
            &self,
            cursor: &[(KeyHash, Option<u8>)],
        ) -> Result<StateTransferPage, StateExportError> {
            self.cursor_log
                .lock()
                .expect("the cursor log of the test exporter is not poisoned")
                .push(cursor.to_vec());
            self.pages.get(cursor).cloned().ok_or_else(|| {
                StateExportError::InvalidPath("the test exporter has no page here".to_string())
            })
        }
    }

    #[test]
    fn request_admission_bounds_work_before_export() {
        let path = vec![(root(), None)];
        assert!(validate_request(
            &path,
            1,
            1,
            StoreItemsCursorProtocol::AuthenticatedTerminal,
            StateTransferFormat::LegacyRadix,
        )
        .is_err());
        assert!(validate_request(
            &path,
            0,
            0,
            StoreItemsCursorProtocol::AuthenticatedTerminal,
            StateTransferFormat::LegacyRadix,
        )
        .is_err());
        assert!(validate_request(
            &path,
            0,
            MAX_PAGE_WORK_ITEMS + 1,
            StoreItemsCursorProtocol::AuthenticatedTerminal,
            StateTransferFormat::LegacyRadix,
        )
        .is_err());
        assert!(validate_request(
            &path,
            0,
            MAX_PAGE_WORK_ITEMS,
            StoreItemsCursorProtocol::AuthenticatedTerminal,
            StateTransferFormat::LegacyRadix,
        )
        .is_ok());
    }

    #[test]
    fn legacy_request_admission_preserves_bounded_skip_compatibility() {
        let path = vec![(root(), None)];
        assert!(validate_request(
            &path,
            24,
            MAX_PAGE_WORK_ITEMS - 24,
            StoreItemsCursorProtocol::LegacyEmptyTerminal,
            StateTransferFormat::LegacyRadix,
        )
        .is_ok());
        assert!(validate_request(
            &path,
            24,
            MAX_PAGE_WORK_ITEMS - 23,
            StoreItemsCursorProtocol::LegacyEmptyTerminal,
            StateTransferFormat::LegacyRadix,
        )
        .is_err());
        assert!(validate_request(
            &path,
            -1,
            1,
            StoreItemsCursorProtocol::LegacyEmptyTerminal,
            StateTransferFormat::LegacyRadix,
        )
        .is_err());
    }

    #[test]
    fn root_admission_requires_verified_catalog_membership() {
        assert!(require_verified_root(&root(), true).is_ok());
        assert!(require_verified_root(&root(), false).is_err());
    }

    #[test]
    fn concurrent_export_admission_rejects_instead_of_queueing() {
        use std::sync::{Arc, Barrier};

        let gate = Arc::new(StateExportConcurrencyGate::new());
        let entered = Arc::new(Barrier::new(2));
        let release = Arc::new(Barrier::new(2));
        let active_gate = Arc::clone(&gate);
        let active_entered = Arc::clone(&entered);
        let active_release = Arc::clone(&release);
        let active = std::thread::spawn(move || {
            let _permit = active_gate.try_enter().unwrap();
            active_entered.wait();
            active_release.wait();
        });

        entered.wait();
        assert!(gate.try_enter().is_err());
        release.wait();
        active.join().unwrap();
        assert!(gate.try_enter().is_ok());
    }

    #[test]
    fn response_admission_enforces_item_and_encoded_byte_budgets() {
        assert!(validate_response(1, 256, 1, 1).is_ok());
        assert!(validate_response(1_025, 0, 1_024, 1).is_err());
        assert!(validate_response(1, usize::MAX, 1, 1).is_err());
        assert!(validate_response(1, 0, 1, MAX_RESPONSE_BYTES).is_ok());
        assert!(validate_response(1, 0, 1, MAX_RESPONSE_BYTES + 1).is_err());
    }

    #[test]
    fn a_dag_stream_request_is_refused_until_the_protocol_is_served() {
        let path = vec![(root(), None)];
        for take in [1, MAX_PAGE_WORK_ITEMS] {
            assert!(validate_request(
                &path,
                0,
                take,
                StoreItemsCursorProtocol::AuthenticatedTerminal,
                StateTransferFormat::LegacyRadix,
            )
            .is_ok());
            match validate_request(
                &path,
                0,
                take,
                StoreItemsCursorProtocol::DagStream,
                StateTransferFormat::LegacyRadix,
            ) {
                Err(CasperError::StateExportError(StateExportError::InvalidPath(message))) => {
                    assert!(
                        message.contains("DagStream is not served"),
                        "unexpected refusal of a DAG stream request: {message}"
                    )
                }
                other => {
                    panic!("a DAG stream request must be refused as not served, found {other:?}")
                }
            }
        }
    }

    #[test]
    fn each_backend_serves_only_its_own_protocols() {
        let path = vec![(root(), None)];
        let protocols = [
            StoreItemsCursorProtocol::Unspecified,
            StoreItemsCursorProtocol::LegacyEmptyTerminal,
            StoreItemsCursorProtocol::AuthenticatedTerminal,
            StoreItemsCursorProtocol::DagStream,
            StoreItemsCursorProtocol::Unknown(4),
        ];
        let mut served = Vec::with_capacity(3);
        let mut refused = Vec::with_capacity(7);
        for transfer_format in [
            StateTransferFormat::LegacyRadix,
            StateTransferFormat::DagStreamV1,
        ] {
            for cursor_protocol in protocols {
                match validate_request(&path, 0, 1, cursor_protocol, transfer_format) {
                    Ok((admitted_root, admitted_protocol)) => {
                        assert_eq!(
                            (admitted_root, admitted_protocol),
                            (&root(), cursor_protocol)
                        );
                        served.push((transfer_format, cursor_protocol));
                    }
                    Err(CasperError::StateExportError(StateExportError::InvalidPath(message))) => {
                        refused.push((transfer_format, cursor_protocol, message));
                    }
                    Err(other) => panic!("{cursor_protocol:?} was refused as {other:?}"),
                }
            }
        }
        assert_eq!(served, vec![
            (
                StateTransferFormat::LegacyRadix,
                StoreItemsCursorProtocol::LegacyEmptyTerminal
            ),
            (
                StateTransferFormat::LegacyRadix,
                StoreItemsCursorProtocol::AuthenticatedTerminal
            ),
            (
                StateTransferFormat::DagStreamV1,
                StoreItemsCursorProtocol::DagStream
            ),
        ]);
        assert_eq!(
            refused.len(),
            7,
            "every other pair must be refused: {refused:?}"
        );
        let foreign = refused
            .iter()
            .filter(|(_, _, message)| message.contains("is not served by this node"))
            .map(|(transfer_format, cursor_protocol, _)| (*transfer_format, *cursor_protocol))
            .collect::<Vec<_>>();
        assert_eq!(foreign, vec![
            (
                StateTransferFormat::LegacyRadix,
                StoreItemsCursorProtocol::DagStream
            ),
            (
                StateTransferFormat::DagStreamV1,
                StoreItemsCursorProtocol::LegacyEmptyTerminal
            ),
            (
                StateTransferFormat::DagStreamV1,
                StoreItemsCursorProtocol::AuthenticatedTerminal
            ),
        ]);
    }

    #[test]
    fn a_dag_stream_request_needs_a_dag_cursor_and_no_skip() {
        let dag_stream = |start_path: &[(Blake2b256Hash, Option<u8>)], skip, take| {
            validate_request(
                start_path,
                skip,
                take,
                StoreItemsCursorProtocol::DagStream,
                StateTransferFormat::DagStreamV1,
            )
            .map(|(admitted_root, _)| admitted_root.clone())
        };
        let inadmissible = |admission: Result<Blake2b256Hash, CasperError>| {
            matches!(
                admission,
                Err(CasperError::StateExportError(
                    StateExportError::InvalidPath(_)
                ))
            )
        };
        for start_path in [
            dag_transfer_cursor(&root(), 0),
            dag_transfer_cursor(&root(), 7),
        ] {
            for take in [1, MAX_PAGE_WORK_ITEMS] {
                assert_eq!(dag_stream(&start_path, 0, take), Ok(root()));
            }
            for (skip, take) in [(1, 1), (-1, 1), (0, 0), (0, MAX_PAGE_WORK_ITEMS + 1)] {
                assert!(
                    inadmissible(dag_stream(&start_path, skip, take)),
                    "skip {skip} and take {take} must be refused for {start_path:?}"
                );
            }
        }
        let position = |bytes: Vec<u8>| (Blake2b256Hash::from_bytes(bytes), None);
        let mut nonzero_prefix = vec![0; 32];
        nonzero_prefix[0] = 1;
        nonzero_prefix[31] = 1;
        for start_path in [
            Vec::new(),
            vec![(root(), Some(3))],
            radix_cursor(),
            vec![(root(), None), position(vec![0; 32])],
            vec![(root(), None), position(nonzero_prefix)],
            vec![(Blake2b256Hash::from_bytes(vec![7; 31]), None)],
        ] {
            assert!(
                inadmissible(dag_stream(&start_path, 0, 1)),
                "{start_path:?} is not a DAG cursor and must be refused"
            );
        }
        assert!(require_verified_root(&root(), false).is_err());
    }

    #[test]
    fn a_dag_stream_response_carries_one_page_and_the_next_cursor() {
        let opening = dag_transfer_cursor(&root(), 0);
        let continuation = dag_transfer_cursor(&root(), 3);
        let exporter = PagedTransferExporter::new([
            (opening.clone(), StateTransferPage {
                bytes: b"objects 0 to 2".to_vec(),
                next_cursor: continuation.clone(),
                terminal: false,
            }),
            (continuation.clone(), StateTransferPage {
                bytes: b"end of the stream".to_vec(),
                next_cursor: dag_transfer_cursor(&root(), 9),
                terminal: true,
            }),
        ]);
        assert_eq!(exporter.transfer_format(), StateTransferFormat::DagStreamV1);

        for (start_path, page, last_path, terminal) in [
            (
                opening.clone(),
                b"objects 0 to 2".as_slice(),
                continuation.clone(),
                false,
            ),
            (
                continuation.clone(),
                b"end of the stream".as_slice(),
                continuation.clone(),
                true,
            ),
        ] {
            let response = dag_stream_response(&exporter, start_path.clone())
                .expect("the test exporter holds the page");
            assert_eq!(response, StoreItemsMessage {
                start_path,
                last_path: last_path.clone(),
                history_items: vec![(root(), Bytes::from_static(page))],
                data_items: Vec::new(),
                cursor_protocol: StoreItemsCursorProtocol::DagStream,
                terminal,
            });
            assert_eq!(
                response.canonical_advertised_next_path(StoreItemsCursorProtocol::DagStream),
                Ok(last_path)
            );
            let encoded_bytes = response.clone().to_proto().encoded_len();
            assert!(validate_response(
                response.history_items.len(),
                response.data_items.len(),
                1,
                encoded_bytes,
            )
            .is_ok());
        }
        assert_eq!(exporter.requested_cursors(), vec![
            opening.clone(),
            continuation.clone()
        ]);

        let beyond = dag_transfer_cursor(&root(), 5);
        assert_eq!(
            dag_stream_response(&exporter, beyond.clone()),
            Err(CasperError::StateExportError(
                StateExportError::InvalidPath("the test exporter has no page here".to_string())
            ))
        );
        assert!(matches!(
            dag_stream_response(&exporter, radix_cursor()),
            Err(CasperError::StateExportError(
                StateExportError::InvalidPath(_)
            ))
        ));
        assert_eq!(exporter.requested_cursors(), vec![
            opening,
            continuation,
            beyond
        ]);
    }
}
