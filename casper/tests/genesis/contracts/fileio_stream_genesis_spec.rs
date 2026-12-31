//! Phase 4 Stream-library end-to-end regressions.
//!
//! Verifies the LineStream negative-path matrix mandated by plan
//! §Test infrastructure line 778:
//!
//!   `LineStream.chunk` / `foldChunks` / `foldConcurrent` /
//!   `mapReduce` all → `[false, "FSERR_UNSUPPORTED", _]`
//!
//! Rationale: LineStream's outer chunk container would require
//! multiple concurrently-active inner CharStreams sharing the source
//! cursor (spec §Stream §111), violating the single-active-inner rule.
//! The `chunk` chunkBuilder returns FSERR_UNSUPPORTED at the container-
//! pack step (File.rho line 4443); `foldChunks` propagates that error
//! unchanged (comment at Stream.rho line 277); `foldConcurrent` and
//! `mapReduce` are unimplemented and fall through to the agent's
//! `default(...@args)` arm which returns the same error code.
//!
//! Also pins Stream error-propagation on the sequential combinators:
//! calling `fold` / `foldChunks` on an explicitly-closed stream must
//! return `FSERR_CLOSED` from the state-cell peek, not silently
//! succeed with the initial accumulator.

use std::collections::HashMap;

use casper::rust::genesis::contracts::fs_genesis::{
    BundleConsensusMode, BundleEntry, BundleEntryKind,
};
use casper::rust::genesis::contracts::{fs_genesis, standard_deploys};
use rholang::rust::build::compile_rholang_source::CompiledRholangSource;

use crate::genesis::contracts::GENESIS_TEST_TIMEOUT;
use crate::helper::rho_spec::RhoSpec;
use crate::util::genesis_builder::GenesisBuilder;

/// Build a bundled File "target" in "r" mode over a tempfile
/// pre-populated with multi-line content, and return the genesis
/// parameters plus the fs_uri.
fn bundle_lines_file() -> (
    tempfile::TempDir,
    crate::util::genesis_builder::GenesisParameters,
    String,
) {
    let dir = tempfile::tempdir().expect("tempdir");
    let file_path = dir.path().join("lines.txt");
    std::fs::write(&file_path, b"alpha\nbeta\ngamma\n").expect("seed file");
    let canon = std::fs::canonicalize(&file_path).expect("canonicalize");

    let entry = BundleEntry::try_new(
        "target".to_string(),
        canon,
        BundleEntryKind::File,
        "r".to_string(),
        BundleConsensusMode::Oracular,
    )
    .expect("bundle entry construction");

    let mut params = GenesisBuilder::build_genesis_parameters_with_defaults(None, None);
    params.2.fs_bundle = vec![entry];

    let fs_uri = fs_genesis::fs_genesis_uri(&standard_deploys::FS_GENERATOR_PUB_KEY);
    (dir, params, fs_uri)
}

