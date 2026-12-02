use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use crypto::rust::hash::blake2b256::Blake2b256;
use crypto::rust::hash::keccak256::Keccak256;
use crypto::rust::hash::sha_256::Sha256Hasher;
use crypto::rust::public_key::PublicKey;
use crypto::rust::signatures::ed25519::Ed25519;
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
use crypto::rust::signatures::signed::Signed;
use k256::ecdsa::signature::hazmat::PrehashSigner;
use k256::ecdsa::{Signature, SigningKey};
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::g_unforgeable::UnfInstance::{
    GAuthorityIdBody, GDeployerIdBody, GPrincipalIdBody, GPrivateBody,
};
use models::rhoapi::{
    Bundle, CostAuthority, ETuple, Expr, GAuthorityId, GDeployerId, GPrincipalId, GPrivate,
    GUnforgeable, ListParWithRandom, Par, Var,
};
use models::rust::casper::protocol::casper_message;
use models::rust::casper::protocol::casper_message::BlockMessage;
use models::rust::deploy_envelope::{DeployEnvelope, DeployEnvelopeRef};
use models::rust::rholang::implicits::single_expr;
use models::rust::utils::{new_gbool_par, new_gbytearray_par, new_gsys_auth_token_par};
use prost::Message;
use shared::rust::{BitSet, Byte};

// Added by G3 (DR-135, S3b H8): a native recorded reply must be plain data.
use super::accounting::owner_funding::plain_data;
// Added by the ca-canary merge of 2026-11-25 (DR-139 items 18 and 23; step 5; recording format F6).
use super::accounting::rev_stack::store_meter::SpaceStoreMeter;
use super::accounting::{rev_stack, RuntimeBudget};
use super::contract_call::ContractCall;
use super::dispatch::RhoDispatch;
use super::errors::{illegal_argument_error, InterpreterError};
// Changed by the dev merge of 2026-11-18 (DR-138): dev removed the space
// fields (a0b9aa6b7), so the type is unused here.
// use super::execution_space::ExecutionSpace;
use super::ollama_service::{ChatMessage, SharedOllamaService};
use super::openai_service::SharedOpenAIService;
use super::pretty_printer::PrettyPrinter;
use super::registry::registry::Registry;
use super::registry::{semver, versioned_urn};
use super::rho_type::{
    RhoBoolean, RhoByteArray, RhoDeployId, RhoDeployerId, RhoList, RhoName, RhoNumber,
    RhoSingleCustodyId, RhoString, RhoSysAuthToken, RhoUri,
};
use super::util::vault_address::VaultAddress;
use crate::rust::interpreter::chromadb_service::SharedChromaDBService;
#[cfg(feature = "chromadb")]
use crate::rust::interpreter::chromadb_service::{CollectionEntries, Metadata};
#[cfg(feature = "chromadb")]
use crate::rust::interpreter::rho_type::{Extractor, RhoNil};

// See rholang/src/main/scala/coop/rchain/rholang/interpreter/SystemProcesses.scala
// NOTE: Not implementing Logger
pub type RhoSysFunction = Box<
    dyn Fn(
            (Vec<ListParWithRandom>, bool, Vec<Par>),
        ) -> Pin<Box<dyn Future<Output = Result<Vec<Par>, InterpreterError>> + Send>>
        + Send
        + Sync,
>;
pub type RhoDispatchMap = Arc<tokio::sync::RwLock<HashMap<i64, RhoSysFunction>>>;
pub type Name = Par;
pub type Arity = i32;
pub type Remainder = Option<Var>;
pub type BodyRef = i64;
pub type Contract = dyn Fn(Vec<ListParWithRandom>);

#[derive(Clone)]
pub struct InvalidBlocks {
    pub invalid_blocks: Arc<tokio::sync::RwLock<Par>>,
}

impl InvalidBlocks {
    pub fn new() -> Self {
        InvalidBlocks {
            invalid_blocks: Arc::new(tokio::sync::RwLock::new(Par::default())),
        }
    }

    pub async fn set_params(&self, invalid_blocks: Par) -> () {
        let mut lock = self.invalid_blocks.write().await;

        *lock = invalid_blocks;
    }
}

pub fn byte_name(b: Byte) -> Par {
    Par::default().with_unforgeables(vec![GUnforgeable {
        unf_instance: Some(GPrivateBody(GPrivate { id: vec![b] })),
    }])
}

/// Implementation of the `"matchesVersion"` op. Argument is a 2-tuple
/// Par `(pattern_str, version_str)`; both fields are unwrapped, parsed
/// through `semver`, and matched. Returns `false` on any malformed
/// input so Rholang callers can safely skip non-conforming candidates
/// rather than handling per-error states.
fn matches_version(arg: &Par) -> bool {
    let (pat_par, ver_par) = match unapply_tuple2(arg) {
        Some(t) => t,
        None => return false,
    };
    let (Some(pat_str), Some(ver_str)) =
        (RhoString::unapply(&pat_par), RhoString::unapply(&ver_par))
    else {
        return false;
    };
    let (Ok(pattern), Ok(version)) = (
        semver::parse_pattern(&pat_str),
        semver::parse_version(&ver_str),
    ) else {
        return false;
    };
    pattern.matches(&version)
}

/// Implementation of `"selectBestVersion"`. Arg is a 2-tuple
/// `(pattern_str, versions_list)`. Returns the highest matching
/// version as a Rholang string, or `Nil` if none match or input is
/// malformed.
fn select_best_version(arg: &Par) -> Par {
    let Some((pattern_par, versions_par)) = unapply_tuple2(arg) else {
        return Par::default();
    };
    let Some(pattern_str) = RhoString::unapply(&pattern_par) else {
        return Par::default();
    };
    let Ok(pattern) = semver::parse_pattern(&pattern_str) else {
        return Par::default();
    };
    let Some(version_list) = RhoList::unapply(&versions_par) else {
        return Par::default();
    };

    let mut versions = Vec::with_capacity(version_list.len());
    for p in &version_list {
        if let Some(s) = RhoString::unapply(p) {
            if let Ok(v) = semver::parse_version(&s) {
                versions.push(v);
            }
        }
    }

    match pattern.best_match(&versions) {
        Some(best) => RhoString::create_par(best.to_string()),
        None => Par::default(),
    }
}

fn unapply_tuple2(p: &Par) -> Option<(Par, Par)> {
    let expr = single_expr(p)?;
    if let ExprInstance::ETupleBody(ETuple { ps, .. }) = expr.expr_instance? {
        if ps.len() == 2 {
            return Some((ps[0].clone(), ps[1].clone()));
        }
    }
    None
}

/// Encode a parsed versioned-registry URN as a 5-tuple Par for the
/// Rholang surface. Absent fields (`registry` shape) become `Nil`.
fn parsed_urn_to_tuple(parsed: versioned_urn::ParsedUrn) -> Par {
    let opt_string = |s: Option<String>| s.map(RhoString::create_par).unwrap_or_default();
    Par::default().with_exprs(vec![Expr {
        expr_instance: Some(ExprInstance::ETupleBody(ETuple {
            ps: vec![
                RhoString::create_par(parsed.namespace),
                RhoString::create_par(parsed.service_version),
                opt_string(parsed.pub_key),
                opt_string(parsed.project_id),
                opt_string(parsed.project_version),
            ],
            locally_free: Vec::new(),
            connective_used: false,
        })),
    }])
}

pub struct FixedChannels;

impl FixedChannels {
    pub fn stdout() -> Par { byte_name(0) }

    pub fn stdout_ack() -> Par { byte_name(1) }

    pub fn stderr() -> Par { byte_name(2) }

    pub fn stderr_ack() -> Par { byte_name(3) }

    pub fn ed25519_verify() -> Par { byte_name(4) }

    pub fn sha256_hash() -> Par { byte_name(5) }

    pub fn keccak256_hash() -> Par { byte_name(6) }

    pub fn blake2b256_hash() -> Par { byte_name(7) }

    pub fn secp256k1_verify() -> Par { byte_name(8) }

    pub fn get_block_data() -> Par { byte_name(10) }

    pub fn get_invalid_blocks() -> Par { byte_name(11) }

    pub fn vault_address() -> Par { byte_name(12) }

    pub fn deployer_id_ops() -> Par { byte_name(13) }

    pub fn rev_wallet() -> Par { byte_name(69) }

    pub fn rev_genesis() -> Par { byte_name(70) }

    pub fn rev_bond() -> Par { byte_name(71) }

    pub fn rev_bond_admin() -> Par { byte_name(72) }

    pub fn reg_lookup() -> Par { byte_name(14) }

    pub fn reg_insert_random() -> Par { byte_name(15) }

    pub fn reg_insert_signed() -> Par { byte_name(16) }

    pub fn reg_ops() -> Par { byte_name(17) }

    pub fn sys_authtoken_ops() -> Par { byte_name(18) }

    // TODO(Step 6): rename to `reg_v1` and re-URN to `rho:registry:1.0.0`
    // once the public entry point of the Versioned Registry FIP lands.
    // Step 3 uses this byte slot as a test-only handle so RhoSpec can
    // exercise insertVersion / deprecateVersion / approveVersion before
    // the resolver and entry-point are wired up.
    pub fn reg_v1_internal() -> Par { byte_name(19) }

    pub fn gpt4() -> Par { byte_name(20) }

    pub fn dalle3() -> Par { byte_name(21) }

    pub fn text_to_audio() -> Par { byte_name(22) }

    /// Versioned-registry helper URN (parses `rho:lib:…` / `rho:serve:…` /
    /// `rho:registry:…` URNs, also supports the legacy `buildUri` op).
    /// Lives alongside `rho:registry:ops` rather than extending it so the
    /// legacy `Registry.rho` keeps calling the same handler.
    pub fn reg_ops_v1() -> Par { byte_name(23) }

    /// Public versioned-registry entry point (`rho:registry:1.0.0`).
    /// The Rholang-side listener in VersionedRegistry.rho accepts a
    /// `(returnCh, notifyCh)` pair and replies with `bundle+{v1Api}` for
    /// the v1 API surface (insertVersion / deprecateVersion /
    /// approveVersion / lookupVersion). The test-only
    /// `rho:registry:v1:internal` URN (at byte 19) stays in place during
    /// the rollout; a follow-up cleanup commit will remove it.
    pub fn reg_v1() -> Par { byte_name(24) }

    pub fn dev_null() -> Par { byte_name(26) }

    pub fn abort() -> Par { byte_name(27) }

    pub fn ollama_chat() -> Par { byte_name(28) }

    pub fn ollama_generate() -> Par { byte_name(29) }

    pub fn ollama_models() -> Par { byte_name(30) }

    pub fn deploy_data() -> Par { byte_name(31) }

    pub fn chroma_create_collection() -> Par { byte_name(32) }

    pub fn chroma_get_collection_meta() -> Par { byte_name(33) }

    pub fn chroma_upsert_entries() -> Par { byte_name(34) }

    pub fn chroma_query() -> Par { byte_name(35) }

    pub fn chroma_delete_documents() -> Par { byte_name(36) }

    /// Unified URN-binding dispatcher. The handler `registry_lookup`
    /// (see below) serves any URN: legacy URNs are resolved by
    /// consulting `ProcessContext::urn_map`; versioned URNs
    /// (`rho:lib:…` / `rho:serve:…` / `rho:registry:<ver>`) are
    /// delegated to the Rholang-side `lookupVersion` contract on the
    /// v1 API channel; unknown URNs raise a runtime error.
    ///
    /// Registered under `rho:internal:registry_lookup` so the upcoming
    /// `eval_new` rewrite (a follow-up commit) can target it via that
    /// URN. Exposed publicly for now to make the handler testable;
    /// future cleanup may hide it behind the byte_name once eval_new
    /// stops needing to resolve URNs through `urn_map` itself.
    pub fn registry_lookup() -> Par { byte_name(37) }

    // -----------------------------------------------------------
    // Fileio handlers — `rho:io:fs:native:*` URN space.
    //
    // Byte-name identifiers match fileio's assignment (see Wave 4
    // triage plan).  Numbering has intentional gaps so sibling
    // fs_* handlers land at their fileio-canonical slots as later
    // slices port them (fs_open at 38, fs_close at 39, ...,
    // fs_lock_range at 62, etc.).
    // -----------------------------------------------------------

    /// `rho:io:fs:native:1.0.0/quarantine` — safe_descend_verified
    /// echo of the caller-supplied joined path.  Non-verifying
    /// lifecycle helper (slice 4.12).
    pub fn fs_quarantine() -> Par { byte_name(61) }

    /// `rho:io:fs:native:1.0.0/close` — fd release + Phase-2
    /// shadow-remove on replay.  Non-verifying lifecycle
    /// (slice 4.13).
    pub fn fs_close() -> Par { byte_name(39) }

    /// `rho:io:fs:native:1.0.0/flush` — fsync (data + metadata) on
    /// an open fd.  Non-verifying observation (slice 4.14).
    pub fn fs_flush() -> Par { byte_name(50) }

    /// `rho:io:fs:native:1.0.0/tell` — current fd position
    /// (`lseek(SEEK_CUR, 0)`).  Non-verifying observation
    /// (slice 4.15).
    pub fn fs_tell() -> Par { byte_name(47) }

    /// `rho:io:fs:native:1.0.0/seek` — move fd position
    /// (`lseek(off, whence)`).  Verifying observation; advances
    /// shadow position via the `journal` hook (slice 4.16).
    pub fn fs_seek() -> Par { byte_name(46) }

    /// `rho:io:fs:native:1.0.0/size` — fd-based size via
    /// `fstat`.  Verifying observation (slice 4.17).
    pub fn fs_size() -> Par { byte_name(48) }

    /// `rho:io:fs:native:1.0.0/exists` — path-based existence check
    /// via `openat(O_NOFOLLOW)` + metadata.  Verifying observation
    /// (slice 4.18).
    pub fn fs_exists() -> Par { byte_name(52) }

    /// `rho:io:fs:native:1.0.0/stat` — path-based file/dir metadata
    /// via `openat(O_NOFOLLOW)` + metadata.  Returns a stat record
    /// with cmode-gated host-transient field stripping.  Verifying
    /// observation (slice 4.19).
    pub fn fs_stat() -> Par { byte_name(51) }

    /// `rho:io:fs:native:1.0.0/read` — sequential fd-based read via
    /// `libc::read`.  Verifying observation with
    /// length-parameterized cost; advances shadow position by
    /// bytes returned on all paths (slice 4.20).
    pub fn fs_read() -> Par { byte_name(42) }

    /// `rho:io:fs:native:1.0.0/readAt` — positional fd-based read
    /// via `libc::pread`.  Verifying observation with
    /// length-parameterized cost; does NOT advance shadow
    /// position per POSIX pread semantics (slice 4.21).
    pub fn fs_read_at() -> Par { byte_name(43) }

    /// `rho:io:fs:native:1.0.0/entriesStreamClose` — release a
    /// directory-entries stream fd + Phase-2 shadow-remove on
    /// replay.  Non-verifying stream lifecycle (slice 4.22).
    pub fn fs_entries_stream_close() -> Par { byte_name(68) }

    /// `rho:io:fs:native:1.0.0/truncate` — fd-based truncate via
    /// `libc::ftruncate`.  Verifying mutation; constant cost.
    /// First Mutation-family handler on dev (slice 4.24).
    pub fn fs_truncate() -> Par { byte_name(49) }

    /// `rho:io:fs:native:1.0.0/chmod` — path-based chmod via
    /// `safe_descend_verified` + `fchmodat` (AT_SYMLINK_NOFOLLOW).
    /// Verifying mutation; constant cost.  First path-mutation
    /// handler on dev (slice 4.25).
    pub fn fs_chmod() -> Par { byte_name(59) }

    /// `rho:io:fs:native:1.0.0/rename` — two-endpoint path rename
    /// via `safe_descend_verified` × 2 + `renameat`.  Verifying
    /// mutation; cross-device moves surface as FSERR_CROSS_DEVICE.
    /// First two-endpoint mutation handler on dev (slice 4.26).
    pub fn fs_rename() -> Par { byte_name(55) }

    /// `rho:io:fs:native:1.0.0/chown` — path-based chown via
    /// `safe_descend_verified` + `fchownat` (AT_SYMLINK_NOFOLLOW).
    /// NON-verifying mutation; Consensus caps rejected at
    /// parse_content (NSS mapping host-local).  Added by slice 4.27.
    pub fn fs_chown() -> Par { byte_name(60) }

    /// `rho:io:fs:native:1.0.0/removeFile` — path-based unlink via
    /// `safe_descend_verified` + `unlinkat` under the LockRegistry
    /// unlink gate.  Verifying mutation; Consensus + locked
    /// returns `FSERR_BUSY`.  Added by slice 4.28.
    pub fn fs_remove_file() -> Par { byte_name(57) }

