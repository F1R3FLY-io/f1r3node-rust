# F1R3Lang developer guide

This guide tells a developer how to build, run and test F1R3Lang at the
development snapshot `f1r3lang-dev-snapshot-20261212`. It lists the
features that work and the known limits. The F1R3Lang M1 campaign continues on
its own branches after this snapshot, so start your own work from the tag.

## Snapshot

The tag `f1r3lang-dev-snapshot-20261212` names the snapshot commit in the node
and MeTTaIL repositories. At this tag the node takes MeTTaIL and the parser by
git revision, so a build needs only the node checkout.

| Repository | Snapshot commit | Content |
| --- | --- | --- |
| `F1R3FLY-io/f1r3node-rust` (the node) | The tagged commit | Node `8ec590412`, this guide, and the git pins |
| `F1R3FLY-io/mettail-rust` (MeTTaIL) | `e3c492dcd`, the tagged commit | MeTTaIL `60864c65a` (batch B1 included), with the node crates pinned to the node commit `302e75a74` |
| `F1R3FLY-io/rholang-rs` (Rholang parser) | `02cef80d` | The published parser revision |

Toolchain: Rust `nightly-2026-09-03` (`rustc 1.100.0-nightly (2e2b193f8 2026-09-02)`)
for both the node and MeTTaIL. MeTTaIL uses the cranelift code generator, so add
the `rustc-codegen-cranelift-preview` component to that toolchain. On Linux,
MeTTaIL links with `mold`.

The node branch is on the cost-accounted Rholang base. A later step of the
campaign moves F1R3Lang onto `ca-canary`.

## Dependencies

Clone only the node repository and check out the tag. Cargo fetches MeTTaIL at
`e3c492dcd` and the parser at `02cef80d` by git revision, and the node's
`Cargo.lock` pins every dependency. The node's `.cargo/config.toml` makes cargo
fetch with the git command-line client, so cargo uses your git configuration:
your credential helper for the HTTPS URLs, or your SSH keys if a
`url.<base>.insteadOf` rule maps `https://github.com/` to `git@github.com:`.

The MeTTaIL crates also use five node crates (`models`, `rholang`,
`rho-pure-eval`, `rspace_plus_plus`, `crypto`), which they name at the node
commit `302e75a74`. The `[patch]` section of the node's `Cargo.toml` makes them
use the crates of the node checkout, so the build has one copy of each crate.

To change MeTTaIL and the node together, use one of these methods:

- Clone MeTTaIL at the same tag and add the section below to the node's
  `Cargo.toml`. It maps the five MeTTaIL crates that `node/Cargo.toml` names to
  your MeTTaIL checkout. Their own MeTTaIL dependencies then come from the same
  checkout by path. The paths assume a MeTTaIL checkout named `mettail-rust`
  beside the node checkout:

  ```toml
  [patch."https://github.com/F1R3FLY-io/mettail-rust"]
  rholang-runtime = { path = "../mettail-rust/rholang-runtime" }
  mettail-elab = { path = "../mettail-rust/mettail-elab" }
  dovetail-runtime = { path = "../mettail-rust/dovetail-runtime" }
  mettail-grammar-core = { path = "../mettail-rust/grammar-core" }
  rholang-codegen = { path = "../mettail-rust/rholang-codegen" }
  ```

  The section changes the source of the 16 MeTTaIL entries of `Cargo.lock`, so
  run the first build after the change without `--locked`.

- Or use the campaign branches, `feature/f1r3lang-mettail-only` and
  `feature/rholang-mettail-modules`, with the parser fork. They keep relative
  paths, they change as the campaign continues, and they need this layout:

  ```text
  <workspace>/
  ├── f1r3node-rust-f1r3lang/                 node
  └── mettail-module-dev/
      ├── mettail-rust/                       MeTTaIL
      └── rholang-rs-mettail/                 Rholang parser fork
  ```

MeTTaIL does not track its `Cargo.lock`. A build with MeTTaIL as the root
workspace, such as the MeTTaIL tests below, resolves the crates.io versions
afresh. The node's `Cargo.lock` covers the node build.

## Build the node

Run these commands in the node checkout:

```sh
export CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0
cargo +nightly-2026-09-03 build --locked -p node --features mettail-frontend
```