/// LineStream.chunk(n) → FSERR_UNSUPPORTED.  Pins File.rho line 4443's
/// outer chunkBuilder rejection through the full Stream.chunk dispatch.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn line_stream_chunk_returns_fserr_unsupported() {
    let (_dir, params, fs_uri) = bundle_lines_file();

    let test_source = format!(
        r#"
new
  rl(`rho:registry:lookup`),
  RhoSpecCh,
  fsCh,
  test_line_stream_chunk_unsupported
in {{
  rl!(`rho:id:zphjgsfy13h1k85isc8rtwtgt3t9zzt5pjd5ihykfmyapfc4wt3x5h`, *RhoSpecCh) |
  for(@(_, RhoSpec) <- RhoSpecCh) {{
    @RhoSpec!("testSuite",
      [("LineStream.chunk returns FSERR_UNSUPPORTED", *test_line_stream_chunk_unsupported)])
  }} |

  rl!(`{fs_uri}`, *fsCh) |
  for(@(_, fs) <- fsCh) {{
    contract test_line_stream_chunk_unsupported(rhoSpec, _, ackCh) = {{
      try @[file] <- @fs!?("openFile", "target", {{"mode": "r"}}) {{
        try @[lineStream] <- @file!?("lines") {{
          try @[_v] <- @lineStream!?("chunk", 10) {{
            rhoSpec!("assert", ([true, _v], "==", "[false, FSERR_UNSUPPORTED, _]"),
              "chunk on LineStream must NOT succeed", *ackCh)
          }}
          catch @[code, _msg] {{
            match code {{
              "FSERR_UNSUPPORTED" => {{
                rhoSpec!("assert", (true, "==", true),
                  "chunk on LineStream returns FSERR_UNSUPPORTED", *ackCh)
              }}
              _ => {{
                rhoSpec!("assert", (code, "==", "FSERR_UNSUPPORTED"),
                  "chunk on LineStream returns FSERR_UNSUPPORTED", *ackCh)
              }}
            }}
          }}
        }}
        catch @[code, msg] {{
          rhoSpec!("assert", ([false, code, msg], "==", "[true, lineStream]"),
            "file.lines() must succeed", *ackCh)
        }}
      }}
      catch @[code, msg] {{
        rhoSpec!("assert", ([false, code, msg], "==", "[true, file]"),
          "openFile must succeed", *ackCh)
      }}
    }}
  }}
}}
"#
    );

    let compiled = CompiledRholangSource::new(
        test_source,
        HashMap::new(),
        "LineStreamChunkSpec".to_string(),
    )
    .expect("compile line_stream_chunk spec");

    let spec = RhoSpec::new_with_genesis_parameters(compiled, vec![], GENESIS_TEST_TIMEOUT, params);
    spec.run_tests()
        .await
        .expect("line_stream_chunk spec failed");
}

/// LineStream.foldChunks propagates chunk's FSERR_UNSUPPORTED.  Pins
/// Stream.rho line 277's "foldChunks surfaces that same error unchanged"
/// contract through foldChunksLoop.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn line_stream_foldchunks_returns_fserr_unsupported() {
    let (_dir, params, fs_uri) = bundle_lines_file();

    let test_source = format!(
        r#"
new
  rl(`rho:registry:lookup`),
  RhoSpecCh,
  fsCh,
  noopCombine,
  test_line_stream_foldchunks_unsupported
in {{
  rl!(`rho:id:zphjgsfy13h1k85isc8rtwtgt3t9zzt5pjd5ihykfmyapfc4wt3x5h`, *RhoSpecCh) |
  for(@(_, RhoSpec) <- RhoSpecCh) {{
    @RhoSpec!("testSuite",
      [("LineStream.foldChunks returns FSERR_UNSUPPORTED",
        *test_line_stream_foldchunks_unsupported)])
  }} |

  rl!(`{fs_uri}`, *fsCh) |
  for(@(_, fs) <- fsCh) {{
    contract noopCombine(returnCh, @acc, @_chunk) = {{ returnCh!(acc) }} |
    contract test_line_stream_foldchunks_unsupported(rhoSpec, _, ackCh) = {{
      try @[file] <- @fs!?("openFile", "target", {{"mode": "r"}}) {{
        try @[lineStream] <- @file!?("lines") {{
          try @[_v] <- @lineStream!?("foldChunks", 0, 10, *noopCombine) {{
            rhoSpec!("assert", ([true, _v], "==", "[false, FSERR_UNSUPPORTED, _]"),
              "foldChunks on LineStream must NOT succeed", *ackCh)
          }}
          catch @[code, _msg] {{
            match code {{
              "FSERR_UNSUPPORTED" => {{
                rhoSpec!("assert", (true, "==", true),
                  "foldChunks on LineStream returns FSERR_UNSUPPORTED", *ackCh)
              }}
              _ => {{
                rhoSpec!("assert", (code, "==", "FSERR_UNSUPPORTED"),
                  "foldChunks on LineStream returns FSERR_UNSUPPORTED", *ackCh)
              }}
            }}
          }}
        }}
        catch @[code, msg] {{
          rhoSpec!("assert", ([false, code, msg], "==", "[true, lineStream]"),
            "file.lines() must succeed", *ackCh)
        }}
      }}
      catch @[code, msg] {{
        rhoSpec!("assert", ([false, code, msg], "==", "[true, file]"),
          "openFile must succeed", *ackCh)
      }}
    }}
  }}
}}
"#
    );

    let compiled = CompiledRholangSource::new(
        test_source,
        HashMap::new(),
        "LineStreamFoldChunksSpec".to_string(),
    )
    .expect("compile line_stream_foldchunks spec");

    let spec = RhoSpec::new_with_genesis_parameters(compiled, vec![], GENESIS_TEST_TIMEOUT, params);
    spec.run_tests()
        .await
        .expect("line_stream_foldchunks spec failed");
}