    /// `rho:io:fs:native:1.0.0/entriesStreamOpen` — allocate a
    /// stream fd, `openat` + `fdopendir` under
    /// `safe_descend_verified`.  Non-verifying stream lifecycle;
    /// Consensus caps rejected at parse_content (Phase-2 ban:
    /// readdir order fs-dependent).  Added by slice 4.29.
    pub fn fs_entries_stream_open() -> Par { byte_name(66) }

    /// `rho:io:fs:native:1.0.0/entriesStreamNext` — advance a
    /// stream fd one entry via `readdir`; two-event cost (setup
    /// + per-entry supplement).  First handler on dev to
    /// activate `post_reply_supplement`.  Added by slice 4.30.
    pub fn fs_entries_stream_next() -> Par { byte_name(67) }

    /// `rho:io:fs:native:1.0.0/entries` — bulk directory
    /// enumeration (sorted, deterministic).  Verifying
    /// observation with two-event cost (setup + per-entry).
    /// Added by slice 4.31.
    pub fn fs_entries() -> Par { byte_name(53) }

    /// `rho:io:fs:native:1.0.0/open` — allocate a FileHandle via
    /// `safe_open_verified` + Phase-2 real-open on Consensus
    /// caps.  Non-verifying lifecycle.  Shadow-insert on replay
    /// at leader's cached fd (load-bearing for Phase-2 fd-based
    /// re-execute ops).  Added by slice 4.32.
    pub fn fs_open() -> Par { byte_name(40) }

    /// `rho:io:fs:native:1.0.0/copyFile` — two-endpoint byte-count
    /// copy via `safe_open_verified` + `std::io::copy`.  Verifying
    /// mutation; reply carries bytes-copied via `ok_u64`.  Added
    /// by slice 4.33.
    pub fn fs_copy_file() -> Par { byte_name(56) }

    /// `rho:io:fs:native:1.0.0/lockRange` — range-based advisory
    /// lock acquire via `LockRegistry::try_acquire_range_wait`.
    /// Non-verifying lock lifecycle; minted LockId is consensus-
    /// observable.  First Lock-family handler on dev (slice 4.34).
    pub fn fs_lock_range() -> Par { byte_name(62) }

    /// `rho:io:fs:native:1.0.0/lockSequential` — whole-file
    /// sequential (exclusive) lock acquire via
    /// `LockRegistry::try_acquire_sequential_wait`.  Non-verifying;
    /// LockId consensus-observable.  Added by slice 4.35.
    pub fn fs_lock_sequential() -> Par { byte_name(63) }

    /// `rho:io:fs:native:1.0.0/releaseLock` — release a held
    /// lock by `LockId` with holder-identity check.  Non-
    /// verifying; pure LockRegistry op.  Added by slice 4.36.
    pub fn fs_release_lock() -> Par { byte_name(64) }

    /// `rho:io:fs:native:1.0.0/releaseAllForHolder` — deploy-end
    /// sweep: cancel all parked waiters for this holder, then
    /// release all held locks.  Non-verifying.  Added by slice
    /// 4.37.
    pub fn fs_release_all_for_holder() -> Par { byte_name(65) }

    /// `rho:io:fs:native:1.0.0/write` — fd + ByteArray; libc::write
    /// to the shadow fd under spawn_blocking.  Verifying length-
    /// parameterized mutation (single-event incremental cost +
    /// H-6 reserve-then-finalize with partial-write patch).  Added
    /// by slice 4.38.
    pub fn fs_write() -> Par { byte_name(44) }

    /// `rho:io:fs:native:1.0.0/writeAt` — fd + offset + ByteArray;
    /// libc::pwrite under spawn_blocking.  Same shape as fs_write
    /// but with positional semantics: no shadow position advance
    /// (POSIX pwrite doesn't move the OS-fd position).  Added by
    /// slice 4.39.  Mutation family 8/8 complete.
    pub fn fs_write_at() -> Par { byte_name(45) }

    /// `rho:io:fs:native:1.0.0/removeDir` — trait-exempt handler
    /// (see `handler_trait::fs_handler` module docstring, "trait-
    /// exempt handler (fs_remove_dir)").  Four divergence reply
    /// shapes that don't fit the `FsHandler` trait; the handler
    /// is `FsProcesses::fs_remove_dir` (ported in slices 5.136-5.141)
    /// with a dedicated dispatcher registration (slice 5.142).
    /// The URN + fixed channel were registered at slice 5.43 so
    /// FsGenesis composition (slice 5.36) could
    /// `new fsRemoveDir(`rho:io:fs:native:1.0.0/removeDir`)`
    /// without tripping `eval_new`'s "No value set for URN" check,
    /// even before the real handler landed.
    pub fn fs_remove_dir() -> Par { byte_name(58) }

    /// `rho:io:fs:native:1.0.0/mkdir` — directory creation.
    /// Signature `(root, rel, mode: Int, parents: Bool, cmode)`.
    /// `parents = true` mirrors Node.js `fs.mkdir(..., {recursive:
    /// true})`: EEXIST on a directory is success, intermediate
    /// parents are created automatically.  `parents = false`:
    /// EEXIST is `FSERR_EXISTS`, missing parent is
    /// `FSERR_NOT_FOUND`.  Verifying mutation; constant cost.
    pub fn fs_mkdir() -> Par { byte_name(41) }
}

pub struct BodyRefs;

impl BodyRefs {
    pub const STDOUT: i64 = 0;
    pub const STDOUT_ACK: i64 = 1;
    pub const STDERR: i64 = 2;
    pub const STDERR_ACK: i64 = 3;
    pub const ED25519_VERIFY: i64 = 4;
    pub const SHA256_HASH: i64 = 5;
    pub const KECCAK256_HASH: i64 = 6;
    pub const BLAKE2B256_HASH: i64 = 7;
    pub const SECP256K1_VERIFY: i64 = 9;
    pub const GET_BLOCK_DATA: i64 = 11;
    pub const GET_INVALID_BLOCKS: i64 = 12;
    pub const VAULT_ADDRESS: i64 = 13;
    pub const DEPLOYER_ID_OPS: i64 = 14;
    pub const REV_WALLET: i64 = 69;
    pub const REV_GENESIS: i64 = 70;
    pub const REV_BOND: i64 = 71;
    pub const REV_BOND_ADMIN: i64 = 72;
    pub const REG_OPS: i64 = 15;
    pub const SYS_AUTHTOKEN_OPS: i64 = 16;
    pub const REG_OPS_V1: i64 = 17;
    pub const GPT4: i64 = 18;
    pub const DALLE3: i64 = 19;
    pub const TEXT_TO_AUDIO: i64 = 20;
    pub const DEV_NULL: i64 = 24;
    pub const ABORT: i64 = 25;
    pub const OLLAMA_CHAT: i64 = 26;
    pub const OLLAMA_GENERATE: i64 = 27;
    pub const OLLAMA_MODELS: i64 = 28;
    pub const DEPLOY_DATA: i64 = 29;
    pub const CHROMA_CREATE_COLLECTION: i64 = 32;
    pub const CHROMA_GET_COLLECTION_META: i64 = 33;
    pub const CHROMA_UPSERT_ENTRIES: i64 = 34;
    pub const CHROMA_QUERY: i64 = 35;
    pub const CHROMA_DELETE_DOCUMENTS: i64 = 36;
    pub const REGISTRY_LOOKUP: i64 = 30;

    // Fileio handlers — see `FixedChannels` above for the URN
    // space.  Numbering matches fileio's BodyRefs assignment; gaps
    // reserve slots for sibling fs_* handlers landing in future
    // slices (fs_open = 38, fs_close = 39, ..., fs_lock_range = 62,
    // etc.).

    /// `rho:io:fs:native:1.0.0/quarantine` body-ref (slice 4.12).
    pub const FS_QUARANTINE: i64 = 61;

    /// `rho:io:fs:native:1.0.0/close` body-ref (slice 4.13).
    pub const FS_CLOSE: i64 = 39;

    /// `rho:io:fs:native:1.0.0/flush` body-ref (slice 4.14).
    pub const FS_FLUSH: i64 = 50;

    /// `rho:io:fs:native:1.0.0/tell` body-ref (slice 4.15).
    pub const FS_TELL: i64 = 47;

    /// `rho:io:fs:native:1.0.0/seek` body-ref (slice 4.16).
    pub const FS_SEEK: i64 = 46;

    /// `rho:io:fs:native:1.0.0/size` body-ref (slice 4.17).
    pub const FS_SIZE: i64 = 48;

    /// `rho:io:fs:native:1.0.0/exists` body-ref (slice 4.18).
    pub const FS_EXISTS: i64 = 52;

    /// `rho:io:fs:native:1.0.0/stat` body-ref (slice 4.19).
    pub const FS_STAT: i64 = 51;

    /// `rho:io:fs:native:1.0.0/read` body-ref (slice 4.20).
    pub const FS_READ: i64 = 42;

    /// `rho:io:fs:native:1.0.0/readAt` body-ref (slice 4.21).
    pub const FS_READ_AT: i64 = 43;

    /// `rho:io:fs:native:1.0.0/entriesStreamClose` body-ref
    /// (slice 4.22).
    pub const FS_ENTRIES_STREAM_CLOSE: i64 = 68;

    /// `rho:io:fs:native:1.0.0/truncate` body-ref (slice 4.24).
    pub const FS_TRUNCATE: i64 = 49;

    /// `rho:io:fs:native:1.0.0/chmod` body-ref (slice 4.25).
    pub const FS_CHMOD: i64 = 59;

    /// `rho:io:fs:native:1.0.0/rename` body-ref (slice 4.26).
    pub const FS_RENAME: i64 = 55;

    /// `rho:io:fs:native:1.0.0/chown` body-ref (slice 4.27).
    pub const FS_CHOWN: i64 = 60;

    /// `rho:io:fs:native:1.0.0/removeFile` body-ref (slice 4.28).
    pub const FS_REMOVE_FILE: i64 = 57;

    /// `rho:io:fs:native:1.0.0/entriesStreamOpen` body-ref
    /// (slice 4.29).
    pub const FS_ENTRIES_STREAM_OPEN: i64 = 66;

    /// `rho:io:fs:native:1.0.0/entriesStreamNext` body-ref
    /// (slice 4.30).
    pub const FS_ENTRIES_STREAM_NEXT: i64 = 67;

    /// `rho:io:fs:native:1.0.0/entries` body-ref (slice 4.31).
    pub const FS_ENTRIES: i64 = 53;

    /// `rho:io:fs:native:1.0.0/open` body-ref (slice 4.32).
    pub const FS_OPEN: i64 = 40;

    /// `rho:io:fs:native:1.0.0/copyFile` body-ref (slice 4.33).
    pub const FS_COPY_FILE: i64 = 56;

    /// `rho:io:fs:native:1.0.0/lockRange` body-ref (slice 4.34).
    pub const FS_LOCK_RANGE: i64 = 62;

    /// `rho:io:fs:native:1.0.0/lockSequential` body-ref
    /// (slice 4.35).
    pub const FS_LOCK_SEQUENTIAL: i64 = 63;

    /// `rho:io:fs:native:1.0.0/releaseLock` body-ref
    /// (slice 4.36).
    pub const FS_RELEASE_LOCK: i64 = 64;

    /// `rho:io:fs:native:1.0.0/releaseAllForHolder` body-ref
    /// (slice 4.37).
    pub const FS_RELEASE_ALL_FOR_HOLDER: i64 = 65;

    /// `rho:io:fs:native:1.0.0/write` body-ref (slice 4.38).
    pub const FS_WRITE: i64 = 44;

    /// `rho:io:fs:native:1.0.0/writeAt` body-ref (slice 4.39).
    pub const FS_WRITE_AT: i64 = 45;

    /// `rho:io:fs:native:1.0.0/removeDir` body-ref — trait-exempt
    /// handler.  Registered for URN resolution at genesis composition
    /// time (slice 5.43); real dispatcher wiring landed in slice
    /// 5.142 (URN swap from stub to `FsProcesses::fs_remove_dir`).
    /// See `FixedChannels::fs_remove_dir` above.
    pub const FS_REMOVE_DIR: i64 = 58;

    /// `rho:io:fs:native:1.0.0/mkdir` body-ref.  Uses the free slot
    /// at 41 (previously a gap between FS_OPEN=40 and FS_READ=42).
    pub const FS_MKDIR: i64 = 41;
}

pub fn non_deterministic_ops() -> HashSet<i64> {
    HashSet::from([
        BodyRefs::GPT4,
        BodyRefs::DALLE3,
        BodyRefs::TEXT_TO_AUDIO,
        BodyRefs::OLLAMA_CHAT,
        BodyRefs::OLLAMA_GENERATE,
        BodyRefs::OLLAMA_MODELS,
        BodyRefs::CHROMA_QUERY,
        // File I/O: every fs_* syscall reply must be replay-cached so a
        // follower's Oracular-echo path (dispatch_via_trait step 4) sees
        // byte-identical `previous_output` and produces a matching
        // ack-channel Produce hash.  Without this, the leader's recorded
        // Produce events carry output_value=[] (mark_as_non_deterministic
        // never runs), the follower echoes empty data on ack, the hash
        // diverges from the recorded one, the downstream Rholang
        // for-binding never fires, and check_replay_data trips with
        // UnusedCommEvent.  See fileio_replay_spec.rs for the
        // regression harness.
        BodyRefs::FS_OPEN,
        BodyRefs::FS_CLOSE,
        BodyRefs::FS_READ,
        BodyRefs::FS_READ_AT,
        BodyRefs::FS_WRITE,
        BodyRefs::FS_WRITE_AT,
        BodyRefs::FS_SEEK,
        BodyRefs::FS_TELL,
        BodyRefs::FS_SIZE,
        BodyRefs::FS_TRUNCATE,
        BodyRefs::FS_FLUSH,
        BodyRefs::FS_STAT,
        BodyRefs::FS_EXISTS,
        BodyRefs::FS_ENTRIES,
        BodyRefs::FS_RENAME,
        BodyRefs::FS_COPY_FILE,
        BodyRefs::FS_REMOVE_FILE,
        BodyRefs::FS_REMOVE_DIR,
        BodyRefs::FS_CHMOD,
        BodyRefs::FS_CHOWN,
        BodyRefs::FS_QUARANTINE,
        BodyRefs::FS_LOCK_RANGE,
        BodyRefs::FS_LOCK_SEQUENTIAL,
        BodyRefs::FS_RELEASE_LOCK,
        BodyRefs::FS_RELEASE_ALL_FOR_HOLDER,
        BodyRefs::FS_ENTRIES_STREAM_OPEN,
        BodyRefs::FS_ENTRIES_STREAM_NEXT,
        BodyRefs::FS_ENTRIES_STREAM_CLOSE,
        BodyRefs::FS_MKDIR,
    ])
}

/// Added by DR-114: the processes that native funded execution records and
/// replays. It extends dev's `non_deterministic_ops` with the four Chroma
/// processes that dev also runs in replay (U5, oracle mode). The legacy path
/// keeps calling `non_deterministic_ops`.
pub fn is_native_recorded_op(body_ref: BodyRef) -> bool {
    static DEV_RECORDED_OPS: std::sync::LazyLock<HashSet<i64>> =
        std::sync::LazyLock::new(non_deterministic_ops);
    is_native_service_op(body_ref) || DEV_RECORDED_OPS.contains(&body_ref)
}

fn is_native_service_op(body_ref: BodyRef) -> bool {
    matches!(
        body_ref,
        BodyRefs::GPT4
            | BodyRefs::DALLE3
            | BodyRefs::TEXT_TO_AUDIO
            | BodyRefs::OLLAMA_CHAT
            | BodyRefs::OLLAMA_GENERATE
            | BodyRefs::OLLAMA_MODELS
            // Changed by the ca-canary merge of 2026-11-25: dev 3eaa3df71
            // removed grpcTell.
            // | BodyRefs::GRPC_TELL
            | BodyRefs::CHROMA_QUERY
            | BodyRefs::CHROMA_GET_COLLECTION_META
            | BodyRefs::CHROMA_CREATE_COLLECTION
            | BodyRefs::CHROMA_UPSERT_ENTRIES
            | BodyRefs::CHROMA_DELETE_DOCUMENTS
    )
}

/// Added by DR-114: the processes that take the native path: the recorded
/// set and the four print processes.
fn is_native_external_process(body_ref: BodyRef) -> bool {
    is_native_service_op(body_ref)
        || matches!(
            body_ref,
            BodyRefs::STDOUT | BodyRefs::STDOUT_ACK | BodyRefs::STDERR | BodyRefs::STDERR_ACK
        )
}

// Added by DR-114: the codes of a native external-service failure reply. The
// message is fixed text that names the process. It never carries the
// provider's text, because provider errors can echo masked keys.
const EXT_BAD_ARG: super::io::errors::FserrCode = super::io::errors::FserrCode("EXT_BAD_ARG");
const EXT_FAILED: super::io::errors::FserrCode = super::io::errors::FserrCode("EXT_FAILED");
const EXT_OUTPUT_TOO_LARGE: super::io::errors::FserrCode =
    super::io::errors::FserrCode("EXT_OUTPUT_TOO_LARGE");

