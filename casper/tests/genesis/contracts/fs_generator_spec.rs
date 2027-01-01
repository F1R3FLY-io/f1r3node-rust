//! End-to-end genesis-through-runtime test for the FsGenesis deploy.
//! Verifies:
//!   (a) `fs_generator` executes at genesis without error.
//!   (b) The resulting Fs cap is registered at the URI derived from
//!       `FS_GENERATOR_PUB_KEY`.
//!   (c) A user deploy can resolve that URI and invoke `openFile` —
//!       receiving the expected `FSERR_UNSUPPORTED` under the
//!       empty-bundle MVP.
//!
//! Mirrors `stack_spec.rs` / `list_ops_spec.rs` structure but
//! generates the `.rho` test source inline via `format!()` because
//! the target URI is a Blake2b256 hash of `FS_GENERATOR_PUB_KEY` and
//! isn't stable at .rho-file-authoring time.
//!
//! Complements the parse/normalize/signature/shape checks already in
//! `standard_deploys_spec.rs` — those cover deploy construction; this
//! covers deploy EXECUTION at genesis + user-scope lookup.
//!
//! Ported from the fileio branch (Wave 5 PR 5.7); the populated-
//! bundle variants land as follow-up slices (5.150-5.152) now that
//! the real fs_remove_dir handler + full populated-bundle genesis
//! plumbing are on triage.

use std::collections::HashMap;

use casper::rust::genesis::contracts::fs_genesis::{
    BundleConsensusMode, BundleEntry, BundleEntryKind,
};
use casper::rust::genesis::contracts::{fs_genesis, standard_deploys};
use rholang::rust::build::compile_rholang_source::CompiledRholangSource;

use crate::genesis::contracts::GENESIS_TEST_TIMEOUT;
use crate::helper::rho_spec::RhoSpec;
use crate::util::genesis_builder::GenesisBuilder;

#[tokio::test]
async fn fs_generator_spec() {
    // Derive the registry URI where fs_generator published the Fs cap.
    let fs_uri = fs_genesis::fs_genesis_uri(&standard_deploys::FS_GENERATOR_PUB_KEY);

    // Compose the RhoSpec test source: look up the Fs cap, attempt an
    // openFile on a non-existent logical name (empty-bundle MVP →
    // FSERR_UNSUPPORTED), assert the reply shape.
    let test_source = format!(
        r#"
new
  rl(`rho:registry:lookup`),
  RhoSpecCh,
  fsCh,
  test_lookup_returns_fs_cap,
  test_open_file_on_empty_bundle_yields_unsupported,
  test_stdout_returns_working_cap
in {{
  rl!(`rho:id:zphjgsfy13h1k85isc8rtwtgt3t9zzt5pjd5ihykfmyapfc4wt3x5h`, *RhoSpecCh) |
  for(@(_, RhoSpec) <- RhoSpecCh) {{
    @RhoSpec!("testSuite",
      [
        ("fs cap is registered and resolvable", *test_lookup_returns_fs_cap),
        ("openFile on empty bundle yields FSERR_UNSUPPORTED",
         *test_open_file_on_empty_bundle_yields_unsupported),
        ("stdout returns a working Stdout cap",
         *test_stdout_returns_working_cap)
      ])
  }} |

  rl!(`{fs_uri}`, *fsCh) |
  for(@(_, fs) <- fsCh) {{

    // Test 1: the registry lookup returned a non-Nil value.  Trivially
    // true if fsCh received anything (RhoSpec harness fails on missing
    // register lookup).  Verify by asserting a String pattern equality
    // — we use a trivial always-true assertion because RhoSpec asserts
    // predicates, and the fact that `for(@(_, fs) <- fsCh)` fired means
    // the URI resolved.
    contract test_lookup_returns_fs_cap(rhoSpec, _, ackCh) = {{
      rhoSpec!("assert", (true, "==", true),
        "Fs URI resolves to a cap (fsCh fired)", *ackCh)
    }} |

    // Test 2: openFile on a logical name not in the (empty) bundle
    // must return [false, "FSERR_UNSUPPORTED", ...].  Uses the agent-
    // dispatch `!?` sugar to avoid manual return-channel plumbing.
    contract test_open_file_on_empty_bundle_yields_unsupported(rhoSpec, _, ackCh) = {{
      try @[_cap] <- @fs!?("openFile", "nonexistent.txt", {{}}) {{
        rhoSpec!("assert", ([true, _cap], "==", "FSERR_UNSUPPORTED tuple"),
          "openFile on empty bundle → FSERR_UNSUPPORTED", *ackCh)
      }}
      catch @[code, _msg] {{
        match code {{
          "FSERR_UNSUPPORTED" => {{
            rhoSpec!("assert", (true, "==", true),
              "openFile on empty bundle → FSERR_UNSUPPORTED", *ackCh)
          }}
          _ => {{
            rhoSpec!("assert", (code, "==", "FSERR_UNSUPPORTED"),
              "openFile on empty bundle → FSERR_UNSUPPORTED", *ackCh)
          }}
        }}
      }}
    }} |

    // Test 3: stdout() must return [true, cap].  Under shared-Fs MVP
    // this cap wraps fd 1 for all deploys; per-principal delegation
    // is a candidate powerbox slice (not scheduled post-PB-M-1
    // narrowing — shards may keep the shared-fd shape).
    contract test_stdout_returns_working_cap(rhoSpec, _, ackCh) = {{
      try @[_cap] <- @fs!?("stdout") {{
        rhoSpec!("assert", (true, "==", true),
          "fs.stdout() returns [true, cap]", *ackCh)
      }}
      catch @[code, msg] {{
        rhoSpec!("assert", ([false, code, msg], "==", "[true, cap] shape"),
          "fs.stdout() returns [true, cap]", *ackCh)
      }}
    }}
  }}
}}
"#
    );

    let compiled =
        CompiledRholangSource::new(test_source, HashMap::new(), "FsGeneratorSpec".to_string())
            .expect("Failed to compile FsGenerator E2E test source");

    let spec = RhoSpec::new(compiled, vec![], GENESIS_TEST_TIMEOUT);
    spec.run_tests()
        .await
        .expect("FsGenerator E2E spec tests failed");
}