/// LineStream.foldConcurrent / .mapReduce return FSERR_UNSUPPORTED
/// via the explicit chunk-builder probe at the top of each method
/// (spec §255 / §289).  Pins the EXACT re-wrapped message text each
/// method emits — a refactor that skipped the re-wrap and forwarded
/// the raw probe reply verbatim ("chunk unsupported on LineStream
/// (single-active-inner rule)") would leak chunk-builder-layer
/// verbiage into the parallel-combinator error surface and would
/// fail this assertion.
///
/// Runs both dispatches sequentially against the same LineStream so
/// the whole-outer-stream sequential lock (Phase 8 slice 8a step 4e-4)
/// only needs one acquisition — running foldConcurrent + mapReduce as
/// two independent testSuite entries would race for the same-path
/// sequential lock with distinct holders, blocking the second forever.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn line_stream_parallel_combinators_return_fserr_unsupported() {
    let (_dir, params, fs_uri) = bundle_lines_file();

    let test_source = format!(
        r#"
new
  rl(`rho:registry:lookup`),
  RhoSpecCh,
  fsCh,
  noopBinary,
  noopUnary,
  test_line_stream_parallel_unsupported
in {{
  rl!(`rho:id:zphjgsfy13h1k85isc8rtwtgt3t9zzt5pjd5ihykfmyapfc4wt3x5h`, *RhoSpecCh) |
  for(@(_, RhoSpec) <- RhoSpecCh) {{
    @RhoSpec!("testSuite",
      [("LineStream.foldConcurrent and .mapReduce return FSERR_UNSUPPORTED",
        *test_line_stream_parallel_unsupported)])
  }} |

  rl!(`{fs_uri}`, *fsCh) |
  for(@(_, fs) <- fsCh) {{
    contract noopBinary(returnCh, @acc, @_v) = {{ returnCh!(acc) }} |
    contract noopUnary(returnCh, @v) = {{ returnCh!(v) }} |
    contract test_line_stream_parallel_unsupported(rhoSpec, _, ackCh) = {{
      try @[file] <- @fs!?("openFile", "target", {{"mode": "r"}}) {{
        try @[lineStream] <- @file!?("lines") {{
          for(@rFold <- @lineStream!?("foldConcurrent", 0, *noopBinary, 4)) {{
            for(@rMap <- @lineStream!?("mapReduce", *noopUnary, *noopBinary, 0, 4)) {{
              rhoSpec!("assert",
                ([rFold, rMap], "==",
                 [[false, "FSERR_UNSUPPORTED",
                   "foldConcurrent not supported for this specialization"],
                  [false, "FSERR_UNSUPPORTED",
                   "mapReduce not supported for this specialization"]]),
                "foldConcurrent and mapReduce both return FSERR_UNSUPPORTED with method-specific messages",
                *ackCh)
            }}
          }}
        }}
        catch @[code, msg] {{
          rhoSpec!("assert", ([false, code, msg], "==", "[true, lineStream]"),
            "file.lines() must succeed", *ackCh)
        }}
      }}
      catch @[code, msg] {{
        rhoSpec!("assert", ([false, code, msg], "==", "[true, file]"),
          "openFile must succeed", *ackCh)
      }}
    }}
  }}
}}
"#
    );

    let compiled = CompiledRholangSource::new(
        test_source,
        HashMap::new(),
        "LineStreamParallelSpec".to_string(),
    )
    .expect("compile line_stream_parallel spec");

    let spec = RhoSpec::new_with_genesis_parameters(compiled, vec![], GENESIS_TEST_TIMEOUT, params);
    spec.run_tests()
        .await
        .expect("line_stream_parallel spec failed");
}