/// Added by DR-114: the outcome of one external-service call in native play.
enum NativeCallOutcome {
    /// The service answered. The reply is dev's bare value.
    Reply(Vec<Par>),
    /// The call is well shaped, but an argument has the wrong content.
    BadArgument,
    /// The service failed or is disabled.
    Failed,
}

/// Added by DR-114: the name, the arity and the acknowledgement of each
/// recorded process.
fn native_recorded_signature(
    body_ref: BodyRef,
) -> Result<(&'static str, usize, bool), InterpreterError> {
    Ok(match body_ref {
        BodyRefs::GPT4 => ("gpt4", 2, true),
        BodyRefs::DALLE3 => ("dalle3", 2, true),
        BodyRefs::TEXT_TO_AUDIO => ("text_to_audio", 2, true),
        BodyRefs::OLLAMA_CHAT => ("ollama_chat", 3, true),
        BodyRefs::OLLAMA_GENERATE => ("ollama_generate", 3, true),
        BodyRefs::OLLAMA_MODELS => ("ollama_models", 1, true),
        // Changed by the ca-canary merge of 2026-11-25: dev 3eaa3df71 removed
        // grpcTell, the one recorded process without an acknowledgement.
        // BodyRefs::GRPC_TELL => ("grpc_tell", 3, false),
        BodyRefs::CHROMA_QUERY => ("chroma_query", 3, true),
        BodyRefs::CHROMA_GET_COLLECTION_META => ("chroma_get_collection_meta", 2, true),
        BodyRefs::CHROMA_CREATE_COLLECTION => ("chroma_create_collection", 4, true),
        BodyRefs::CHROMA_UPSERT_ENTRIES => ("chroma_upsert_entries", 3, true),
        BodyRefs::CHROMA_DELETE_DOCUMENTS => ("chroma_delete_documents", 3, true),
        other => {
            return Err(InterpreterError::BugFoundError(format!(
                "native recorded call: unknown process {other}"
            )))
        }
    })
}

/// Added by DR-114: a `[false, code, message]` failure reply.
fn native_failure_reply(name: &str, code: super::io::errors::FserrCode, text: &str) -> Par {
    super::io::response::err(code, format!("{name}: {text}"))
}

/// Added by G3 (DR-135, S3b H8): the reply that native play records for the
/// service reply `reply` of process `name`. A reply that is not plain data
/// becomes the paid `EXT_FAILED` failure reply before the size fold and the
/// record-room take, so it takes no room. No code names a bad output, so the
/// failure code is the general one. A plain reply takes its bytes of the
/// record room, as in DR-114.
pub(crate) fn native_played_reply(name: &str, reply: Vec<Par>, cost: &RuntimeBudget) -> Vec<Par> {
    if !reply.iter().all(plain_data) {
        return vec![native_failure_reply(
            name,
            EXT_FAILED,
            "external output is not plain data",
        )];
    }
    let bytes = reply.iter().try_fold(0_u64, |total, par| {
        u64::try_from(par.encoded_len())
            .ok()
            .and_then(|bytes| bytes.checked_add(64))
            .and_then(|bytes| total.checked_add(bytes))
    });
    match bytes {
        Some(bytes) if cost.take_native_record_room(bytes) => reply,
        _ => vec![native_failure_reply(
            name,
            EXT_OUTPUT_TOO_LARGE,
            "external output exceeds the record room",
        )],
    }
}

#[derive(Clone)]
pub struct ProcessContext {
    // Changed by the dev merge of 2026-11-18 (DR-138): dev removed the space
    // (a0b9aa6b7), and system replies go through the reducer.
    // pub space: ExecutionSpace,
    pub dispatcher: RhoDispatch,
    pub block_data: Arc<tokio::sync::RwLock<BlockData>>,
    pub invalid_blocks: InvalidBlocks,
    pub deploy_data: Arc<tokio::sync::RwLock<DeployData>>,
    /// The runtime's URN → Par binding table, shared with
    /// `DebruijnInterpreter`. Plumbed in so a future
    /// `registry_lookup` system process can serve legacy URNs by
    /// consulting it directly instead of duplicating the table.
    pub urn_map: Arc<HashMap<String, Par>>,
    pub system_processes: SystemProcesses,
    pub cost: RuntimeBudget,
}

impl ProcessContext {
    pub fn create(
        // Changed by the dev merge of 2026-11-18 (DR-138): dev removed the space
        // (a0b9aa6b7), and system replies go through the reducer.
        // space: ExecutionSpace,
        dispatcher: RhoDispatch,
        block_data: Arc<tokio::sync::RwLock<BlockData>>,
        invalid_blocks: InvalidBlocks,
        deploy_data: Arc<tokio::sync::RwLock<DeployData>>,
        urn_map: Arc<HashMap<String, Par>>,
        openai_service: SharedOpenAIService,
        ollama_service: SharedOllamaService,
        chromadb_service: SharedChromaDBService,
        cost: RuntimeBudget,
        urn_phase: UrnPhase,
    ) -> Self {
        ProcessContext {
            dispatcher: dispatcher.clone(),
            block_data: block_data.clone(),
            invalid_blocks,
            deploy_data: deploy_data.clone(),
            urn_map: urn_map.clone(),
            system_processes: SystemProcesses::create(
                dispatcher,
                block_data,
                deploy_data,
                urn_map,
                openai_service,
                ollama_service,
                chromadb_service,
                urn_phase,
            ),
            cost,
        }
    }
}

pub struct Definition {
    pub urn: String,
    pub fixed_channel: Name,
    pub arity: Arity,
    pub body_ref: BodyRef,
    pub handler: Box<
        dyn FnMut(
                ProcessContext,
            ) -> Box<
                dyn Fn(
                        (Vec<ListParWithRandom>, bool, Vec<Par>),
                    )
                        -> Pin<Box<dyn Future<Output = Result<Vec<Par>, InterpreterError>> + Send>>
                    + Send
                    + Sync,
            > + Send,
    >,
    pub remainder: Remainder,
}

impl Definition {
    pub fn new(
        urn: String,
        fixed_channel: Name,
        arity: Arity,
        body_ref: BodyRef,
        handler: Box<
            dyn FnMut(
                    ProcessContext,
                ) -> Box<
                    dyn Fn(
                            (Vec<ListParWithRandom>, bool, Vec<Par>),
                        ) -> Pin<
                            Box<dyn Future<Output = Result<Vec<Par>, InterpreterError>> + Send>,
                        > + Send
                        + Sync,
                > + Send,
        >,
        remainder: Remainder,
    ) -> Self {
        Definition {
            urn,
            fixed_channel,
            arity,
            body_ref,
            handler,
            remainder,
        }
    }

    pub fn to_dispatch_table(
        &mut self,
        context: ProcessContext,
    ) -> (
        BodyRef,
        Box<
            dyn Fn(
                    (Vec<ListParWithRandom>, bool, Vec<Par>),
                )
                    -> Pin<Box<dyn Future<Output = Result<Vec<Par>, InterpreterError>> + Send>>
                + Send
                + Sync,
        >,
    ) {
        // Changed by DR-114: native funded execution records and replays
        // external outputs instead of banning them (U1-U3, PM:354-389, File I/O
        // oracle mode). The legacy path still runs dev's handlers.
        // let forbidden = matches!(
        //     self.body_ref,
        //     BodyRefs::STDOUT
        //         | BodyRefs::STDOUT_ACK
        //         | BodyRefs::STDERR
        //         | BodyRefs::STDERR_ACK
        //         | BodyRefs::GPT4
        //         | BodyRefs::DALLE3
        //         | BodyRefs::TEXT_TO_AUDIO
        //         | BodyRefs::GRPC_TELL
        //         | BodyRefs::OLLAMA_CHAT
        //         | BodyRefs::OLLAMA_GENERATE
        //         | BodyRefs::OLLAMA_MODELS
        //         | BodyRefs::CHROMA_CREATE_COLLECTION
        //         | BodyRefs::CHROMA_GET_COLLECTION_META
        //         | BodyRefs::CHROMA_UPSERT_ENTRIES
        //         | BodyRefs::CHROMA_QUERY
        //         | BodyRefs::CHROMA_DELETE_DOCUMENTS
        // );
        let native = is_native_external_process(self.body_ref);
        let body_ref = self.body_ref;
        let cost = context.cost.clone();
        let native_processes = context.system_processes.clone();
        let handler = (self.handler)(context);
        (
            self.body_ref,
            Box::new(move |args| {
                // Changed by DR-114: see above.
                // if forbidden && cost.native_execution_active() {
                //     Box::pin(async {
                //         Err(InterpreterError::ReduceError(
                //             "native funded execution forbids external service calls".to_string(),
                //         ))
                //     })
                // } else {
                //     handler(args)
                // }
                if native && cost.native_execution_active() {
                    let processes = native_processes.clone();
                    let cost = cost.clone();
                    Box::pin(
                        async move { processes.native_external_call(body_ref, args, &cost).await },
                    )
                } else {
                    handler(args)
                }
            }),
        )
    }

    pub fn to_urn_map(&self) -> (String, Par) {
        let bundle: Par = Par::default().with_bundles(vec![Bundle {
            body: Some(self.fixed_channel.clone()),
            write_flag: true,
            read_flag: false,
        }]);

        (self.urn.clone(), bundle)
    }

    pub fn to_proc_defs(&self) -> (Name, Arity, Remainder, BodyRef) {
        (
            self.fixed_channel.clone(),
            self.arity,
            self.remainder.clone(),
            self.body_ref.clone(),
        )
    }
}

#[derive(Clone)]
pub struct BlockData {
    pub time_stamp: i64,
    pub block_number: i64,
    pub sender: PublicKey,
    pub seq_num: i32,
}

impl BlockData {
    pub fn empty() -> Self {
        BlockData {
            block_number: 0,
            sender: PublicKey::from_bytes(&hex::decode("00").unwrap()),
            seq_num: 0,
            time_stamp: 0,
        }
    }

    pub fn from_block(template: &BlockMessage) -> Self {
        BlockData {
            time_stamp: template.header.timestamp,
            block_number: template.body.state.block_number,
            sender: PublicKey::from_bytes(&template.sender),
            seq_num: template.seq_num,
        }
    }
}

#[derive(Clone)]
pub enum DeployAuthority {
    Legacy(PublicKey),
    Principal(GPrincipalId),
    Compound(GAuthorityId),
}

#[derive(Clone)]
pub struct DeployData {
    pub timestamp: i64,
    pub authority: DeployAuthority,
    pub deploy_id: Vec<u8>,
}

impl DeployData {
    pub fn empty() -> Self {
        DeployData {
            timestamp: 0,
            authority: DeployAuthority::Legacy(PublicKey::from_bytes(&[0])),
            deploy_id: vec![0],
        }
    }

    pub fn from_deploy(template: &Signed<casper_message::DeployData>) -> Self {
        DeployData {
            timestamp: template.data.time_stamp,
            authority: DeployAuthority::Legacy(template.pk.clone()),
            deploy_id: template.sig.to_vec(),
        }
    }

    pub fn from_cosigned(
        template: &crypto::rust::signatures::signed::Cosigned<
            models::rust::cost_deploy_data::DeployData,
        >,
    ) -> Self {
        if template.is_envelope_bound() {
            let identity = template
                .envelope_commitment()
                .expect("validated protocol-v6 envelope identity");
            return Self::from_bound(template, template.data.time_stamp, &identity);
        }
        let primary = template.primary();
        DeployData {
            timestamp: template.data.time_stamp,
            authority: DeployAuthority::Legacy(primary.pk.clone()),
            deploy_id: primary.sig.to_vec(),
        }
    }

    pub fn from_envelope(template: &DeployEnvelope) -> Self {
        let timestamp = template.body().time_stamp;
        let identity = template.identity().as_bytes();
        match template.view() {
            DeployEnvelopeRef::Legacy(_) => Self {
                timestamp,
                authority: DeployAuthority::Legacy(template.primary().pk.clone()),
                deploy_id: template.identity().as_bytes().to_vec(),
            },
            DeployEnvelopeRef::BodyV61(template) => Self::from_bound(template, timestamp, identity),
            DeployEnvelopeRef::Funded(template) => Self::from_bound(template, timestamp, identity),
            DeployEnvelopeRef::OfferedFunded(template) => {
                Self::from_bound(template, timestamp, identity)
            }
        }
    }

    fn from_bound<A>(
        template: &crypto::rust::signatures::signed::Cosigned<A>,
        timestamp: i64,
        identity: &[u8],
    ) -> Self
    where
        A: std::fmt::Debug + serde::Serialize + crypto::rust::signatures::signed::ToMessage,
    {
        let selected = template
            .selected_signers_v61()
            .expect("validated protocol-v6 selected signers");
        let authority = if let [signer] = selected.as_slice() {
            DeployAuthority::Principal(GPrincipalId {
                key_family: 1,
                public_key: signer.pk.bytes.to_vec(),
            })
        } else {
            DeployAuthority::Compound(GAuthorityId {
                id: models::rust::normalizer_env::authority_id_v61(&selected),
            })
        };
        Self {
            timestamp,
            authority,
            deploy_id: identity.to_vec(),
        }
    }
}

#[derive(Clone)]
pub struct UrnPhase {
    pub fs_native_filtered: Arc<std::sync::atomic::AtomicBool>,
    pub genesis: Arc<std::sync::atomic::AtomicBool>,
}

impl UrnPhase {
    pub fn refusal(
        &self,
        urn: &str,
        resolved: Option<&Par>,
        authority: &CostAuthority,
    ) -> Option<String> {
        urn_refusal(
            urn,
            resolved,
            self.fs_native_filtered
                .load(std::sync::atomic::Ordering::Acquire),
            self.genesis.load(std::sync::atomic::Ordering::Acquire),
            in_process_region(authority),
        )
    }

    pub fn is_genesis(&self) -> bool { self.genesis.load(std::sync::atomic::Ordering::Acquire) }
}

pub fn genesis_only_channels() -> [Par; 2] {
    [
        FixedChannels::rev_genesis(),
        FixedChannels::rev_bond_admin(),
    ]
}

pub fn runner_context_channels() -> [Par; 2] {
    [
        FixedChannels::get_block_data(),
        FixedChannels::deploy_data(),
    ]
}

pub fn resolved_channel(value: &Par) -> Option<&Par> {
    match value.bundles.as_slice() {
        [bundle] if value.sends.is_empty() && value.unforgeables.is_empty() => bundle.body.as_ref(),
        _ => None,
    }
}

pub fn in_process_region(authority: &CostAuthority) -> bool {
    authority.regions.iter().any(|region| {
        region.signature.as_ref().is_some_and(|signature| {
            let (hashes, others) = rev_stack::process::split_hash_seals(signature);
            !hashes.is_empty() && others.is_empty()
        })
    })
}

pub fn urn_refusal(
    urn: &str,
    resolved: Option<&Par>,
    fs_native_filtered: bool,
    genesis: bool,
    in_process_region: bool,
) -> Option<String> {
    let channel = resolved.and_then(resolved_channel);
    let resolves_to = |channels: [Par; 2]| channel.is_some_and(|c| channels.contains(c));
    if fs_native_filtered && urn.starts_with(super::io::FS_NATIVE_URN_PREFIX) {
        return Some(format!(
            "urn `{urn}` is not resolvable in this phase; \
             rho:io:fs:native:* URNs are reserved for the \
             genesis-blessed FsGenesis deploy — user code \
             must instead go through the Fs cap published \
             at genesis"
        ));
    }
    if !genesis
        && (rev_stack::genesis::is_genesis_only_urn(urn) || resolves_to(genesis_only_channels()))
    {
        return Some(format!("urn `{urn}` is reserved for genesis"));
    }
    if in_process_region && resolves_to(runner_context_channels()) {
        return Some(format!(
            "urn `{urn}` answers from the running deployment, which a `# P` region may not read"
        ));
    }
    None
}

// TODO: Remove Clone
#[derive(Clone)]
pub struct SystemProcesses {
    pub dispatcher: RhoDispatch,
    // Changed by the dev merge of 2026-11-18 (DR-138): dev removed the space
    // (a0b9aa6b7), and system replies go through the reducer.
    // pub space: ExecutionSpace,
    pub block_data: Arc<tokio::sync::RwLock<BlockData>>,
    pub deploy_data: Arc<tokio::sync::RwLock<DeployData>>,
    /// Shared with `ProcessContext` and `DebruijnInterpreter`. The
    /// upcoming `registry_lookup` handler consults this when serving
    /// legacy URNs.
    pub urn_map: Arc<HashMap<String, Par>>,
    openai_service: SharedOpenAIService,
    urn_phase: UrnPhase,
    ollama_service: SharedOllamaService,
    pretty_printer: PrettyPrinter,
    #[allow(dead_code)] // Note: This isn't dead when the chromadb flag is used
    chromadb_service: SharedChromaDBService,
}