The three `CARGO_` settings are optional. They make the build smaller and let
it share its output with the test commands below.

## Run a standalone node

The node requires the host policy at startup. These values are a local-test
policy, not production values:

```sh
export F1R3LANG_EVAL_PHLO=100000000
export F1R3LANG_MAX_SOURCE_BYTES=1048576
export F1R3LANG_MAX_IMPORT_ENTRIES=1024
export F1R3LANG_MAX_IMPORT_NODES=1000000
export F1R3LANG_MAX_IMPORT_BYTES=16777216
```

Start the node with its own data folder and ports:

```sh
target/debug/node run --standalone --no-upnp --host 127.0.0.1 \
  --allow-private-addresses --data-dir <data-folder> \
  -p 42400 --discovery-port 42404 -e 42401 -i 42402 \
  --api-port-http 42403 -a 42405
```

A node with the host `127.0.0.1` refuses to start without
`--allow-private-addresses`.

## Evaluate a program

Send a Rholang file to the node:

```sh
target/debug/node --grpc-host=127.0.0.1 --grpc-port=42402 \
  --grpc-max-recv-message-size=33554432 eval --timeout 10m --language rho <file.rho>
```

The examples are in the MeTTaIL repository, in `rholang-runtime/tests/fixtures/`.
After a build, cargo's copy of MeTTaIL holds them in
`~/.cargo/git/checkouts/mettail-rust-*/e3c492d/rholang-runtime/tests/fixtures/`
(cargo uses `~/.cargo` unless `CARGO_HOME` names another folder):

| File | Content |
| --- | --- |
| `regex_gslt.rho` | The Regex language as an inline MeTTaIL module |
| `regex_gslt_with_actions.rho` | The Regex language with semantic actions |
| `regex_extension.rho` | A Regex extension module |
| `regex_gslt_application.rho` | The complete Regex application, with lookahead and the Registry |
| `rewrite_graph_slice.rho` | Named rewrite graphs and the graph step |
| `scope_bridge_slice.rho` | Rewrite rules under binders |

At the snapshot, a standalone node with the policy above evaluated each example
without an error: the client exited with 0, and the client output and the node
log contained no error. The table shows the run of a node built from the git
revisions of the tag.

| File | Time |
| --- | --- |
| `regex_gslt.rho` | 10 s |
| `regex_gslt_with_actions.rho` | 8 s |
| `regex_extension.rho` | 1 s |
| `rewrite_graph_slice.rho` | 2 s |
| `scope_bridge_slice.rho` | 4 s |
| `regex_gslt_application.rho` | 127 s |

The application publishes its labelled results, for example `regex.match` and
`regex.replace-first`. After a restart on the same data folder,
`rewrite_graph_slice.rho` evaluated again without an error. The `eval` output
shows the storage contents, so it grows while the node keeps its state.

## Features that work

- **Inline languages.** A Rholang program declares a MeTTaIL language and
  installs it with `rho:mettail:install`. Module text and Registry modules also
  install.
- **Foreign-language terms (FLTs).** Terms of an installed language occur in
  Rholang. The semantic endpoints `rho:mettail:flt:reduce`, `observe`, `step`,
  `construct`, `pattern`, `project` and `display` operate on them.
- **Lookahead.** Bounded traces with every trace, PathMap replies with success
  and failure names, and continuation of a returned state. FLTs in PathMap keys,
  values and zipper cursors are admitted by occurrence class. Several FLTs can
  run in one subject, each under its own language handle, with version 4 grants.
  A latent FLT activates when its body runs.
- **Rewrite syntax (a subset).** Named rewrite graphs select the rules of family
  premises. Typed equations and graph sorts work through the DDL, module text and
  the macros. The graph step endpoint returns each step of a graph. Rewrite rules
  can open and close single-binder scopes.
- **Registry.** Node startup pins exact Registry modules
  (`F1R3LANG_REGISTRY_PINS`), and programs install them by URI, including modules
  with projection exports.
- **Projections.** Scalar (V1) and compound (V2) host profiles project between
  installed languages and Rholang values.

The details are in these documents:

