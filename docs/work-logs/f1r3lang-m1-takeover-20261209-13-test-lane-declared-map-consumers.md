> **Record of the F1R3Lang M1 takeover of 2026-12-09** (pgmcp epic 5996, milestone 7397).
> A test-lane agent of the takeover session wrote this report.
> `[WORKSPACE_ROOT]` is the directory that holds the campaign checkouts.
> **Status:** Input of gate G1 (repair c, part 2). The five files are in the MeTTaIL working tree. The first compile and run happen at the gate build.

All five files are written. Nothing was compiled or run, and `declared_map_categories.rs` is untouched. Progress note 32554 is recorded on the work item.

**Files**
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/macros/tests/support/declared_map_consumers.rs (new)
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/macros/tests/fixtures/declared_map_checked_operations.rs (new)
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/macros/src/gen/term_ops/mod.rs (one blank line plus the three-line wiring after line 39)
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/scripts/verify-declared-map-consumers.sh (new; `bash -n` and shellcheck clean; not run)
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/formal/rocq/rho_bridge/property-maps/GeneratedMapOperationCategories.json (`json.tool` valid; only `implemented_property_checks` differs)
- The JSON is untracked; its pre-edit copy is [SCRATCHPAD]/backup/GeneratedMapOperationCategories.before-test-lane.json.

**Generators called** (each nameable from `crate::gen::term_ops::declared_map_consumers`)
- `generate_ast_enums`: [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/macros/src/gen/types/enums.rs:46, `pub fn`
- `generate_iterative_clone`: [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/macros/src/gen/term_ops/iterative_clone.rs:209, `pub fn`
- `generate_iterative_cmp`: [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/macros/src/gen/term_ops/iterative_cmp.rs:1186, `pub fn` (also supplies `variant_index_*`)
- `generate_checked_iterative_cmp`: [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/macros/src/gen/term_ops/iterative_cmp.rs:1206, `pub fn`
- `generate_iterative_hash`: [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/macros/src/gen/term_ops/iterative_hash.rs:287, `pub fn`
- `indexed_scope_checked_fixture`: [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/macros/src/gen/term_ops/iterative_hash.rs:1958, `#[cfg(test)] pub(super) fn`
- `generate_debug`: [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/macros/src/gen/syntax/debug.rs:45, `pub fn`
- `generate_var_label`: [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/macros/src/gen/mod.rs:3120, `pub fn` (for the emitted `fn map_variable(OrdVar) -> Map`)

Checked hash: no general generator is reachable. `indexed_scope_checked_fixture` is the only entry a sibling module can name. Its body is language-generic: it composes the private `HashEmissionNames::checked` (:92), `generate_hash_task_enum` (:325), `generate_hash_engine` (:467) and `generate_hash_impls` (:1585).

**Properties** (64 cases; `entries` 0..4, `depth` 0..2, as in the original)
- `declared_map_checked_comparison_and_hash_preserve_refusal`: `Map::MapLit` and `Boxed::Authored`, each against the changed copy.
- `declared_map_free_and_closed_variables_checked_comparison_and_hash_preserve_refusal`: the Close and Open operands, each against `authored`.
- `homogeneous_declared_map_checked_comparison_and_hash_preserve_refusal`: `Boxed::Homogeneous` against itself.

Each asserts both `CHECKED_*_PROFILE_AVAILABLE` flags, then checks `try_eq_iterative` against `==`, `try_cmp_iterative` against `cmp`, and `try_hash_iterative` against `Hash` through `CheckedFxHasher`, each under the refusal-prefix oracle.

**Close and Open: included.** The emitted code has `Map::MVar` and the derived `BoundTerm::close_term`, so the closed term is built as the current integration fixture builds it. No generator emits `IterativeBinding` impls for generated categories. The `BindingOperation` copy oracle stays in `declared_map_categories.rs`.

**Differences from `indexed_scope_consumers.rs`**
- No `options { ... }` block. The parser accepts it, but no generator called here reads it.
- `syntax_pattern` is cleared as the existing module does. The Map declaration does not need this: every rule has at most one field, so the layout is the same either way.
- The wiring has a blank line before it, because `reorder_modules = true` would otherwise sort it above `indexed_scope_consumers`.
- The scratch `Cargo.toml` lists only `mettail-runtime`, `moniker` and `proptest`, in the same style with the same profile lines. The emitted file names no other crate, so the Python list's prattail, grammar-core, dovetail, rigail, indexmap and `dovetail-codegen` feature are left out.
- New code uses `.expect(...)` and `match` on booleans.

**JSON**
- `home` is added to all four entries; entry 3 keeps iteration and copy; a new entry 4 names the emit test, the script, the behavior file and the three properties.
- Decision for you: I replaced the oracle "IterativeBinding::{close_iterative,open_iterative} on exact K/V factors" with "moniker::BoundTerm::close_term on exact K/V factors", because the fixture now calls `close_term`. Revert that one line if you want it left alone.
- `conclusion_mapping` and `properties` still name only the integration property; I left them as instructed.

**A first compile must check**
1. Emit test: `syn::parse_str::<LanguageDef>` accepts the declaration (this path bypasses `language!`'s composition, validation and auto-injection), no generator panics, and `syn::parse2::<syn::File>` accepts the stream.
2. Emitted code for Key ≠ Value: the derived `BoundTerm` (it needs the generated Clone, Eq and Hash), the `Boxed::Optional` arms in checked cmp and checked hash, `checked_cmp_resume_collection_PAIR_3_key_5_value`, `checked_hash_schedule_map_PAIR_3_key_5_value` and `checked_hash_schedule_map_key`.
3. Behavior file: closure signatures inferred through `&mut dyn FnMut`, `key.close_term(state, &binders)` with `Vec<Binder<String>>`, `prop_assert_ne!` on `&Boxed`, and no duplicate import (the prelude is the only importer).
4. Scratch crate: `--offline` resolution from the copied `Cargo.lock` with three direct dependencies, the cranelift profile, and both profile flags true (no `RUSTC_WRAPPER`, the pinned rustc commit).
5. Run time: the moved oracles have never executed, because the original did not compile. Every operand pair must be admitted (no `UnsupportedConstructor`), and every refusal must return `Admission(Reservation(stop))` with the exact charge prefix.
6. rustfmt was not run; both new Rust files are hand-formatted to `rustfmt.toml` (max width 100).

**Left out**
- No oracle for `Boxed::Optional`; the rule itself is kept. The original only had its copy refusal, which stays in the integration fixture.
- No extra equal-copy pair for heterogeneous maps. I moved the original five operand pairs only; the changed copy equals the source when the source already maps `K0` to `V1`.
- `OrdVar` against `OrdVar` comparison is not reached by these pairs, as in the original; only the `OrdVar` checked hash is.

Checks I did run: a tree-sitter syntax parse of both Rust files with semgrep (no compilation, metrics off), and a whitespace-insensitive comparison showing that the `types` and `terms` text equals the integration fixture's. pgmcp was up; I read modified and untracked files from disk because the index lags for them.