impl SystemProcesses {
    fn create(
        dispatcher: RhoDispatch,
        // Changed by the dev merge of 2026-11-18 (DR-138): dev removed the space
        // (a0b9aa6b7), and system replies go through the reducer.
        // space: ExecutionSpace,
        block_data: Arc<tokio::sync::RwLock<BlockData>>,
        deploy_data: Arc<tokio::sync::RwLock<DeployData>>,
        urn_map: Arc<HashMap<String, Par>>,
        openai_service: SharedOpenAIService,
        ollama_service: SharedOllamaService,
        chromadb_service: SharedChromaDBService,
        urn_phase: UrnPhase,
    ) -> Self {
        SystemProcesses {
            dispatcher,
            block_data,
            deploy_data,
            urn_map,
            openai_service,
            ollama_service,
            pretty_printer: PrettyPrinter::new(),
            chromadb_service,
            urn_phase,
        }
    }

    fn is_contract_call(&self) -> ContractCall {
        ContractCall {
            dispatcher: self.dispatcher.clone(),
        }
    }

    async fn verify_signature_contract(
        &self,
        contract_args: (Vec<ListParWithRandom>, bool, Vec<Par>),
        name: &str,
        algorithm: Box<dyn SignaturesAlg>,
    ) -> Result<Vec<Par>, InterpreterError> {
        let Some((produce, _, _, vec)) = self.is_contract_call().unapply(contract_args) else {
            return Err(illegal_argument_error(name));
        };

        let [data, signature, pub_key, ack] = vec.as_slice() else {
            return Err(illegal_argument_error(name));
        };

        let (Some(data_bytes), Some(signature_bytes), Some(pub_key_bytes)) = (
            RhoByteArray::unapply(data),
            RhoByteArray::unapply(signature),
            RhoByteArray::unapply(pub_key),
        ) else {
            return Err(illegal_argument_error(name));
        };

        let verified = algorithm.verify(&data_bytes, &signature_bytes, &pub_key_bytes);
        let output = vec![Par::default().with_exprs(vec![RhoBoolean::create_expr(verified)])];
        let ret = output.clone();
        produce(&output, ack).await?;
        Ok(ret)
    }

    async fn hash_contract(
        &self,
        contract_args: (Vec<ListParWithRandom>, bool, Vec<Par>),
        name: &str,
        algorithm: Box<dyn Fn(Vec<u8>) -> Vec<u8> + Send>,
    ) -> Result<Vec<Par>, InterpreterError> {
        let Some((produce, _, _, vec)) = self.is_contract_call().unapply(contract_args) else {
            return Err(illegal_argument_error(name));
        };

        let [input, ack] = vec.as_slice() else {
            return Err(illegal_argument_error(name));
        };

        let Some(input) = RhoByteArray::unapply(input) else {
            return Err(illegal_argument_error(name));
        };

        let hash = algorithm(input);
        let output = vec![RhoByteArray::create_par(hash)];
        let ret = output.clone();
        produce(&output, ack).await?;
        Ok(ret)
    }

    fn print_std_out(&self, s: &str) -> Result<Vec<Par>, InterpreterError> {
        println!("{}", s);
        Ok(vec![])
    }

    fn print_std_err(&self, s: &str) -> Result<Vec<Par>, InterpreterError> {
        eprintln!("{}", s);
        Ok(vec![])
    }

    pub async fn std_out(
        &mut self,
        contract_args: (Vec<ListParWithRandom>, bool, Vec<Par>),
    ) -> Result<Vec<Par>, InterpreterError> {
        let Some((_, _, _, args)) = self.is_contract_call().unapply(contract_args) else {
            return Err(illegal_argument_error("std_out"));
        };

        let [arg] = args.as_slice() else {
            return Err(illegal_argument_error("std_out"));
        };

        let str = self.pretty_printer.build_string_from_message(arg);
        self.print_std_out(&str)
    }

    pub async fn std_out_ack(
        mut self,
        contract_args: (Vec<ListParWithRandom>, bool, Vec<Par>),
    ) -> Result<Vec<Par>, InterpreterError> {
        let Some((produce, _, _, args)) = self.is_contract_call().unapply(contract_args) else {
            return Err(illegal_argument_error("std_out_ack"));
        };

        let [arg, ack] = args.as_slice() else {
            return Err(illegal_argument_error("std_out_ack"));
        };

        let str = self.pretty_printer.build_string_from_message(arg);
        self.print_std_out(&str)?;

        let output = vec![Par::default()];
        let ret = output.clone();
        produce(&output, ack).await?;
        Ok(ret)
    }

    pub async fn std_err(
        &mut self,
        contract_args: (Vec<ListParWithRandom>, bool, Vec<Par>),
    ) -> Result<Vec<Par>, InterpreterError> {
        let Some((_, _, _, args)) = self.is_contract_call().unapply(contract_args) else {
            return Err(illegal_argument_error("std_err"));
        };

        let [arg] = args.as_slice() else {
            return Err(illegal_argument_error("std_err"));
        };

        let str = self.pretty_printer.build_string_from_message(arg);
        self.print_std_err(&str)
    }

    pub async fn std_err_ack(
        &mut self,
        contract_args: (Vec<ListParWithRandom>, bool, Vec<Par>),
    ) -> Result<Vec<Par>, InterpreterError> {
        let Some((produce, _, _, args)) = self.is_contract_call().unapply(contract_args) else {
            return Err(illegal_argument_error("std_err_ack"));
        };

        let [arg, ack] = args.as_slice() else {
            return Err(illegal_argument_error("std_err_ack"));
        };

        let str = self.pretty_printer.build_string_from_message(arg);
        self.print_std_err(&str)?;

        let output = vec![Par::default()];
        let ret = output.clone();
        produce(&output, ack).await?;
        Ok(ret)
    }

    // DR-114 native section start

    /// Added by DR-114: an external-service or print call in native funded
    /// execution.
    pub async fn native_external_call(
        &self,
        body_ref: BodyRef,
        contract_args: (Vec<ListParWithRandom>, bool, Vec<Par>),
        cost: &RuntimeBudget,
    ) -> Result<Vec<Par>, InterpreterError> {
        match body_ref {
            BodyRefs::STDOUT | BodyRefs::STDOUT_ACK | BodyRefs::STDERR | BodyRefs::STDERR_ACK => {
                self.native_print(body_ref, contract_args).await
            }
            _ => {
                self.native_recorded_call(body_ref, contract_args, cost)
                    .await
            }
        }
    }

    /// Added by DR-114: stdout and stderr in native funded execution. Play
    /// formats and prints. Replay neither formats nor prints. The
    /// acknowledged forms reply `Nil` in both.
    async fn native_print(
        &self,
        body_ref: BodyRef,
        contract_args: (Vec<ListParWithRandom>, bool, Vec<Par>),
    ) -> Result<Vec<Par>, InterpreterError> {
        let (name, acknowledged, to_stderr) = match body_ref {
            BodyRefs::STDOUT => ("std_out", false, false),
            BodyRefs::STDOUT_ACK => ("std_out_ack", true, false),
            BodyRefs::STDERR => ("std_err", false, true),
            _ => ("std_err_ack", true, true),
        };
        let Some((produce, is_replay, _, args)) = self.is_contract_call().unapply(contract_args)
        else {
            return Err(illegal_argument_error(name));
        };
        let (message, ack) = match (acknowledged, args.as_slice()) {
            (false, [message]) => (message, None),
            (true, [message, ack]) => (message, Some(ack)),
            _ => return Err(illegal_argument_error(name)),
        };
        if !is_replay {
            let text = stacker::maybe_grow(1 << 20, 2 << 20, || {
                PrettyPrinter::new().build_string_from_message(message)
            });
            if to_stderr {
                eprintln!("{text}");
            } else {
                println!("{text}");
            }
        }
        match ack {
            Some(ack) => {
                let output = vec![Par::default()];
                produce(&output, ack).await?;
                Ok(output)
            }
            None => Ok(vec![]),
        }
    }

    /// Added by DR-114: one recorded external-service call. Play calls the
    /// service once, and the dispatcher records the reply on the triggering
    /// produce. Replay produces the record and never calls the service. A
    /// failure is a paid `[false, code, message]` reply, so it is recorded and
    /// replayed like a success.
    async fn native_recorded_call(
        &self,
        body_ref: BodyRef,
        contract_args: (Vec<ListParWithRandom>, bool, Vec<Par>),
        cost: &RuntimeBudget,
    ) -> Result<Vec<Par>, InterpreterError> {
        let (name, arity, acknowledged) = native_recorded_signature(body_ref)?;
        let Some((produce, is_replay, previous_output, args)) =
            self.is_contract_call().unapply(contract_args)
        else {
            return Err(illegal_argument_error(name));
        };
        if args.len() != arity {
            return Err(illegal_argument_error(name));
        }
        let (request, ack) = if acknowledged {
            (&args[..arity - 1], args.last())
        } else {
            (&args[..], None)
        };
        let reply = if is_replay {
            if previous_output.is_empty() {
                return Err(InterpreterError::BugFoundError(format!(
                    "native replay of {name} has no recorded output"
                )));
            }
            // Added by G3 (DR-135, S3b H8): play records only plain data, so
            // a recorded output of another shape is an invalid recording. The
            // check runs before the produce, and the block is rejected.
            if !previous_output.iter().all(plain_data) {
                return Err(InterpreterError::BugFoundError(format!(
                    "native replay of {name} has a recorded output that is not plain data"
                )));
            }
            previous_output
        } else {
            match self.native_service_call(body_ref, request).await {
                // Changed by G3 (DR-135, S3b H8): the reply passes the
                // plain-data check before the size fold and the record-room
                // take, in `native_played_reply`.
                // NativeCallOutcome::Reply(reply) => {
                //     let bytes = reply.iter().try_fold(0_u64, |total, par| {
                //         u64::try_from(par.encoded_len())
                //             .ok()
                //             .and_then(|bytes| bytes.checked_add(64))
                //             .and_then(|bytes| total.checked_add(bytes))
                //     });
                //     match bytes {
                //         Some(bytes) if cost.take_native_record_room(bytes) => reply,
                //         _ => vec![native_failure_reply(
                //             name,
                //             EXT_OUTPUT_TOO_LARGE,
                //             "external output exceeds the record room",
                //         )],
                //     }
                // }
                NativeCallOutcome::Reply(reply) => native_played_reply(name, reply, cost),
                NativeCallOutcome::BadArgument => {
                    vec![native_failure_reply(name, EXT_BAD_ARG, "invalid argument")]
                }
                NativeCallOutcome::Failed => vec![native_failure_reply(
                    name,
                    EXT_FAILED,
                    "external service failed",
                )],
            }
        };
        if let Some(ack) = ack {
            if let Err(cause) = produce(&reply, ack).await {
                return Err(InterpreterError::ProduceFailureWithOutput {
                    cause: Box::new(cause),
                    output_not_produced: reply.iter().map(|par| par.encode_to_vec()).collect(),
                });
            }
        }
        Ok(reply)
    }

    /// Added by DR-114: the service call of one recorded process in native
    /// play. It parses the request as dev's handler does, and keeps dev's
    /// bare reply on success.
    async fn native_service_call(&self, body_ref: BodyRef, request: &[Par]) -> NativeCallOutcome {
        use NativeCallOutcome::{BadArgument, Failed, Reply};
        match body_ref {
            BodyRefs::GPT4 | BodyRefs::DALLE3 => {
                let [prompt] = request else {
                    return BadArgument;
                };
                let Some(prompt) = RhoString::unapply(prompt) else {
                    return BadArgument;
                };
                let service = self.openai_service.lock().await.clone();
                let response = if body_ref == BodyRefs::GPT4 {
                    service.gpt4_chat_completion(&prompt).await
                } else {
                    service.dalle3_create_image(&prompt).await
                };
                match response {
                    Ok(response) => Reply(vec![RhoString::create_par(response)]),
                    Err(_) => Failed,
                }
            }
            BodyRefs::TEXT_TO_AUDIO => {
                let [input] = request else { return BadArgument };
                let Some(input) = RhoString::unapply(input) else {
                    return BadArgument;
                };
                let service = self.openai_service.lock().await.clone();
                let audio_path = format!("audio_{}.mp3", uuid::Uuid::new_v4());
                match service.create_audio_speech(&input, &audio_path).await {
                    Ok(bytes) => Reply(vec![RhoByteArray::create_par(bytes)]),
                    Err(_) => Failed,
                }
            }
            BodyRefs::OLLAMA_CHAT | BodyRefs::OLLAMA_GENERATE => {
                let [model, prompt] = request else {
                    return BadArgument;
                };
                let (Some(model), Some(prompt)) =
                    (RhoString::unapply(model), RhoString::unapply(prompt))
                else {
                    return BadArgument;
                };
                let service = self.ollama_service.lock().await.clone();
                let response = if body_ref == BodyRefs::OLLAMA_CHAT {
                    let messages = vec![ChatMessage {
                        role: "user".to_string(),
                        content: prompt,
                    }];
                    service.chat(Some(&model), messages).await
                } else {
                    service.generate(Some(&model), &prompt).await
                };
                match response {
                    Ok(response) => Reply(vec![RhoString::create_par(response)]),
                    Err(_) => Failed,
                }
            }
            BodyRefs::OLLAMA_MODELS => {
                let service = self.ollama_service.lock().await.clone();
                match service.list_models().await {
                    Ok(models) => {
                        let list_expr = Expr {
                            expr_instance: Some(ExprInstance::EListBody(models::rhoapi::EList {
                                ps: models.into_iter().map(RhoString::create_par).collect(),
                                locally_free: BitSet::default(),
                                connective_used: false,
                                remainder: None,
                            })),
                        };
                        Reply(vec![Par::default().with_exprs(vec![list_expr])])
                    }
                    Err(_) => Failed,
                }
            }
            // Changed by the ca-canary merge of 2026-11-25: dev 3eaa3df71
            // ("Remove grpcTell so validators make no network calls for
            // deploys") removed the gRPC client. To restore, restore the
            // client and the process from 3eaa3df71^ and uncomment this arm.
            // BodyRefs::GRPC_TELL => {
            //     let [host, port, payload] = request else {
            //         return BadArgument;
            //     };
            //     let (Some(host), Some(port), Some(payload)) = (
            //         RhoString::unapply(host),
            //         RhoNumber::unapply(port),
            //         RhoString::unapply(payload),
            //     ) else {
            //         return BadArgument;
            //     };
            //     let Ok(port) = u64::try_from(port) else {
            //         return BadArgument;
            //     };
            //     match self.grpc_client_service.tell(&host, port, &payload).await {
            //         Ok(_) => Reply(vec![Par::default()]),
            //         Err(_) => Failed,
            //     }
            // }
            #[cfg(feature = "chromadb")]
            BodyRefs::CHROMA_CREATE_COLLECTION => {
                let [name, ignore_or_update, metadata] = request else {
                    return BadArgument;
                };
                let (Some(name), Some(ignore_or_update), Some(metadata)) = (
                    RhoString::unapply(name),
                    RhoBoolean::unapply(ignore_or_update),
                    if metadata.is_nil() {
                        Some(None)
                    } else {
                        <Metadata as Extractor>::unapply(metadata).map(Some)
                    },
                ) else {
                    return BadArgument;
                };
                match self
                    .chromadb_service
                    .create_collection(&name, ignore_or_update, metadata)
                    .await
                {
                    Ok(_) => Reply(vec![Par::default()]),
                    Err(_) => Failed,
                }
            }
            #[cfg(feature = "chromadb")]
            BodyRefs::CHROMA_GET_COLLECTION_META => {
                let [name] = request else { return BadArgument };
                let Some(name) = RhoString::unapply(name) else {
                    return BadArgument;
                };
                match self.chromadb_service.get_collection_meta(&name).await {
                    Ok(None) => Reply(vec![RhoNil::create_par()]),
                    Ok(Some(meta)) => Reply(vec![meta.into()]),
                    Err(_) => Failed,
                }
            }
            #[cfg(feature = "chromadb")]
            BodyRefs::CHROMA_UPSERT_ENTRIES => {
                let [name, entries] = request else {
                    return BadArgument;
                };
                let (Some(name), Some(entries)) = (
                    RhoString::unapply(name),
                    <CollectionEntries as Extractor>::unapply(entries),
                ) else {
                    return BadArgument;
                };
                match self.chromadb_service.upsert_entries(&name, entries).await {
                    Ok(_) => Reply(vec![RhoString::create_par(name)]),
                    Err(_) => Failed,
                }
            }
            #[cfg(feature = "chromadb")]
            BodyRefs::CHROMA_QUERY => {
                let [name, doc_texts] = request else {
                    return BadArgument;
                };
                let (Some(name), Some(doc_texts)) = (
                    RhoString::unapply(name),
                    <Vec<RhoString> as Extractor>::unapply(doc_texts),
                ) else {
                    return BadArgument;
                };
                match self
                    .chromadb_service
                    .query(&name, doc_texts.iter().map(|text| text.as_ref()).collect())
                    .await
                {
                    Ok(results) => Reply(vec![RhoList::create_par(
                        results.into_iter().map(Into::into).collect(),
                    )]),
                    Err(_) => Failed,
                }
            }
            #[cfg(feature = "chromadb")]
            BodyRefs::CHROMA_DELETE_DOCUMENTS => {
                let [name, doc_ids] = request else {
                    return BadArgument;
                };
                let (Some(name), Some(doc_ids)) = (
                    RhoString::unapply(name),
                    <Vec<RhoString> as Extractor>::unapply(doc_ids),
                ) else {
                    return BadArgument;
                };
                match self.chromadb_service.delete_documents(&name, doc_ids).await {
                    Ok(_) => Reply(vec![RhoString::create_par(name)]),
                    Err(_) => Failed,
                }
            }
            // The signature check admits only the recorded set, and a Chroma
            // process exists only in a chromadb build.
            _ => Failed,
        }
    }