- `docs/node/f1r3lang-evaluation.md` (node composition, host policy, Registry pins)
- `../mettail-module-dev/mettail-rust/docs/architecture/installed-flt-judgments.md` (FLT endpoints)
- `../mettail-module-dev/mettail-rust/docs/design/plans/installed-gslt-lookahead-integration.md` (lookahead)
- `../mettail-module-dev/mettail-rust/docs/design/exploring/lookahead-traces-as-a-pathmap.md` (lookahead replies)
- `../mettail-module-dev/mettail-rust/grammar-core/docs/rewrite-families.md` (rewrite syntax)
- `../mettail-module-dev/mettail-rust/grammar-core/docs/scope-bridge.md` (rules under binders)
- `../mettail-module-dev/mettail-rust/demos/mettail-registry-modules/RUN-SHEET.md` (Registry modules)

## Known limits

These items do not work at this snapshot. The campaign plans most of them.

- **Rewrite syntax.** Derivation values, evidence equations, constructors with
  rewrite-typed fields (such as `MakeXForm`) and multi-argument application in
  installed rules are not implemented. Scopes with several binders, guest
  selectors under an opened scope and the judgment route refuse. Theory
  validation refuses a left side that uses its own binder inside `(eval q x)`.
- **Theory sorts.** A theory gets theory sorts from a projection, an `oslf`
  section or a named rewrite block. A theory with only plain equations and
  rewrites has none, so lookahead cannot select its categories.
- **Lookahead.** Typed holes, running fills and the hole syntax are not
  implemented. The node cannot read back a reply that holds a delivered trace
  set or a zipper over one (a decode error of the base storage code). The
  host-only explorer does not yet check a root that a trampoline builds into a
  datum without a grant. Continuation of multi-slot states that hold such
  constructed data is not tested yet.
- **Registry.** A module that imports a Registry module with projection
  exports refuses.
- **Host profiles.** MeTTaIL defines complete host profiles (version 3) and
  inert withheld subterms, and it installs, authorizes and revokes complete
  bindings. Programs at the node cannot use them yet: sealed host handles for
  them are not published, and the installed FLT route refuses the new value
  forms.
- **Node.** The F1R3Lang node is a standalone evaluator. Signed deploys, replay
  and peer source refuse.
- **Tests that need the campaign layout.** At this tag the node's public-route
  tests need a MeTTaIL checkout at `mettail-module-dev/mettail-rust` beside the
  node checkout, as [Run the tests](#run-the-tests) describes. The `rholang`
  test `resolved_composition_preserves_core_independence` checks the
  relative-path bridge of the campaign branches, so it fails at this tag.
- **Known test failure.** In MeTTaIL,
  `host_profile::tests::compiled_compound_provider_binds_exact_typed_inverse_roster`
  (crate `rholang-runtime`) fails. The test calls the version 1
  `authorize_host_profile` on a compound version 2 handle, which refuses with
  `WrongProfileVersion`.

## Run the tests

MeTTaIL, in a MeTTaIL checkout (`cargo nextest` is required). The campaign gates ran
these commands in the sibling layout of the campaign branches:

```sh
export CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0
PKGS="-p mettail-grammar-core -p prattail -p mettail-elab -p rholang-codegen -p rholang-runtime -p macros -p ast"
KEY="--no-default-features --features rholang-runtime/rholang-runtime"
cargo nextest run --profile ci --no-fail-fast $PKGS $KEY --lib
cargo nextest run --profile ci --no-fail-fast $PKGS $KEY \
  --test cross_category_prefix_frame --test owned_engine_parity \
  --test collection_category_observations --test authored_declaration_observations \
  --test inline_ddl_demo --test rewrite_graph_slice --test scope_bridge_slice
cargo nextest run --profile ci --no-fail-fast -p dovetail-runtime --lib \
  --test rewrite_families --test positional_native_view --test lookahead_kernel_diff
```

The node's public-route tests, in the node checkout. These tests read the
MeTTaIL example files at compile time from `mettail-module-dev/mettail-rust` in
the folder that holds the node checkout, so clone MeTTaIL at the tag there
first:

```sh
cargo +nightly-2026-09-03 test --locked -p node --no-default-features --features mettail-frontend \
  --lib rust::api::repl_grpc_service::prepared_route_tests -- --test-threads=1
```

Results at this snapshot: the MeTTaIL library census passed 7288 of 7289 tests
(the known failure above), the integration targets 106 of 106 and
`dovetail-runtime` 251 of 251. The node's public-route tests passed 34 of 34.