/// H-P7-8 / H-25-COV-1 / H-P7-8-E2E (fileio Phase 7 whole-review,
/// 2026-08-05/06): populated-bundle end-to-end — Oracular File entry.
///
/// Two fileio-era fixes landed together:
///
/// 1. `format_bundle_for_rholang` emits `(parent_dir, filename)` for
///    File entries instead of `(full_path, "")` (H-P7-8).  Pre-fix,
///    `Fs.openFile` for any populated File entry cascaded to
///    `safe_descend(root, rel="")` → `QuarantineError::Empty` →
///    silent `[false, "FSERR_BAD_ARG", "empty relative path"]`.
///    Triage carries this fix.
///
/// 2. On fileio, 7 native handler arity registrations in the pre-
///    trait `fs_native_def` block (rho_runtime.rs) were updated from
///    pre-slice-26 arities to post-slice-26 (H-P7-8-E2E).  Triage
///    doesn't have this failure mode: dispatch goes through the
///    `FsHandler::ARITY` trait const + framework check (slice 5.31),
///    so each handler's arity is pinned at registration via
///    `const ARITY: usize = ...;` and the arity-mismatch class the
///    fileio comment describes is structurally impossible.
///
/// Test coverage:
/// - **Fs.openFile early-return path** on a populated-bundle
///   runtime (name not in bundle → FSERR_UNSUPPORTED).
/// - **Fs.openFile populated-name path** (name IS in bundle →
///   real openFileImpl → fs_stat + fs_open + File mint chain
///   against native syscalls in a real tempdir file).
/// - **File.readN on the returned cap** through fs_read with an
///   exact-bytes assertion against the seeded content.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn fs_generator_populated_bundle_installs_and_dispatches() {
    // Boot-time on-disk setup: a real file the operator has
    // provisioned.  The tempdir survives until the test ends.
    let dir = tempfile::tempdir().expect("tempdir");
    let file_path = dir.path().join("data.bin");
    std::fs::write(&file_path, b"hello populated bundle").expect("seed file");
    let canon = std::fs::canonicalize(&file_path).expect("canonicalize");

    // Build an Oracular `r` bundle entry for the tempdir file.
    // `try_new` exercises the same validator path production uses.
    let entry = BundleEntry::try_new(
        "myfile".to_string(),
        canon.clone(),
        BundleEntryKind::File,
        "r".to_string(),
        BundleConsensusMode::Oracular,
    )
    .expect("bundle entry construction");

    // Genesis parameters carrying the populated bundle.
    let mut params = GenesisBuilder::build_genesis_parameters_with_defaults(None, None);
    params.2.fs_bundle = vec![entry];

    let fs_uri = fs_genesis::fs_genesis_uri(&standard_deploys::FS_GENERATOR_PUB_KEY);

    // Test source: look up the Fs cap, openFile("myfile", {}), assert
    // [true, fileCap].  Then File.readN(64) and assert [true, bytes]
    // — proves the full chain from Fs.openFile through fs_stat +
    // fs_open + fs_read lands on the tempdir file.
    let test_source = format!(
        r#"
new
  rl(`rho:registry:lookup`),
  RhoSpecCh,
  fsCh,
  test_fs_early_return_on_populated_bundle,
  test_openfile_populated_returns_file_cap,
  test_readbytes_returns_file_contents
in {{
  rl!(`rho:id:zphjgsfy13h1k85isc8rtwtgt3t9zzt5pjd5ihykfmyapfc4wt3x5h`, *RhoSpecCh) |
  for(@(_, RhoSpec) <- RhoSpecCh) {{
    @RhoSpec!("testSuite",
      [
        ("Fs.openFile early-return works with populated bundle installed",
         *test_fs_early_return_on_populated_bundle),
        ("Fs.openFile on populated name returns [true, cap]",
         *test_openfile_populated_returns_file_cap),
        ("File.readN on returned cap returns file contents",
         *test_readbytes_returns_file_contents)
      ])
  }} |

  rl!(`{fs_uri}`, *fsCh) |
  for(@(_, fs) <- fsCh) {{

    // Test 1 (early-return diagnostic): openFile on a name NOT in
    // the bundle emits [false, FSERR_UNSUPPORTED, ...] without
    // calling openFileImpl.  Proves the populated-bundle genesis
    // path runs cleanly and the Fs cap dispatches openFile.
    contract test_fs_early_return_on_populated_bundle(rhoSpec, _, ackCh) = {{
      try @[_cap] <- @fs!?("openFile", "nonexistent-name", {{}}) {{
        rhoSpec!("assert", ([true, _cap], "==", "[false, FSERR_UNSUPPORTED, _]"),
          "Fs.openFile early-return under populated bundle", *ackCh)
      }}
      catch @[code, _msg] {{
        match code {{
          "FSERR_UNSUPPORTED" => {{
            rhoSpec!("assert", (true, "==", true),
              "Fs.openFile early-return under populated bundle", *ackCh)
          }}
          _ => {{
            rhoSpec!("assert", (code, "==", "FSERR_UNSUPPORTED"),
              "Fs.openFile early-return under populated bundle", *ackCh)
          }}
        }}
      }}
    }} |

    // Test 2: openFile on the provisioned name.  Exercises the
    // full openFileImpl → fs_stat + fs_open + File mint chain
    // against real native syscalls.  Requires the multi-thread
    // runtime flavor so spawn_blocking hand-off doesn't deadlock.
    contract test_openfile_populated_returns_file_cap(rhoSpec, _, ackCh) = {{
      try @[_cap] <- @fs!?("openFile", "myfile", {{}}) {{
        rhoSpec!("assert", (true, "==", true),
          "openFile on populated name returns [true, cap]", *ackCh)
      }}
      catch @[code, msg] {{
        rhoSpec!("assert", ([false, code, msg], "==", "[true, cap] shape"),
          "openFile on populated name returns [true, cap]", *ackCh)
      }}
    }} |

    // Test 3: exercise File.readN on the returned cap.  Reads up
    // to 64 bytes from the tempdir file's contents through the
    // full Fs → File → fs_read syscall chain.
    //
    // M-13 fix (2026-08-06): assert the returned bytes ARE the
    // exact contents of the seeded file (b"hello populated
    // bundle" = 22 bytes = 44 hex chars).  Pre-fix, the test
    // only asserted shape `[true, _bytes]`, so a regression
    // returning `[true, empty_bytes]` or `[true, wrong_bytes]`
    // would pass silently.
    contract test_readbytes_returns_file_contents(rhoSpec, _, ackCh) = {{
      try @[fileCap] <- @fs!?("openFile", "myfile", {{}}) {{
        try @[bytes] <- @fileCap!?("readN", 64) {{
          rhoSpec!("assert",
            (bytes, "==", "68656c6c6f20706f70756c617465642062756e646c65".hexToBytes()),
            "readN returns exact seeded file contents", *ackCh)
        }}
        catch @[code, msg] {{
          rhoSpec!("assert", ([false, code, msg], "==", "[true, bytes]"),
            "readN returns [true, bytes]", *ackCh)
        }}
      }}
      catch @[code, msg] {{
        rhoSpec!("assert", ([false, code, msg], "==", "[true, fileCap]"),
          "openFile on populated name must succeed", *ackCh)
      }}
    }}
  }}
}}
"#
    );

    let compiled = CompiledRholangSource::new(
        test_source,
        HashMap::new(),
        "FsGeneratorPopulatedBundleSpec".to_string(),
    )
    .expect("compile populated-bundle test source");

    let spec = RhoSpec::new_with_genesis_parameters(compiled, vec![], GENESIS_TEST_TIMEOUT, params);
    spec.run_tests()
        .await
        .expect("populated-bundle FsGenerator spec failed");
}