    // DR-114 native section end

    pub async fn vault_address(
        &self,
        contract_args: (Vec<ListParWithRandom>, bool, Vec<Par>),
    ) -> Result<Vec<Par>, InterpreterError> {
        let Some((produce, _, _, args)) = self.is_contract_call().unapply(contract_args) else {
            return Err(illegal_argument_error("vault_address"));
        };

        let [first_par, second_par, ack] = args.as_slice() else {
            return Err(illegal_argument_error("vault_address"));
        };

        let Some(command) = RhoString::unapply(first_par) else {
            return Err(illegal_argument_error("vault_address"));
        };

        let response = match command.as_str() {
            "validate" => {
                match RhoString::unapply(second_par).map(|address| VaultAddress::parse(&address)) {
                    Some(Ok(_)) => Par::default(),
                    Some(Err(err)) => RhoString::create_par(err),
                    None => {
                        // TODO: Invalid type for address should throw error! - OLD
                        Par::default()
                    }
                }
            }

            "fromPublicKey" => match RhoByteArray::unapply(second_par).map(|public_key| {
                VaultAddress::from_public_key(&PublicKey::from_bytes(&public_key))
            }) {
                Some(Some(ra)) => RhoString::create_par(ra.to_base58()),
                _ => Par::default(),
            },

            "fromDeployerId" => {
                match RhoSingleCustodyId::unapply(second_par).map(VaultAddress::from_deployer_id) {
                    Some(Some(ra)) => RhoString::create_par(ra.to_base58()),
                    _ => Par::default(),
                }
            }

            "fromUnforgeable" => {
                match RhoName::unapply(second_par)
                    .map(|gprivate: GPrivate| VaultAddress::from_unforgeable(&gprivate))
                {
                    Some(ra) => RhoString::create_par(ra.to_base58()),
                    None => Par::default(),
                }
            }

            _ => return Err(illegal_argument_error("vault_address")),
        };

        produce(&[response], ack).await
    }

    pub async fn deployer_id_ops(
        &self,
        contract_args: (Vec<ListParWithRandom>, bool, Vec<Par>),
    ) -> Result<Vec<Par>, InterpreterError> {
        let Some((produce, _, _, args)) = self.is_contract_call().unapply(contract_args) else {
            return Err(illegal_argument_error("deployer_id_ops"));
        };

        let [first_par, second_par, ack] = args.as_slice() else {
            return Err(illegal_argument_error("deployer_id_ops"));
        };

        let Some("pubKeyBytes") = RhoString::unapply(first_par).as_deref() else {
            return Err(illegal_argument_error("deployer_id_ops"));
        };

        let response = RhoSingleCustodyId::unapply(second_par)
            .map(RhoByteArray::create_par)
            .unwrap_or_default();

        produce(&[response], ack).await
    }