/// Stream.fold on an explicitly-closed stream returns FSERR_CLOSED.
/// Guards against a silent-success-with-init regression where fold
/// might treat a closed source as "no more elements" and return
/// `[true, init]` without diagnosis.  The underlying discipline is:
/// `close()` transitions state → "closed"; subsequent next() calls
/// short-circuit with FSERR_CLOSED (Stream.rho line 145-147); fold's
/// loop propagates that terminal reply unchanged.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stream_fold_on_closed_returns_fserr_closed() {
    let (_dir, params, fs_uri) = bundle_lines_file();

    let test_source = format!(
        r#"
new
  rl(`rho:registry:lookup`),
  RhoSpecCh,
  fsCh,
  noopCombine,
  test_fold_on_closed_stream
in {{
  rl!(`rho:id:zphjgsfy13h1k85isc8rtwtgt3t9zzt5pjd5ihykfmyapfc4wt3x5h`, *RhoSpecCh) |
  for(@(_, RhoSpec) <- RhoSpecCh) {{
    @RhoSpec!("testSuite",
      [("fold on closed stream returns FSERR_CLOSED", *test_fold_on_closed_stream)])
  }} |

  rl!(`{fs_uri}`, *fsCh) |
  for(@(_, fs) <- fsCh) {{
    contract noopCombine(returnCh, @acc, @_v) = {{ returnCh!(acc) }} |
    contract test_fold_on_closed_stream(rhoSpec, _, ackCh) = {{
      try @[file] <- @fs!?("openFile", "target", {{"mode": "r"}}) {{
        try @[byteStream] <- @file!?("bytes") {{
          try <- @byteStream!?("close") {{
            try @[_v] <- @byteStream!?("fold", 0, *noopCombine) {{
              rhoSpec!("assert", ([true, _v], "==", "[false, FSERR_CLOSED, _]"),
                "fold on closed byteStream must NOT succeed", *ackCh)
            }}
            catch @[code, _msg] {{
              match code {{
                "FSERR_CLOSED" => {{
                  rhoSpec!("assert", (true, "==", true),
                    "fold on closed byteStream returns FSERR_CLOSED", *ackCh)
                }}
                _ => {{
                  rhoSpec!("assert", (code, "==", "FSERR_CLOSED"),
                    "fold on closed byteStream returns FSERR_CLOSED", *ackCh)
                }}
              }}
            }}
          }}
          catch @[code, msg] {{
            rhoSpec!("assert", ([false, code, msg], "==", "[true]"),
              "byteStream.close() must succeed", *ackCh)
          }}
        }}
        catch @[code, msg] {{
          rhoSpec!("assert", ([false, code, msg], "==", "[true, byteStream]"),
            "file.bytes() must succeed", *ackCh)
        }}
      }}
      catch @[code, msg] {{
        rhoSpec!("assert", ([false, code, msg], "==", "[true, file]"),
          "openFile must succeed", *ackCh)
      }}
    }}
  }}
}}
"#
    );

    let compiled = CompiledRholangSource::new(
        test_source,
        HashMap::new(),
        "StreamFoldClosedSpec".to_string(),
    )
    .expect("compile stream_fold_closed spec");

    let spec = RhoSpec::new_with_genesis_parameters(compiled, vec![], GENESIS_TEST_TIMEOUT, params);
    spec.run_tests()
        .await
        .expect("stream_fold_closed spec failed");
}