/// CRIT-1 fix (fileio 2026-08-06): populated-Dir-bundle end-to-end.
///
/// Post-H-P7-8, the bundle emit shape at
/// `fs_genesis.rs::format_bundle_for_rholang` splits File entries as
/// `(parent_dir, filename)` (so the Fs.openFile call chain gives
/// safe_descend a real leaf) but keeps Dir entries as
/// `(canon_path, "")` — Dir caps root ON the provisioned path, not
/// inside it, so a nested `Dir.openFile("child")` uses
/// `openFileImpl(canonRoot=dir, subPath="", rel="child")` and works.
///
/// The CRIT-1 bug (pre-fix): `Fs.openDir("mydir", {})` on a
/// populated Dir entry composed
/// `openDirImpl(canonRoot=dir, subPath="", rel="")` →
/// `openDirImplInner` did `joinRel("", "") = ""` →
/// `fsStat(root, "")` → `safe_descend(root, "")` →
/// `QuarantineError::Empty` → silent
/// `[false, "FSERR_BAD_ARG", "empty relative path"]` from every
/// `Fs.openDir` call in production.  Every populated Dir bundle
/// entry was unreachable via the operator-facing API surface.  The
/// same failure class as H-P7-8 (which fixed the File side); Dir
/// was overlooked.
///
/// Fix (Dir.rho): `openDirImplInner` special-cases `joined == ""`
/// (the root-Dir mint path) and skips the mint-time `fsStat` verify
/// — boot validation has already confirmed the root exists + is a
/// directory + not a symlink + has no hard-linked children.  Nested
/// `Dir.openDir("child")` still runs the verify because `joined`
/// is non-empty.  Triage carries this Dir.rho fix.
///
/// This test proves:
/// - `Fs.openDir` on a populated Dir entry returns `[true, dirCap]`
///   (was the silent-hang / silent-FSERR case pre-fix).
/// - `Dir.openFile("child")` on the returned cap succeeds against
///   a real tempdir file — sandbox root is still the provisioned
///   dir, not `/` (would be a sandbox escape under an alternative
///   fix that emitted `("/", dir_name)` symmetric to File entries).
/// - The subpath-op path (which was ALREADY working via joined =
///   non-empty rel) still works and is now reachable in the same
///   deploy as the root-Dir mint.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn fs_generator_populated_dir_bundle_opendir_and_subops() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = std::fs::canonicalize(dir.path()).expect("canonicalize");

    // Seed a child file inside the provisioned directory so we can
    // exercise the subpath op path.
    let child_path = root.join("child.txt");
    std::fs::write(&child_path, b"child contents").expect("seed child");

    // Bundle the DIRECTORY (not the file), as though the operator
    // wrote `oracle-static-dirs { "shareddir" = "..." }` in HOCON.
    let entry = BundleEntry::try_new(
        "shareddir".to_string(),
        root.clone(),
        BundleEntryKind::Dir,
        "r".to_string(),
        BundleConsensusMode::Oracular,
    )
    .expect("bundle entry construction");

    let mut params = GenesisBuilder::build_genesis_parameters_with_defaults(None, None);
    params.2.fs_bundle = vec![entry];

    let fs_uri = fs_genesis::fs_genesis_uri(&standard_deploys::FS_GENERATOR_PUB_KEY);

    let test_source = format!(
        r#"
new
  rl(`rho:registry:lookup`),
  RhoSpecCh,
  fsCh,
  test_opendir_returns_dir_cap,
  test_dir_openfile_child_succeeds
in {{
  rl!(`rho:id:zphjgsfy13h1k85isc8rtwtgt3t9zzt5pjd5ihykfmyapfc4wt3x5h`, *RhoSpecCh) |
  for(@(_, RhoSpec) <- RhoSpecCh) {{
    @RhoSpec!("testSuite",
      [
        ("Fs.openDir on populated dir bundle returns [true, dirCap]",
         *test_opendir_returns_dir_cap),
        ("Dir.openFile on returned root dir cap reads child file",
         *test_dir_openfile_child_succeeds)
      ])
  }} |

  rl!(`{fs_uri}`, *fsCh) |
  for(@(_, fs) <- fsCh) {{

    // Test A: the CRIT-1 regression pin.  Pre-fix, this hung on
    // safe_descend(root, "") → FSERR_BAD_ARG "empty relative
    // path" delivered instead of a Dir cap.
    contract test_opendir_returns_dir_cap(rhoSpec, _, ackCh) = {{
      try @[_dirCap] <- @fs!?("openDir", "shareddir", {{}}) {{
        rhoSpec!("assert", (true, "==", true),
          "openDir on populated dir bundle returns [true, cap]", *ackCh)
      }}
      catch @[code, msg] {{
        rhoSpec!("assert", ([false, code, msg], "==", "[true, dirCap]"),
          "openDir on populated dir bundle returns [true, cap]", *ackCh)
      }}
    }} |

    // Test B: prove the sandbox root is correct.  Dir.openFile
    // uses `openFileImpl(canonRoot=dir, subPath="", rel="child.txt")`
    // → `safe_descend(dir_root, "child.txt")` which resolves inside
    // the provisioned tree.  If the fix had emitted `("/", "shareddir")`
    // instead (making canonRoot=`/`), openFile might succeed but
    // the sandbox would be `/`, not `shareddir` — this test alone
    // doesn't detect that regression, but the fix chosen preserves
    // the invariant by construction (canonRoot unchanged).
    contract test_dir_openfile_child_succeeds(rhoSpec, _, ackCh) = {{
      try @[dirCap] <- @fs!?("openDir", "shareddir", {{}}) {{
        try @[fileCap] <- @dirCap!?("openFile", "child.txt", {{"mode": "r"}}) {{
          try @[_bytes] <- @fileCap!?("readN", 64) {{
            rhoSpec!("assert", (true, "==", true),
              "Dir.openFile('child.txt') opens and readN succeeds",
              *ackCh)
          }}
          catch @[code, msg] {{
            rhoSpec!("assert", ([false, code, msg], "==", "[true, bytes]"),
              "Dir.openFile('child.txt') opens and readN succeeds",
              *ackCh)
          }}
        }}
        catch @[code, msg] {{
          rhoSpec!("assert", ([false, code, msg], "==", "[true, fileCap]"),
            "Dir.openFile('child.txt') must succeed", *ackCh)
        }}
      }}
      catch @[code, msg] {{
        rhoSpec!("assert", ([false, code, msg], "==", "[true, dirCap]"),
          "Fs.openDir on populated dir bundle must succeed", *ackCh)
      }}
    }}
  }}
}}
"#
    );

    let compiled = CompiledRholangSource::new(
        test_source,
        HashMap::new(),
        "FsGeneratorPopulatedDirBundleSpec".to_string(),
    )
    .expect("compile populated-dir-bundle test source");

    let spec = RhoSpec::new_with_genesis_parameters(compiled, vec![], GENESIS_TEST_TIMEOUT, params);
    spec.run_tests()
        .await
        .expect("populated-dir-bundle FsGenerator spec failed");
}