    fn wallet_authority(
        contract_args: &(Vec<ListParWithRandom>, bool, Vec<Par>),
    ) -> (Option<rev_stack::WalletOwner>, Vec<rev_stack::WalletOwner>) {
        let authority = contract_args
            .0
            .first()
            .and_then(|call| call.cost_authority.as_ref());
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 4):
        // `wallet_owners_of` maps the seal of the one region around the call.
        // A call under more than one region has no single seal, as a stack
        // there has no single payer (`stack_writer`). It was:
        // let owner = match authority.map(|authority| authority.regions.as_slice()) {
        //     Some([region]) => region
        //         .signature
        //         .as_ref()
        //         .and_then(|signature| rev_stack::region::signature_owner(signature).ok()),
        //     _ => None,
        // };
        // let signers = match &owner {
        //     Some(rev_stack::WalletOwner::Compound(components)) => {
        //         let mut signers = components.clone();
        //         signers.push(rev_stack::WalletOwner::Compound(components.clone()));
        //         signers
        //     }
        //     Some(owner) => vec![owner.clone()],
        //     None => Vec::new(),
        // };
        // (owner, signers)
        let owners = match authority.map(|authority| authority.regions.as_slice()) {
            Some([region]) => region
                .signature
                .as_ref()
                .and_then(|signature| rev_stack::region::wallet_owners_of(signature).ok()),
            _ => None,
        };
        match owners {
            Some((owner, signers)) => (Some(owner), signers),
            None => (None, Vec::new()),
        }
    }

    pub async fn rev_wallet(
        &self,
        contract_args: (Vec<ListParWithRandom>, bool, Vec<Par>),
    ) -> Result<Vec<Par>, InterpreterError> {
        let (seal_owner, signers) = Self::wallet_authority(&contract_args);
        // Added by the ca-canary merge of 2026-11-25 (DR-139 items 18 and 23; step 5; recording
        // format F6): the seal and the random state of the call, which name the payer and the
        // sources of the move's stored bytes (S1a N2, N4).
        let (call_seal, call_random_state) = contract_args
            .0
            .first()
            .map(|call| (call.cost_authority.clone(), call.random_state.clone()))
            .unwrap_or_default();
        let Some((produce, _, _, args)) = self.is_contract_call().unapply(contract_args) else {
            return Err(illegal_argument_error("rev_wallet"));
        };

        let [first_par, second_par, ack] = args.as_slice() else {
            return Err(illegal_argument_error("rev_wallet"));
        };

        let Some(command) = RhoString::unapply(first_par) else {
            return Err(illegal_argument_error("rev_wallet"));
        };

        let block_number = self.block_data.read().await.block_number;
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 17; step 5): the call
        // keeps the close hold of its runtime, which only the close's owner-only mode has
        // (S7b). It was:
        // let Some(response) = rev_stack::native::handle(
        //     self.dispatcher.reducer()?.space.hot_store(),
        //     &command,
        //     second_par,
        //     &signers,
        //     seal_owner.as_ref(),
        //     block_number,
        // ) else {
        //     return Err(illegal_argument_error("rev_wallet"));
        // };
        let reducer = self.dispatcher.reducer()?;
        let close_holds = reducer.metering.budget().close_holds();
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): in
        // the close, the call runs in its close call context, with the call's random state (C3).
        let close_call =
            rev_stack::close_order::CloseCall::for_close(close_holds.as_deref(), || {
                call_random_state.clone()
            });
        // Added by the ca-canary merge of 2026-11-25 (DR-139 items 18 and 23; step 5; recording
        // format F6): the meter of the move's stored bytes, paid by the authority of the call's
        // reply (S1a N2).
        let meter = SpaceStoreMeter::for_call(Arc::clone(&reducer), call_seal, call_random_state);
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 18 and 23; step 5; recording
        // format F6): the move pays its stored bytes before it writes (S1a N3). It was:
        // let Some(response) = rev_stack::native::handle(
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): the
        // call runs in its close call context. It was:
        // let Some(response) = rev_stack::native::handle_metered(
        let Some(response) = rev_stack::close_order::in_close_call(
            close_call,
            rev_stack::native::handle_metered(
                // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 24, REV natives in
                // native replay; step 5): the call uses the space's token cells, which native
                // replay gives as the session's cell view. It was:
                // reducer.space.hot_store(),
                reducer.space.cells(),
                // Added by the ca-canary merge of 2026-11-25 (DR-139 items 18 and 23; step 5;
                // recording format F6).
                &meter,
                &command,
                second_par,
                &signers,
                seal_owner.as_ref(),
                block_number,
                close_holds.as_deref(),
                // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 18 and 23; step 5;
                // recording format F6): the metered handler is async and fails with the charge's
                // error. It was:
                // ) else {
            ),
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order):
            // the close call context ends with the handler. It was:
            // )
        )
        .await?
        else {
            return Err(illegal_argument_error("rev_wallet"));
        };

        produce(&[response], ack).await
    }

    pub async fn rev_bond(
        &self,
        contract_args: (Vec<ListParWithRandom>, bool, Vec<Par>),
    ) -> Result<Vec<Par>, InterpreterError> {
        let random_state = contract_args
            .0
            .first()
            .map(|call| call.random_state.clone())
            .unwrap_or_default();
        // Added by the ca-canary merge of 2026-11-25 (DR-139 items 18 and 23; step 5; recording
        // format F6): the seal of the call, which names the payer of the bond's stored bytes (S1a
        // N2).
        let call_seal = contract_args
            .0
            .first()
            .and_then(|call| call.cost_authority.clone());
        let (_, signers) = Self::wallet_authority(&contract_args);
        let Some((produce, _, _, args)) = self.is_contract_call().unapply(contract_args) else {
            return Err(illegal_argument_error("rev_bond"));
        };

        let [first_par, second_par, ack] = args.as_slice() else {
            return Err(illegal_argument_error("rev_bond"));
        };

        let Some(command) = RhoString::unapply(first_par) else {
            return Err(illegal_argument_error("rev_bond"));
        };

        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 17; step 5): a bond keeps
        // the close hold of its runtime, which only the close's owner-only mode has (S7b). It
        // was:
        // let Some(response) = rev_stack::bond::handle(
        //     self.dispatcher.reducer()?.space.hot_store(),
        //     &command,
        //     second_par,
        //     &signers,
        //     &random_state,
        // ) else {
        //     return Err(illegal_argument_error("rev_bond"));
        // };
        let reducer = self.dispatcher.reducer()?;
        let close_holds = reducer.metering.budget().close_holds();
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): in
        // the close, the call runs in its close call context, with the call's random state (C3).
        let close_call =
            rev_stack::close_order::CloseCall::for_close(close_holds.as_deref(), || {
                random_state.clone()
            });
        // Added by the ca-canary merge of 2026-11-25 (DR-139 items 18 and 23; step 5; recording
        // format F6): the meter of the bond's stored bytes, paid by the authority of the call's
        // reply (S1a N2).
        let meter =
            SpaceStoreMeter::for_call(Arc::clone(&reducer), call_seal, random_state.clone());
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 18 and 23; step 5; recording
        // format F6): the bond pays its stored bytes before it writes (S1a N3). It was:
        // let Some(response) = rev_stack::bond::handle(
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): the
        // call runs in its close call context. It was:
        // let Some(response) = rev_stack::bond::handle_metered(
        let Some(response) = rev_stack::close_order::in_close_call(
            close_call,
            rev_stack::bond::handle_metered(
                // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 24, REV natives in
                // native replay; step 5): the call uses the space's token cells, which native
                // replay gives as the session's cell view. It was:
                // reducer.space.hot_store(),
                reducer.space.cells(),
                // Added by the ca-canary merge of 2026-11-25 (DR-139 items 18 and 23; step 5;
                // recording format F6).
                &meter,
                &command,
                second_par,
                &signers,
                &random_state,
                close_holds.as_deref(),
                // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 18 and 23; step 5;
                // recording format F6): the metered handler is async and fails with the charge's
                // error. It was:
                // ) else {
            ),
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order):
            // the close call context ends with the handler. It was:
            // )
        )
        .await?
        else {
            return Err(illegal_argument_error("rev_bond"));
        };

        produce(&[response], ack).await
    }

    pub async fn rev_bond_admin(
        &self,
        contract_args: (Vec<ListParWithRandom>, bool, Vec<Par>),
    ) -> Result<Vec<Par>, InterpreterError> {
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): the
        // random state of the call, from its contract arguments as `rev_bond` takes it (C3).
        let random_state = contract_args
            .0
            .first()
            .map(|call| call.random_state.clone())
            .unwrap_or_default();
        let Some((produce, _, _, args)) = self.is_contract_call().unapply(contract_args) else {
            return Err(illegal_argument_error("rev_bond_admin"));
        };

        let [first_par, second_par, ack] = args.as_slice() else {
            return Err(illegal_argument_error("rev_bond_admin"));
        };

        let Some(command) = RhoString::unapply(first_par) else {
            return Err(illegal_argument_error("rev_bond_admin"));
        };

        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): in
        // the close, the admin call runs through its async step driver in its close call context
        // (C3, R3-1). It was:
        // let Some(response) = rev_stack::bond::admin_handle(
        //     // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 24, REV natives in
        //     // native replay; step 5): the call uses the space's token cells, which native replay
        //     // gives as the session's cell view. It was:
        //     // self.dispatcher.reducer()?.space.hot_store(),
        //     self.dispatcher.reducer()?.space.cells(),
        //     &command,
        //     second_par,
        // ) else {
        //     return Err(illegal_argument_error("rev_bond_admin"));
        // };
        let reducer = self.dispatcher.reducer()?;
        let close_holds = reducer.metering.budget().close_holds();
        let close_call =
            rev_stack::close_order::CloseCall::for_close(close_holds.as_deref(), || random_state);
        let Some(response) = rev_stack::close_order::in_close_call(
            close_call,
            rev_stack::bond::admin_handle_async(reducer.space.cells(), &command, second_par),
        )
        .await?
        else {
            return Err(illegal_argument_error("rev_bond_admin"));
        };

        produce(&[response], ack).await
    }

    pub async fn rev_genesis(
        &self,
        contract_args: (Vec<ListParWithRandom>, bool, Vec<Par>),
    ) -> Result<Vec<Par>, InterpreterError> {
        let Some((produce, _, _, args)) = self.is_contract_call().unapply(contract_args) else {
            return Err(illegal_argument_error("rev_genesis"));
        };

        if !self.urn_phase.is_genesis() {
            return Err(InterpreterError::ReduceError(
                "rho:rev:genesis runs only during genesis".to_string(),
            ));
        }

        let [first_par, second_par, ack] = args.as_slice() else {
            return Err(illegal_argument_error("rev_genesis"));
        };

        let Some(command) = RhoString::unapply(first_par) else {
            return Err(illegal_argument_error("rev_genesis"));
        };

        let Some(response) = rev_stack::genesis::handle(
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 24, REV natives in native
            // replay; step 5): the call uses the space's token cells, which native replay gives as the
            // session's cell view. It was:
            // self.dispatcher.reducer()?.space.hot_store(),
            self.dispatcher.reducer()?.space.cells(),
            &command,
            second_par,
        ) else {
            return Err(illegal_argument_error("rev_genesis"));
        };

        produce(&[response], ack).await
    }

    pub async fn registry_ops(
        &self,
        contract_args: (Vec<ListParWithRandom>, bool, Vec<Par>),
    ) -> Result<Vec<Par>, InterpreterError> {
        let Some((produce, _, _, args)) = self.is_contract_call().unapply(contract_args) else {
            return Err(illegal_argument_error("registry_ops"));
        };

        let [first_par, argument, ack] = args.as_slice() else {
            return Err(illegal_argument_error("registry_ops"));
        };

        let Some("buildUri") = RhoString::unapply(first_par).as_deref() else {
            return Err(illegal_argument_error("registry_ops"));
        };

        let response = RhoByteArray::unapply(argument)
            .map(|ba| {
                let hash_key_bytes = Blake2b256::hash(ba);
                RhoUri::create_par(Registry::build_uri(&hash_key_bytes))
            })
            .unwrap_or_default();

        produce(&[response], ack).await
    }

    /// Handler for the versioned registry helper URN
    /// (`rho:registry:ops:1.0.0`). Three ops:
    ///
    /// - `"buildUri"(bytes)` — identical to the legacy `rho:registry:ops`
    ///   path, exposed here so contracts that prefer the versioned form
    ///   don't need to mix surfaces. Returns the `rho:id:…` URI.
    /// - `"parseVersionedUri"(urn)` — splits a `rho:lib:…` / `rho:serve:…`
    ///   / `rho:registry:…` URN into a 5-tuple
    ///   `(namespace, service_version, pub_key, project_id, project_version)`
    ///   where the trailing three are `Nil` for the `rho:registry:` shape.
    ///   Returns `Nil` (an empty Par) on malformed input.
    /// - `"matchesVersion"((pattern, version))` — semver match. Returns
    ///   `true` iff the version satisfies the pattern (`*`, `M.*`,
    ///   `M.m.*`, or exact). Wildcards never match prereleases; an exact
    ///   pattern matches whatever it spells. Returns `false` on
    ///   malformed input rather than failing — the Rholang caller can
    ///   then skip that candidate.
    /// - `"selectBestVersion"((pattern, [version, …]))` — picks the
    ///   highest matching version string from a Rholang list. Returns
    ///   `Nil` if none match or on malformed input. Pushes the semver
    ///   ordering into Rust so the Rholang resolver doesn't have to
    ///   implement comparison itself.
    ///
    /// The legacy `registry_ops` handler is left untouched.
    pub async fn registry_ops_v1(
        &self,
        contract_args: (Vec<ListParWithRandom>, bool, Vec<Par>),
    ) -> Result<Vec<Par>, InterpreterError> {
        let Some((produce, _, _, args)) = self.is_contract_call().unapply(contract_args) else {
            return Err(illegal_argument_error("registry_ops_v1"));
        };

        let [first_par, argument, ack] = args.as_slice() else {
            return Err(illegal_argument_error("registry_ops_v1"));
        };

        let response = match RhoString::unapply(first_par).as_deref() {
            Some("buildUri") => RhoByteArray::unapply(argument)
                .map(|ba| {
                    let hash_key_bytes = Blake2b256::hash(ba);
                    RhoUri::create_par(Registry::build_uri(&hash_key_bytes))
                })
                .unwrap_or_default(),

            Some("parseVersionedUri") => RhoString::unapply(argument)
                .and_then(|s| versioned_urn::parse_urn(&s))
                .map(parsed_urn_to_tuple)
                .unwrap_or_default(),

            Some("matchesVersion") => RhoBoolean::create_par(matches_version(argument)),

            Some("selectBestVersion") => select_best_version(argument),

            _ => return Err(illegal_argument_error("registry_ops_v1")),
        };

        produce(&[response], ack).await
    }

    /// Unified URN-binding dispatcher. Handles every URN shape:
    ///
    /// - **Legacy URN** (anything in `self.urn_map`, e.g. `rho:io:stdout`):
    ///   produce the stored Par on `ret`. The stored Par is the
    ///   write-only bundle around the URN's fixed channel, exactly what
    ///   `eval_new`'s fast path used to bind directly.
    /// - **Versioned URN** (`rho:lib:…`, `rho:serve:…`, `rho:registry:<ver>`):
    ///   inject `("lookupVersion", urn, Nil, *ret)` onto the v1 API
    ///   channel via the same `produce` capability we'd use to reply
    ///   to `ret` directly. The Rholang `lookupVersion` contract picks
    ///   it up, resolves the version, and produces the resulting `code`
    ///   Par on `ret`. The original requester gets the result.
    /// - **Unknown URN**: return `InterpreterError` — the deploy halts
    ///   with a runtime error, matching the design directive that
    ///   lookup failure is fatal.
    ///
    /// Once `eval_new` is rewritten (a follow-up commit) to synthesize
    /// `new tmpRet in { registryLookup!(URN, *tmpRet) | for(x <- tmpRet) { P } }`
    /// for every `new x(URN)` binding, this handler is the single
    /// dispatch point for URN resolution.
    pub async fn registry_lookup(
        &self,
        contract_args: (Vec<ListParWithRandom>, bool, Vec<Par>),
    ) -> Result<Vec<Par>, InterpreterError> {
        let authority = contract_args
            .0
            .first()
            .and_then(|call| call.cost_authority.clone())
            .unwrap_or_default();
        let Some((produce, _, _, args)) = self.is_contract_call().unapply(contract_args) else {
            return Err(illegal_argument_error("registry_lookup"));
        };

        let [urn_par, ret_par] = args.as_slice() else {
            return Err(illegal_argument_error("registry_lookup"));
        };

        let urn_str = RhoString::unapply(urn_par)
            .or_else(|| RhoUri::unapply(urn_par))
            .ok_or_else(|| {
                illegal_argument_error("registry_lookup: urn arg must be a String or Uri")
            })?;

        if let Some(reason) =
            self.urn_phase
                .refusal(&urn_str, self.urn_map.get(&urn_str), &authority)
        {
            return Err(InterpreterError::TermStructureError(reason));
        }

        // 1. Legacy URN: serve directly from urn_map.
        if let Some(stored) = self.urn_map.get(&urn_str) {
            let stored_clone = stored.clone();
            produce(&[stored_clone], ret_par).await?;
            return Ok(vec![]);
        }

        // 2. Versioned URN: delegate to v1Api's lookupVersion contract.
        //    The produce here goes to the v1Api channel, not to ret;
        //    the contract will produce on ret itself. We re-encode the
        //    URN as a String regardless of whether the caller sent a
        //    String or a Uri Par, because v1Api's `parseVersionedUri`
        //    only accepts String.
        if versioned_urn::parse_urn(&urn_str).is_some() {
            let msg = vec![
                RhoString::create_par("lookupVersion".to_string()),
                RhoString::create_par(urn_str.clone()),
                Par::default(), // Nil notify — the upcoming eval_new
                // rewrite will plumb a per-import
                // notify channel through here.
                ret_par.clone(),
            ];
            produce(&msg, &FixedChannels::reg_v1_internal()).await?;
            return Ok(vec![]);
        }

        // 3. Unknown URN.
        // Changed by DR-128 (bug 11414): an unknown URN is an illegal argument,
        // as the other argument checks of this process are. Native execution
        // makes it the user failure `SystemProcessShapeError` (DR-114).
        // Err(InterpreterError::ReduceError(format!(
        Err(InterpreterError::IllegalArgumentError(format!(
            "registry_lookup: unknown URN: {}",
            urn_str
        )))
    }

    pub async fn sys_auth_token_ops(
        &self,
        contract_args: (Vec<ListParWithRandom>, bool, Vec<Par>),
    ) -> Result<Vec<Par>, InterpreterError> {
        let Some((produce, _, _, args)) = self.is_contract_call().unapply(contract_args) else {
            return Err(illegal_argument_error("sys_auth_token_ops"));
        };

        let [first_par, argument, ack] = args.as_slice() else {
            return Err(illegal_argument_error("sys_auth_token_ops"));
        };

        let Some("check") = RhoString::unapply(first_par).as_deref() else {
            return Err(illegal_argument_error("sys_auth_token_ops"));
        };

        let response = RhoBoolean::create_expr(RhoSysAuthToken::unapply(argument).is_some());
        produce(&[Par::default().with_exprs(vec![response])], ack).await
    }

    pub async fn secp256k1_verify(
        &self,
        contract_args: (Vec<ListParWithRandom>, bool, Vec<Par>),
    ) -> Result<Vec<Par>, InterpreterError> {
        self.verify_signature_contract(contract_args, "secp256k1Verify", Box::new(Secp256k1))
            .await
    }

    pub async fn ed25519_verify(
        &self,
        contract_args: (Vec<ListParWithRandom>, bool, Vec<Par>),
    ) -> Result<Vec<Par>, InterpreterError> {
        self.verify_signature_contract(contract_args, "ed25519Verify", Box::new(Ed25519))
            .await
    }

    pub async fn sha256_hash(
        &self,
        contract_args: (Vec<ListParWithRandom>, bool, Vec<Par>),
    ) -> Result<Vec<Par>, InterpreterError> {
        self.hash_contract(contract_args, "sha256Hash", Box::new(Sha256Hasher::hash))
            .await
    }

    pub async fn keccak256_hash(
        &self,
        contract_args: (Vec<ListParWithRandom>, bool, Vec<Par>),
    ) -> Result<Vec<Par>, InterpreterError> {
        self.hash_contract(contract_args, "keccak256Hash", Box::new(Keccak256::hash))
            .await
    }

    pub async fn blake2b256_hash(
        &self,
        contract_args: (Vec<ListParWithRandom>, bool, Vec<Par>),
    ) -> Result<Vec<Par>, InterpreterError> {
        self.hash_contract(contract_args, "blake2b256Hash", Box::new(Blake2b256::hash))
            .await
    }

    pub async fn get_block_data(
        &self,
        contract_args: (Vec<ListParWithRandom>, bool, Vec<Par>),
        block_data: Arc<tokio::sync::RwLock<BlockData>>,
    ) -> Result<Vec<Par>, InterpreterError> {
        let Some((produce, _, _, args)) = self.is_contract_call().unapply(contract_args) else {
            return Err(illegal_argument_error("get_block_data"));
        };

        let [ack] = args.as_slice() else {
            return Err(illegal_argument_error("get_block_data"));
        };

        let output = {
            let data = block_data.read().await;
            vec![
                Par::default().with_exprs(vec![RhoNumber::create_expr(data.block_number)]),
                Par::default().with_exprs(vec![RhoNumber::create_expr(data.time_stamp)]),
                RhoByteArray::create_par(data.sender.bytes.as_ref().to_vec()),
            ]
        };

        produce(&output, ack).await?;
        Ok(output)
    }

    pub async fn get_deploy_data(
        &self,
        contract_args: (Vec<ListParWithRandom>, bool, Vec<Par>),
        deploy_data: Arc<tokio::sync::RwLock<DeployData>>,
    ) -> Result<Vec<Par>, InterpreterError> {
        let Some((produce, _, _, args)) = self.is_contract_call().unapply(contract_args) else {
            return Err(illegal_argument_error(
                "get_deploy_data: invalid contract call pattern",
            ));
        };

        let [ack] = args.as_slice() else {
            return Err(illegal_argument_error(
                "get_deploy_data expects exactly 1 argument (ack channel)",
            ));
        };

        // Changed by the dev merge of 2026-11-18 (DR-138): the guard stays in
        // this block, so it drops before `produce().await` (H16).
        let output = {
            let data = deploy_data.read().await;
            let authority = match &data.authority {
                DeployAuthority::Legacy(public_key) => GUnforgeable {
                    unf_instance: Some(GDeployerIdBody(GDeployerId {
                        public_key: public_key.bytes.to_vec(),
                    })),
                },
                DeployAuthority::Principal(principal) => GUnforgeable {
                    unf_instance: Some(GPrincipalIdBody(principal.clone())),
                },
                DeployAuthority::Compound(authority) => GUnforgeable {
                    unf_instance: Some(GAuthorityIdBody(authority.clone())),
                },
            };
            // Changed by the dev merge of 2026-11-18 (DR-138): dev's confinement
            // fix (5be725254) makes the middle element the deployer's public key
            // as a plain ByteArray. Observational uses (URN construction,
            // replay-protection hashes in Registry.rho::insertSigned) want the
            // raw bytes; the canonical way to obtain the deployer's authority is
            // the `rho:system:deployerId` URN, which the deployer's own term binds
            // at normalization time. Design N of the page-confinement plan
            // (section 7.2) gives the bytes through the extractor of
            // `rho:system:deployerId:ops` "pubKeyBytes", so a single-signer
            // principal of key family 1 gives its key too, and a compound
            // authority or another key family gives Nil.
            let deployer =
                RhoSingleCustodyId::unapply(&Par::default().with_unforgeables(vec![authority]))
                    .map(RhoByteArray::create_par)
                    .unwrap_or_default();
            vec![
                Par::default().with_exprs(vec![RhoNumber::create_expr(data.timestamp)]),
                // Par::default().with_unforgeables(vec![authority]),
                deployer,
                RhoDeployId::create_par(data.deploy_id.clone()),
            ]
        };

        produce(&output, ack).await?;
        Ok(output)
    }

    pub async fn invalid_blocks(
        &self,
        contract_args: (Vec<ListParWithRandom>, bool, Vec<Par>),
        invalid_blocks: &InvalidBlocks,
    ) -> Result<Vec<Par>, InterpreterError> {
        let Some((produce, _, _, args)) = self.is_contract_call().unapply(contract_args) else {
            return Err(illegal_argument_error("invalid_blocks"));
        };

        let [ack] = args.as_slice() else {
            return Err(illegal_argument_error("invalid_blocks"));
        };

        let invalid_blocks = invalid_blocks.invalid_blocks.read().await.clone();
        produce(&[invalid_blocks.clone()], ack).await?;
        Ok(vec![invalid_blocks])
    }

    pub async fn gpt4(
        &self,
        contract_args: (Vec<ListParWithRandom>, bool, Vec<Par>),
    ) -> Result<Vec<Par>, InterpreterError> {
        let Some((produce, is_replay, previous_output, args)) =
            self.is_contract_call().unapply(contract_args)
        else {
            return Err(illegal_argument_error("gpt4"));
        };

        let [prompt_par, ack] = args.as_slice() else {
            return Err(illegal_argument_error("gpt4"));
        };

        let Some(prompt) = RhoString::unapply(prompt_par) else {
            return Err(illegal_argument_error("gpt4"));
        };

        if is_replay {
            produce(&previous_output, ack).await?;
            return Ok(previous_output);
        }

        let openai_service = {
            let service_guard = self.openai_service.lock().await;
            service_guard.clone()
        };
        let response = match openai_service.gpt4_chat_completion(&prompt).await {
            Ok(response) => response,
            Err(e) => {
                return Err(InterpreterError::NonDeterministicProcessFailure {
                    cause: Box::new(e),
                    output_not_produced: vec![],
                });
            }
        };

        let output = vec![RhoString::create_par(response)];
        if let Err(e) = produce(&output, ack).await {
            return Err(InterpreterError::ProduceFailureWithOutput {
                cause: Box::new(e),
                output_not_produced: output.iter().map(|p| p.encode_to_vec()).collect(),
            });
        }
        Ok(output)
    }

    pub async fn dalle3(
        &self,
        contract_args: (Vec<ListParWithRandom>, bool, Vec<Par>),
    ) -> Result<Vec<Par>, InterpreterError> {
        let Some((produce, is_replay, previous_output, args)) =
            self.is_contract_call().unapply(contract_args)
        else {
            return Err(illegal_argument_error("dalle3"));
        };

        let [prompt_par, ack] = args.as_slice() else {
            return Err(illegal_argument_error("dalle3"));
        };

        let Some(prompt) = RhoString::unapply(prompt_par) else {
            return Err(illegal_argument_error("dalle3"));
        };

        if is_replay {
            produce(&previous_output, ack).await?;
            return Ok(previous_output);
        }

        let openai_service = {
            let service_guard = self.openai_service.lock().await;
            service_guard.clone()
        };
        let response = match openai_service.dalle3_create_image(&prompt).await {
            Ok(response) => response,
            Err(e) => {
                return Err(InterpreterError::NonDeterministicProcessFailure {
                    cause: Box::new(e),
                    output_not_produced: vec![],
                });
            }
        };

        let output = vec![RhoString::create_par(response)];
        if let Err(e) = produce(&output, ack).await {
            return Err(InterpreterError::ProduceFailureWithOutput {
                cause: Box::new(e),
                output_not_produced: output.iter().map(|p| p.encode_to_vec()).collect(),
            });
        }
        Ok(output)
    }

    pub async fn text_to_audio(
        &self,
        contract_args: (Vec<ListParWithRandom>, bool, Vec<Par>),
    ) -> Result<Vec<Par>, InterpreterError> {
        let Some((produce, is_replay, previous_output, args)) =
            self.is_contract_call().unapply(contract_args)
        else {
            return Err(illegal_argument_error("text_to_audio"));
        };

        let [input_par, ack] = args.as_slice() else {
            return Err(illegal_argument_error("text_to_audio"));
        };

        let Some(input) = RhoString::unapply(input_par) else {
            return Err(illegal_argument_error("text_to_audio"));
        };

        if is_replay {
            produce(&previous_output, ack).await?;
            return Ok(previous_output);
        }

        let openai_service = {
            let service_guard = self.openai_service.lock().await;
            service_guard.clone()
        };
        let audio_path = format!("audio_{}.mp3", uuid::Uuid::new_v4());
        let audio_bytes = match openai_service
            .create_audio_speech(&input, &audio_path)
            .await
        {
            Ok(bytes) => bytes,
            Err(e) => {
                return Err(InterpreterError::NonDeterministicProcessFailure {
                    cause: Box::new(e),
                    output_not_produced: vec![],
                });
            }
        };

        let output = vec![RhoByteArray::create_par(audio_bytes)];
        if let Err(e) = produce(&output, ack).await {
            return Err(InterpreterError::ProduceFailureWithOutput {
                cause: Box::new(e),
                output_not_produced: output.iter().map(|p| p.encode_to_vec()).collect(),
            });
        }
        Ok(output)
    }

    pub async fn ollama_chat(
        &self,
        contract_args: (Vec<ListParWithRandom>, bool, Vec<Par>),
    ) -> Result<Vec<Par>, InterpreterError> {
        let Some((produce, is_replay, previous_output, args)) =
            self.is_contract_call().unapply(contract_args)
        else {
            return Err(illegal_argument_error("ollama_chat"));
        };

        let [model_par, prompt_par, ack] = args.as_slice() else {
            return Err(illegal_argument_error("ollama_chat"));
        };

        if is_replay {
            produce(&previous_output, ack).await?;
            return Ok(previous_output);
        }

        let Some(model) = RhoString::unapply(model_par) else {
            return Err(illegal_argument_error(
                "ollama_chat: model must be a string",
            ));
        };

        let Some(prompt) = RhoString::unapply(prompt_par) else {
            return Err(illegal_argument_error(
                "ollama_chat: prompt must be a string",
            ));
        };

        let messages = vec![ChatMessage {
            role: "user".to_string(),
            content: prompt,
        }];

        let ollama_service = {
            let service_guard = self.ollama_service.lock().await;
            service_guard.clone()
        };
        let response = match ollama_service.chat(Some(&model), messages).await {
            Ok(response) => response,
            Err(e) => {
                tracing::error!(error = ?e, "Ollama chat request failed");
                return Err(InterpreterError::NonDeterministicProcessFailure {
                    cause: Box::new(e),
                    output_not_produced: vec![],
                });
            }
        };

        let output = vec![RhoString::create_par(response)];
        if let Err(e) = produce(&output, ack).await {
            return Err(InterpreterError::ProduceFailureWithOutput {
                cause: Box::new(e),
                output_not_produced: output.iter().map(|p| p.encode_to_vec()).collect(),
            });
        }
        Ok(output)
    }

    pub async fn ollama_generate(
        &self,
        contract_args: (Vec<ListParWithRandom>, bool, Vec<Par>),
    ) -> Result<Vec<Par>, InterpreterError> {
        let Some((produce, is_replay, previous_output, args)) =
            self.is_contract_call().unapply(contract_args)
        else {
            return Err(illegal_argument_error("ollama_generate"));
        };

        let [model_par, prompt_par, ack] = args.as_slice() else {
            return Err(illegal_argument_error("ollama_generate"));
        };

        if is_replay {
            produce(&previous_output, ack).await?;
            return Ok(previous_output);
        }

        let Some(model) = RhoString::unapply(model_par) else {
            return Err(illegal_argument_error(
                "ollama_generate: model must be a string",
            ));
        };

        let Some(prompt) = RhoString::unapply(prompt_par) else {
            return Err(illegal_argument_error(
                "ollama_generate: prompt must be a string",
            ));
        };

        let ollama_service = {
            let service_guard = self.ollama_service.lock().await;
            service_guard.clone()
        };
        let response = match ollama_service.generate(Some(&model), &prompt).await {
            Ok(response) => response,
            Err(e) => {
                tracing::error!(error = ?e, "Ollama generate request failed");
                return Err(InterpreterError::NonDeterministicProcessFailure {
                    cause: Box::new(e),
                    output_not_produced: vec![],
                });
            }
        };

        let output = vec![RhoString::create_par(response)];
        if let Err(e) = produce(&output, ack).await {
            return Err(InterpreterError::ProduceFailureWithOutput {
                cause: Box::new(e),
                output_not_produced: output.iter().map(|p| p.encode_to_vec()).collect(),
            });
        }
        Ok(output)
    }

    pub async fn ollama_models(
        &self,
        contract_args: (Vec<ListParWithRandom>, bool, Vec<Par>),
    ) -> Result<Vec<Par>, InterpreterError> {
        let Some((produce, is_replay, previous_output, args)) =
            self.is_contract_call().unapply(contract_args)
        else {
            return Err(illegal_argument_error("ollama_models"));
        };

        let [ack] = args.as_slice() else {
            return Err(illegal_argument_error("ollama_models"));
        };

        if is_replay {
            produce(&previous_output, ack).await?;
            return Ok(previous_output);
        }

        let ollama_service = {
            let service_guard = self.ollama_service.lock().await;
            service_guard.clone()
        };
        let models = match ollama_service.list_models().await {
            Ok(models) => models,
            Err(e) => {
                tracing::error!(error = ?e, "Ollama models list request failed");
                return Err(InterpreterError::NonDeterministicProcessFailure {
                    cause: Box::new(e),
                    output_not_produced: vec![],
                });
            }
        };

        let models_par_list: Vec<Par> = models.into_iter().map(RhoString::create_par).collect();
        let list_expr = Expr {
            expr_instance: Some(ExprInstance::EListBody(models::rhoapi::EList {
                ps: models_par_list,
                locally_free: BitSet::default(),
                connective_used: false,
                remainder: None,
            })),
        };
        let output = vec![Par::default().with_exprs(vec![list_expr])];

        if let Err(e) = produce(&output, ack).await {
            return Err(InterpreterError::ProduceFailureWithOutput {
                cause: Box::new(e),
                output_not_produced: output.iter().map(|p| p.encode_to_vec()).collect(),
            });
        }
        Ok(output)
    }

    pub async fn dev_null(
        &self,
        contract_args: (Vec<ListParWithRandom>, bool, Vec<Par>),
    ) -> Result<Vec<Par>, InterpreterError> {
        if self.is_contract_call().unapply(contract_args).is_none() {
            return Err(illegal_argument_error("dev_null"));
        }

        Ok(vec![])
    }

    /// Execution abort system process.
    ///
    /// Terminates the current Rholang computation immediately when called.
    /// This allows users to explicitly halt program execution, useful for
    /// error handling and controlled termination scenarios.
    ///
    /// Usage in Rholang:
    ///   - `@"rho:execution:abort"!(Nil)` - abort with no reason
    ///   - `@"rho:execution:abort"!("reason")` - abort with a reason string
    ///
    /// Note: The abort process accepts exactly one argument (arity: 1).
    /// Pass `Nil` for no reason, or a descriptive value for debugging.
    ///
    /// @return Never returns - raises UserAbortError to terminate execution
    pub async fn abort(
        &mut self,
        contract_args: (Vec<ListParWithRandom>, bool, Vec<Par>),
    ) -> Result<Vec<Par>, InterpreterError> {
        let Some((_, _, _, args)) = self.is_contract_call().unapply(contract_args) else {
            return Err(InterpreterError::UserAbortError);
        };

        // Log the abort reason for debugging
        if let Some(arg) = args.first() {
            let str = self.pretty_printer.build_string_from_message(arg);
            tracing::error!(abort_args = %str, "Rholang contract execution aborted");
        }

        Err(InterpreterError::UserAbortError)
    }

    /*
     * The following functions below can be removed once rust-casper calls create_rho_runtime.
     * Until then, they must remain in the rholang directory to avoid circular dependencies.
     */

    // See casper/src/test/scala/coop/rchain/casper/helper/TestResultCollector.scala
    // TODO remove this once Rust node will be completed ( this stuff already moved under Casper, double check related files)
    pub async fn handle_message(
        &self,
        message: (Vec<ListParWithRandom>, bool, Vec<Par>),
    ) -> Result<Vec<Par>, InterpreterError> {
        let mut printer = PrettyPrinter::new();

        fn clue_msg(clue: String, attempt: i64) -> String {
            format!("{} (test attempt: {})", clue, attempt)
        }

        if let Some((produce, _, _, assert_par)) = self.is_contract_call().unapply(message) {
            if let Some((test_name, attempt, assertion, clue, ack_channel)) =
                IsAssert::unapply(assert_par.clone())
            {
                if let Some((expected_or_unexpected, equals_or_not_equals_str, actual)) =
                    IsComparison::unapply(assertion.clone())
                {
                    if equals_or_not_equals_str == "==" {
                        let assertion = RhoTestAssertion::RhoAssertEquals {
                            test_name,
                            expected: expected_or_unexpected.clone(),
                            actual: actual.clone(),
                            clue: clue.clone(),
                        };

                        let output = vec![new_gbool_par(assertion.is_success(), Vec::new(), false)];
                        produce(&output, &ack_channel).await?;

                        assert_eq!(
                            printer.build_string_from_message(&actual),
                            printer.build_string_from_message(&expected_or_unexpected),
                            "{}",
                            clue_msg(clue, attempt)
                        );

                        assert_eq!(
                            actual,
                            expected_or_unexpected,
                            "{}",
                            clue_msg(clue, attempt)
                        );
                        Ok(output)
                    } else if equals_or_not_equals_str == "!=" {
                        let assertion = RhoTestAssertion::RhoAssertNotEquals {
                            test_name,
                            unexpected: expected_or_unexpected.clone(),
                            actual: actual.clone(),
                            clue: clue.clone(),
                        };

                        let output = vec![new_gbool_par(assertion.is_success(), Vec::new(), false)];
                        produce(&output, &ack_channel).await?;

                        assert_ne!(
                            printer.build_string_from_message(&actual),
                            printer.build_string_from_message(&expected_or_unexpected),
                            "{}",
                            clue_msg(clue, attempt)
                        );

                        assert_ne!(
                            actual,
                            expected_or_unexpected,
                            "{}",
                            clue_msg(clue, attempt)
                        );
                        Ok(output)
                    } else {
                        Err(illegal_argument_error("handle_message"))
                    }
                } else if let Some(condition) = RhoBoolean::unapply(&assertion) {
                    let output = vec![new_gbool_par(condition, Vec::new(), false)];
                    produce(&output, &ack_channel).await?;

                    assert!(condition, "{}", clue_msg(clue, attempt));
                    Ok(output)
                } else {
                    let output = vec![new_gbool_par(false, Vec::new(), false)];
                    produce(&output, &ack_channel).await?;

                    Err(InterpreterError::BugFoundError(format!(
                        "Failed to evaluate assertion: {:?}",
                        assertion
                    )))
                }
            } else if let Some(_) = IsSetFinished::unapply(assert_par) {
                Ok(vec![])
            } else {
                Err(illegal_argument_error("handle_message"))
            }
        } else {
            Err(illegal_argument_error("handle_message"))
        }
    }

    // See casper/src/test/scala/coop/rchain/casper/helper/RhoLoggerContract.scala

    pub async fn std_log(
        &mut self,
        message: (Vec<ListParWithRandom>, bool, Vec<Par>),
    ) -> Result<Vec<Par>, InterpreterError> {
        if let Some((_, _, _, args)) = self.is_contract_call().unapply(message) {
            match args.as_slice() {
                [log_level_par, par] => {
                    if let Some(log_level) = RhoString::unapply(log_level_par) {
                        let msg = self.pretty_printer.build_string_from_message(par);

                        match log_level.as_str() {
                            "trace" => {
                                tracing::trace!("{}", msg);
                                Ok(vec![])
                            }
                            "debug" => {
                                tracing::debug!("{}", msg);
                                Ok(vec![])
                            }
                            "info" => {
                                tracing::info!("{}", msg);
                                Ok(vec![])
                            }
                            "warn" => {
                                tracing::warn!("{}", msg);
                                Ok(vec![])
                            }
                            "error" => {
                                tracing::error!("{}", msg);
                                Ok(vec![])
                            }
                            _ => Err(illegal_argument_error("std_log")),
                        }
                    } else {
                        Err(illegal_argument_error("std_log"))
                    }
                }
                _ => Err(illegal_argument_error("std_log")),
            }
        } else {
            Err(illegal_argument_error("std_log"))
        }
    }

    // See casper/src/test/scala/coop/rchain/casper/helper/DeployerIdContract.scala

    pub async fn deployer_id_make(
        &mut self,
        message: (Vec<ListParWithRandom>, bool, Vec<Par>),
    ) -> Result<Vec<Par>, InterpreterError> {
        if let Some((produce, _, _, args)) = self.is_contract_call().unapply(message) {
            match args.as_slice() {
                [deployer_id_par, key_par, ack_channel] => {
                    if let (Some(deployer_id_str), Some(public_key)) = (
                        RhoString::unapply(deployer_id_par),
                        RhoByteArray::unapply(key_par),
                    ) {
                        if deployer_id_str == "deployerId" {
                            let output = vec![RhoDeployerId::create_par(public_key)];
                            produce(&output, ack_channel).await?;
                            Ok(output)
                        } else {
                            Err(illegal_argument_error("deployer_id_make"))
                        }
                    } else {
                        Err(illegal_argument_error("deployer_id_make"))
                    }
                }
                _ => Err(illegal_argument_error("deployer_id_make")),
            }
        } else {
            Err(illegal_argument_error("deployer_id_make"))
        }
    }

    // See casper/src/test/scala/coop/rchain/casper/helper/Secp256k1SignContract.scala

    pub async fn secp256k1_sign(
        &mut self,
        message: (Vec<ListParWithRandom>, bool, Vec<Par>),
    ) -> Result<Vec<Par>, InterpreterError> {
        if let Some((produce, _, _, args)) = self.is_contract_call().unapply(message) {
            match args.as_slice() {
                [hash_par, sk_par, ack_channel] => {
                    if let (Some(hash), Some(secret_key)) = (
                        RhoByteArray::unapply(hash_par),
                        RhoByteArray::unapply(sk_par),
                    ) {
                        if secret_key.len() != 32 {
                            return Err(InterpreterError::BugFoundError(format!(
                                "Invalid private key length: must be 32 bytes, got {}",
                                secret_key.len()
                            )));
                        }

                        let signing_key =
                            SigningKey::from_slice(&secret_key).expect("Invalid private key");

                        let signature: Signature = signing_key
                            .sign_prehash(&hash)
                            .expect("Failed to sign prehash");
                        let der_bytes = signature.to_der().as_bytes().to_vec();

                        let result_par = new_gbytearray_par(der_bytes, Vec::new(), false);

                        let output = vec![result_par];
                        produce(&output, ack_channel).await?;
                        Ok(output)
                    } else {
                        Err(illegal_argument_error("secp256k1_sign"))
                    }
                }
                _ => Err(illegal_argument_error("secp256k1_sign")),
            }
        } else {
            Err(illegal_argument_error("secp256k1_sign"))
        }
    }

    // See casper/src/test/scala/coop/rchain/casper/helper/SysAuthTokenContract.scala

    pub async fn sys_auth_token_make(
        &mut self,
        message: (Vec<ListParWithRandom>, bool, Vec<Par>),
    ) -> Result<Vec<Par>, InterpreterError> {
        if let Some((produce, _, _, args)) = self.is_contract_call().unapply(message) {
            match args.as_slice() {
                [ack_channel] => {
                    let auth_token = new_gsys_auth_token_par(Vec::new(), false);

                    let output = vec![auth_token];
                    produce(&output, ack_channel).await?;
                    Ok(output)
                }
                _ => Err(illegal_argument_error("sys_auth_token_make")),
            }
        } else {
            Err(illegal_argument_error("sys_auth_token_make"))
        }
    }

    //See casper/src/test/scala/coop/rchain/casper/helper/BlockDataContract.scala

    pub async fn block_data_set(
        &mut self,
        message: (Vec<ListParWithRandom>, bool, Vec<Par>),
    ) -> Result<Vec<Par>, InterpreterError> {
        if let Some((produce, _, _, args)) = self.is_contract_call().unapply(message) {
            match args.as_slice() {
                [key_par, value_par, ack_channel] => {
                    if let Some(key) = RhoString::unapply(key_par) {
                        match key.as_str() {
                            "sender" => {
                                if let Some(public_key_bytes) = RhoByteArray::unapply(value_par) {
                                    let mut block_data = self.block_data.write().await;
                                    block_data.sender = PublicKey {
                                        bytes: public_key_bytes.clone().into(),
                                    };
                                    drop(block_data);

                                    let result_par = vec![Par::default()];
                                    produce(&result_par, ack_channel).await?;
                                    Ok(result_par)
                                } else {
                                    Err(illegal_argument_error("block_data_set"))
                                }
                            }
                            "blockNumber" => {
                                if let Some(block_number) = RhoNumber::unapply(value_par) {
                                    let mut block_data = self.block_data.write().await;
                                    block_data.block_number = block_number;
                                    drop(block_data);

                                    let result_par = vec![Par::default()];
                                    produce(&result_par, ack_channel).await?;
                                    Ok(result_par)
                                } else {
                                    Err(illegal_argument_error("block_data_set"))
                                }
                            }
                            _ => Err(illegal_argument_error("block_data_set")),
                        }
                    } else {
                        Err(illegal_argument_error("block_data_set"))
                    }
                }
                _ => Err(illegal_argument_error("block_data_set")),
            }
        } else {
            Err(illegal_argument_error("block_data_set"))
        }
    }

    // See casper/src/test/scala/coop/rchain/casper/helper/CasperInvalidBlocksContract.scala

    pub async fn casper_invalid_blocks_set(
        &self,
        message: (Vec<ListParWithRandom>, bool, Vec<Par>),
        invalid_blocks: &InvalidBlocks,
    ) -> Result<Vec<Par>, InterpreterError> {
        if let Some((produce, _, _, args)) = self.is_contract_call().unapply(message) {
            match args.as_slice() {
                [new_invalid_blocks_par, ack_channel] => {
                    let mut invalid_blocks_lock = invalid_blocks.invalid_blocks.write().await;
                    *invalid_blocks_lock = new_invalid_blocks_par.clone();

                    let result_par = vec![Par::default()];
                    produce(&result_par, ack_channel).await?;
                    Ok(result_par)
                }
                _ => Err(illegal_argument_error("casper_invalid_blocks_set")),
            }
        } else {
            Err(illegal_argument_error("casper_invalid_blocks_set"))
        }
    }

    // ChromaDB section start
    #[cfg(feature = "chromadb")]
    pub async fn chroma_create_collection(
        &self,
        contract_args: (Vec<ListParWithRandom>, bool, Vec<Par>),
    ) -> Result<Vec<Par>, InterpreterError> {
        let Some((produce, _, _, args)) = self.is_contract_call().unapply(contract_args) else {
            return Err(illegal_argument_error("chroma_create_collection"));
        };

        let [collection_name_par, ignore_or_update_if_exists_par, metadata_par, ack] =
            args.as_slice()
        else {
            return Err(illegal_argument_error("chroma_create_collection"));
        };

        let (Some(collection_name), Some(ignore_or_update_if_exists), Some(metadata)) = (
            RhoString::unapply(collection_name_par),
            RhoBoolean::unapply(ignore_or_update_if_exists_par),
            // It can either be nil, or a metadata map.
            if metadata_par.is_nil() {
                Some(None)
            } else {
                <Metadata as Extractor>::unapply(metadata_par).map(Some)
            },
        ) else {
            return Err(illegal_argument_error("chroma_create_collection"));
        };

        self.chromadb_service
            .create_collection(&collection_name, ignore_or_update_if_exists, metadata)
            .await?;

        let output = vec![Par::default()];
        produce(&output, ack).await?;
        Ok(output)
    }

    #[cfg(feature = "chromadb")]
    pub async fn chroma_get_collection_meta(
        &self,
        contract_args: (Vec<ListParWithRandom>, bool, Vec<Par>),
    ) -> Result<Vec<Par>, InterpreterError> {
        let Some((produce, is_replay, previous_output, args)) =
            self.is_contract_call().unapply(contract_args)
        else {
            return Err(illegal_argument_error("chroma_get_collection_meta"));
        };

        let [collection_name_par, ack] = args.as_slice() else {
            return Err(illegal_argument_error("chroma_get_collection_meta"));
        };
        let Some(collection_name) = RhoString::unapply(collection_name_par) else {
            return Err(illegal_argument_error("chroma_get_collection_meta"));
        };

        // Common piece of code.
        if is_replay {
            produce(&previous_output, ack).await?;
            return Ok(previous_output);
        }

        let meta = self
            .chromadb_service
            .get_collection_meta(&collection_name)
            .await?;
        let result_par = match meta {
            None => RhoNil::create_par(),
            Some(inner) => inner.into(),
        };

        let output = vec![result_par];
        produce(&output, &ack).await?;
        Ok(output)
    }

    #[cfg(feature = "chromadb")]
    pub async fn chroma_upsert_entries(
        &self,
        contract_args: (Vec<ListParWithRandom>, bool, Vec<Par>),
    ) -> Result<Vec<Par>, InterpreterError> {
        let Some((produce, _, _, args)) = self.is_contract_call().unapply(contract_args) else {
            return Err(illegal_argument_error("chroma_upsert_entries"));
        };

        let [collection_name_par, entries_par, ack] = args.as_slice() else {
            return Err(illegal_argument_error("chroma_upsert_entries"));
        };
        let (Some(collection_name), Some(entries)) = (
            RhoString::unapply(collection_name_par),
            <CollectionEntries as Extractor>::unapply(entries_par),
        ) else {
            return Err(illegal_argument_error("chroma_upsert_entries"));
        };

        self.chromadb_service
            .upsert_entries(&collection_name, entries)
            .await?;

        let result_par = RhoString::create_par(collection_name);
        let output = vec![result_par];
        produce(&output, ack).await?;
        Ok(output)
    }

    #[cfg(feature = "chromadb")]
    pub async fn chroma_query(
        &self,
        contract_args: (Vec<ListParWithRandom>, bool, Vec<Par>),
    ) -> Result<Vec<Par>, InterpreterError> {
        let Some((produce, is_replay, previous_output, args)) =
            self.is_contract_call().unapply(contract_args)
        else {
            return Err(illegal_argument_error("chroma_query"));
        };

        let [collection_name_par, doc_texts_par, ack] = args.as_slice() else {
            return Err(illegal_argument_error("chroma_query"));
        };
        let (Some(collection_name), Some(doc_texts)) = (
            RhoString::unapply(collection_name_par),
            <Vec<RhoString> as Extractor>::unapply(doc_texts_par),
        ) else {
            return Err(illegal_argument_error("chroma_query"));
        };

        // Common piece of code.
        if is_replay {
            produce(&previous_output, ack).await?;
            return Ok(previous_output);
        }

        let res = self
            .chromadb_service
            .query(
                &collection_name,
                doc_texts.iter().map(|s| s.as_ref()).collect(),
            )
            .await?;

        let result_par_vec: Vec<Par> = res.into_iter().map(Into::into).collect();
        let result_par = RhoList::create_par(result_par_vec);

        let output = vec![result_par];
        produce(&output, &ack).await?;
        Ok(output)
    }

    #[cfg(feature = "chromadb")]
    pub async fn chroma_delete_documents(
        &self,
        contract_args: (Vec<ListParWithRandom>, bool, Vec<Par>),
    ) -> Result<Vec<Par>, InterpreterError> {
        let Some((produce, _, _, args)) = self.is_contract_call().unapply(contract_args) else {
            return Err(illegal_argument_error("chroma_delete_documents"));
        };

        let [collection_name_par, doc_ids_par, ack] = args.as_slice() else {
            return Err(illegal_argument_error("chroma_delete_documents"));
        };
        let (Some(collection_name), Some(doc_ids)) = (
            RhoString::unapply(collection_name_par),
            <Vec<RhoString> as Extractor>::unapply(doc_ids_par),
        ) else {
            return Err(illegal_argument_error("chroma_delete_documents"));
        };

        self.chromadb_service
            .delete_documents(&collection_name, doc_ids)
            .await?;

        let result_par = RhoString::create_par(collection_name);
        let output = vec![result_par];
        produce(&output, ack).await?;
        Ok(output)
    }

    // ChromaDB section end
}

// See casper/src/test/scala/coop/rchain/casper/helper/RhoSpec.scala

pub fn test_framework_contracts() -> Vec<Definition> {
    vec![
        Definition {
            urn: "rho:test:assertAck".to_string(),
            fixed_channel: byte_name(101),
            arity: 5,
            body_ref: 101,
            handler: {
                Box::new(|ctx| {
                    let sp = ctx.system_processes.clone();
                    Box::new(move |args| {
                        let sp = sp.clone();
                        Box::pin(async move { sp.handle_message(args).await })
                    })
                })
            },
            remainder: None,
        },
        Definition {
            urn: "rho:test:testSuiteCompleted".to_string(),
            fixed_channel: byte_name(102),
            arity: 1,
            body_ref: 102,
            handler: Box::new(|ctx| {
                let sp = ctx.system_processes.clone();
                Box::new(move |args| {
                    let sp = sp.clone();
                    Box::pin(async move { sp.handle_message(args).await })
                })
            }),
            remainder: None,
        },
        Definition {
            urn: "rho:io:stdlog".to_string(),
            fixed_channel: byte_name(103),
            arity: 2,
            body_ref: 103,
            handler: Box::new(|ctx| {
                let sp = ctx.system_processes.clone();
                Box::new(move |args| {
                    let mut sp = sp.clone();
                    Box::pin(async move { sp.std_log(args).await })
                })
            }),
            remainder: None,
        },
        Definition {
            urn: "rho:test:deployerId:make".to_string(),
            fixed_channel: byte_name(104),
            arity: 3,
            body_ref: 104,
            handler: Box::new(|ctx| {
                let sp = ctx.system_processes.clone();
                Box::new(move |args| {
                    let mut sp = sp.clone();
                    Box::pin(async move { sp.deployer_id_make(args).await })
                })
            }),
            remainder: None,
        },
        Definition {
            urn: "rho:test:crypto:secp256k1Sign".to_string(),
            fixed_channel: byte_name(105),
            arity: 3,
            body_ref: 105,
            handler: Box::new(|ctx| {
                let sp = ctx.system_processes.clone();
                Box::new(move |args| {
                    let mut sp = sp.clone();
                    Box::pin(async move { sp.secp256k1_sign(args).await })
                })
            }),
            remainder: None,
        },
        Definition {
            urn: "sys:test:authToken:make".to_string(),
            fixed_channel: byte_name(106),
            arity: 1,
            body_ref: 106,
            handler: Box::new(|ctx| {
                let sp = ctx.system_processes.clone();
                Box::new(move |args| {
                    let mut sp = sp.clone();
                    Box::pin(async move { sp.sys_auth_token_make(args).await })
                })
            }),
            remainder: None,
        },
        Definition {
            urn: "rho:test:block:data:set".to_string(),
            fixed_channel: byte_name(107),
            arity: 3,
            body_ref: 107,
            handler: Box::new(|ctx| {
                let sp = ctx.system_processes.clone();
                Box::new(move |args| {
                    let mut sp = sp.clone();
                    Box::pin(async move { sp.block_data_set(args).await })
                })
            }),
            remainder: None,
        },
        Definition {
            urn: "rho:test:casper:invalidBlocks:set".to_string(),
            fixed_channel: byte_name(108),
            arity: 2,
            body_ref: 108,
            handler: Box::new(|ctx| {
                let sp = ctx.system_processes.clone();
                let invalid_blocks = ctx.invalid_blocks.clone();
                Box::new(move |args| {
                    let sp = sp.clone();
                    let invalid_blocks = invalid_blocks.clone();
                    Box::pin(
                        async move { sp.casper_invalid_blocks_set(args, &invalid_blocks).await },
                    )
                })
            }),
            remainder: None,
        },
    ]
}

// See casper/src/test/scala/coop/rchain/casper/helper/TestResultCollector.scala

struct IsAssert;

impl IsAssert {
    pub fn unapply(p: Vec<Par>) -> Option<(String, i64, Par, String, Par)> {
        match p.as_slice() {
            [test_name_par, attempt_par, assertion_par, clue_par, ack_channel_par] => {
                if let (Some(test_name), Some(attempt), Some(clue)) = (
                    RhoString::unapply(test_name_par),
                    RhoNumber::unapply(attempt_par),
                    RhoString::unapply(clue_par),
                ) {
                    Some((
                        test_name,
                        attempt,
                        assertion_par.clone(),
                        clue,
                        ack_channel_par.clone(),
                    ))
                } else {
                    None
                }
            }
            _ => None,
        }
    }
}

struct IsComparison;

impl IsComparison {
    pub fn unapply(p: Par) -> Option<(Par, String, Par)> {
        if let Some(expr) = single_expr(&p) {
            match expr.expr_instance.unwrap() {
                ExprInstance::ETupleBody(etuple) => match etuple.ps.as_slice() {
                    [expected_par, operator_par, actual_par] => RhoString::unapply(operator_par)
                        .map(|operator| (expected_par.clone(), operator, actual_par.clone())),
                    _ => None,
                },

                _ => None,
            }
        } else {
            None
        }
    }
}

struct IsSetFinished;

impl IsSetFinished {
    pub fn unapply(p: Vec<Par>) -> Option<bool> {
        match p.as_slice() {
            [has_finished_par] => {
                RhoBoolean::unapply(has_finished_par).map(|has_finished| has_finished)
            }
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub enum RhoTestAssertion {
    RhoAssertTrue {
        test_name: String,
        is_success: bool,
        clue: String,
    },

    RhoAssertEquals {
        test_name: String,
        expected: Par,
        actual: Par,
        clue: String,
    },

    RhoAssertNotEquals {
        test_name: String,
        unexpected: Par,
        actual: Par,
        clue: String,
    },
}

impl RhoTestAssertion {
    pub fn is_success(&self) -> bool {
        match self {
            RhoTestAssertion::RhoAssertTrue { is_success, .. } => *is_success,
            RhoTestAssertion::RhoAssertEquals {
                expected, actual, ..
            } => actual == expected,
            RhoTestAssertion::RhoAssertNotEquals {
                unexpected, actual, ..
            } => actual != unexpected,
        }
    }
}

#[cfg(test)]
mod body_refs_fs_tests {
    use super::*;

    /// Every `BodyRefs::FS_*` constant catalogued here must have a
    /// unique i64 value.  Keyed to the dispatcher's
    /// `HashMap<body_ref, handler>` keyspace: two constants with
    /// the same value would silently resolve to whichever handler
    /// was registered later.  Slice 5.48's
    /// `fs_handlers_body_refs_are_unique` catches collisions WITHIN
    /// FS_HANDLERS; this pin catches collisions ACROSS the full
    /// FS_* constant set (including the trait-exempt
    /// `FS_REMOVE_DIR = 58`).
    ///
    /// The hardcoded (name, const) list below is the authoritative
    /// enumeration — a new `BodyRefs::FS_*` constant must be
    /// appended here when it lands, otherwise it's invisible to
    /// this cross-constant pin.  Slice 5.48 catches the subset of
    /// hazards that reach `FS_HANDLERS`; this one catches hazards
    /// in the constant namespace alone (e.g., someone declares
    /// `pub const FS_FOO: i64 = 42;` where 42 is already
    /// `FS_READ` — the body_ref keyspace collides).
    #[test]
    fn body_refs_fs_constants_are_unique() {
        const ENUMERATED_FS_BODY_REFS: &[(&str, i64)] = &[
            ("FS_QUARANTINE", BodyRefs::FS_QUARANTINE),
            ("FS_CLOSE", BodyRefs::FS_CLOSE),
            ("FS_FLUSH", BodyRefs::FS_FLUSH),
            ("FS_TELL", BodyRefs::FS_TELL),
            ("FS_SEEK", BodyRefs::FS_SEEK),
            ("FS_SIZE", BodyRefs::FS_SIZE),
            ("FS_EXISTS", BodyRefs::FS_EXISTS),
            ("FS_STAT", BodyRefs::FS_STAT),
            ("FS_READ", BodyRefs::FS_READ),
            ("FS_READ_AT", BodyRefs::FS_READ_AT),
            ("FS_ENTRIES_STREAM_CLOSE", BodyRefs::FS_ENTRIES_STREAM_CLOSE),
            ("FS_TRUNCATE", BodyRefs::FS_TRUNCATE),
            ("FS_CHMOD", BodyRefs::FS_CHMOD),
            ("FS_RENAME", BodyRefs::FS_RENAME),
            ("FS_CHOWN", BodyRefs::FS_CHOWN),
            ("FS_REMOVE_FILE", BodyRefs::FS_REMOVE_FILE),
            ("FS_ENTRIES_STREAM_OPEN", BodyRefs::FS_ENTRIES_STREAM_OPEN),
            ("FS_ENTRIES_STREAM_NEXT", BodyRefs::FS_ENTRIES_STREAM_NEXT),
            ("FS_ENTRIES", BodyRefs::FS_ENTRIES),
            ("FS_OPEN", BodyRefs::FS_OPEN),
            ("FS_COPY_FILE", BodyRefs::FS_COPY_FILE),
            ("FS_LOCK_RANGE", BodyRefs::FS_LOCK_RANGE),
            ("FS_LOCK_SEQUENTIAL", BodyRefs::FS_LOCK_SEQUENTIAL),
            ("FS_RELEASE_LOCK", BodyRefs::FS_RELEASE_LOCK),
            (
                "FS_RELEASE_ALL_FOR_HOLDER",
                BodyRefs::FS_RELEASE_ALL_FOR_HOLDER,
            ),
            ("FS_WRITE", BodyRefs::FS_WRITE),
            ("FS_WRITE_AT", BodyRefs::FS_WRITE_AT),
            ("FS_REMOVE_DIR", BodyRefs::FS_REMOVE_DIR),
            ("FS_MKDIR", BodyRefs::FS_MKDIR),
        ];
        const EXPECTED_FS_BODY_REF_COUNT: usize = 29;
        assert_eq!(
            ENUMERATED_FS_BODY_REFS.len(),
            EXPECTED_FS_BODY_REF_COUNT,
            "ENUMERATED_FS_BODY_REFS has {} entries but expected \
             {}.  A new BodyRefs::FS_* constant was added without \
             appending to this test's list (or an existing entry \
             was removed).  Append the new (name, const) pair and \
             bump EXPECTED_FS_BODY_REF_COUNT.",
            ENUMERATED_FS_BODY_REFS.len(),
            EXPECTED_FS_BODY_REF_COUNT,
        );

        let mut by_value = std::collections::HashMap::new();
        for (name, value) in ENUMERATED_FS_BODY_REFS {
            assert!(
                super::is_native_recorded_op(*value),
                "{name} must record its reply"
            );
            assert!(
                !super::is_native_external_process(*value),
                "{name} must use its filesystem handler"
            );
            if let Some(prior) = by_value.insert(*value, *name) {
                panic!(
                    "BodyRefs::FS_* body_ref collision: `{name}` \
                     and `{prior}` both = {value}.  The \
                     dispatcher's HashMap<body_ref, handler> would \
                     silently clobber one with the other at \
                     registration (depending on insertion order).  \
                     Pick an unused slot from the gaps in the FS_* \
                     range (currently 39-68 with gaps at 41, 54).",
                );
            }
        }
    }
}
