> **Record of the F1R3Lang M1 takeover of 2026-12-09** (pgmcp epic 5996, milestone 7397).
> Author: the MS1b draft lane (a briefed subagent of the takeover session that wrote drafts out of tree). The text is the report of that subagent.
> `[WORKSPACE_ROOT]` is the directory that holds the campaign checkouts.
> **Status:** Report received on 2026-12-09. Draft only: nothing is compiled or applied. The main thread applies it after the G1 commits, together with the kernel draft of report 17.

I picked up the predecessor's ms1b draft (agent `claude-m1-ms1-draft`) and finished it. All five deliverables are now in place. Nothing was built or run: no cargo or rustc, no git command that changes state, and nothing written outside the scratch directory.

**Inventory decisions:**
- **The seven source patches:** done and correct. Every `.orig` is still byte-equal to the checkout, so none needed remaking.
- **`elab_named_graph_test.patch`:** done, with two fixes. I removed a person's name from a doc comment and wrote `*rewrites == [0, 1, 2]` instead of `&vec![..]`.
- **`rewrite_graph_slice.rho`:** done.
- **`rewrite_graph_slice.rs`:** done, with one fix: the `assert_reply` helpers no longer shadow each other.
- **`NOTES.md`:** was missing; now written (144 lines).

**Stage table** (paths are under `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust`):

| Stage | Where | Status |
|---|---|---|
| (a) DDL emission | `rholang-runtime/src/ddl_ast.rs:1125-1127`, `:1184-1189`, `:1244-1264` (tag `rewrites-named` at `:1255`) | exists |
| (b) wire decoder | `mettail-elab/src/wire.rs:387-416` (refuses the tag at `:413`) | drafted |
| (c) AST and interpretation | `mettail-elab/src/ast.rs:188-201`, `:412-422`; `interp.rs:619`; `parse.rs:1000` | drafted |
| (d) presentation | `mettail-elab/src/pres.rs:72-91`, plus join, meet, diff and render | drafted |
| (e) canonical value | `mettail-elab/src/canonical.rs:555-688` (only `language/2` today) | drafted |
| (f) schema | `mettail-elab/src/schema.rs:337-342`, `:368`, `:380-389`, `:2645-2661`, `:3845-3852`, `:4896-4921` | exists |
| (g) lowering | `theory_compile.rs:351-408`, `:433-461`; `theory_compile/source_registration.rs:23-148`; `schema/rule_context.rs` | exists |

The action form `["rewrite","Fst"]` with `one_step` needs no new public operation: `schema.rs:1941-1990` and `:2065-2078`, and `dovetail-runtime/src/theory_image_compiler.rs:2173-2181`.

**Files** (all in `[SCRATCHPAD]/ms1b/`):
- `ast.rs.patch`, `wire.rs.patch`, `parse.rs.patch`, `interp.rs.patch`, `pres.rs.patch`, `canonical.rs.patch` (for `mettail-elab/src`)
- `rewrite_context.rs.patch` (for `mettail-elab/tests`)
- `elab_named_graph_test.patch`: adds `wire::tests::named_rewrite_block_wire_elaborates_to_one_language_3_graph_and_its_registrations`
- `rewrite_graph_slice.rho` and `rewrite_graph_slice.rs`: they go in `rholang-runtime/tests/fixtures/` and `rholang-runtime/tests/`
- `NOTES.md`

**Checks:**
- `git -C R apply --check --verbose` passes for all eight patches.
- Applying them in order to scratch copies reproduces the `.new` files byte for byte.
- rustfmt with the repository's `rustfmt.toml` leaves every draft unchanged.
- `languages/src/rholang.rs` is untouched, and no golden file, pinned digest or contract JSON is affected.
- The node repository has no consumer of `mettail-elab`.
- The integration test needs only default features.

**Commands** (R = the checkout above, S = the scratch directory):
```sh
for p in ast wire parse interp pres canonical rewrite_context; do git -C $R apply $S/$p.rs.patch; done
git -C $R apply $S/elab_named_graph_test.patch   # its own call, after wire.rs.patch
cp $S/rewrite_graph_slice.rho $R/rholang-runtime/tests/fixtures/; cp $S/rewrite_graph_slice.rs $R/rholang-runtime/tests/
cargo test -p mettail-elab --lib named_rewrite_block_wire_elaborates_to_one_language_3_graph_and_its_registrations
cargo test -p mettail-elab --lib -- canonical::tests schema::graph_membership_tests wire::tests
cargo test -p mettail-elab --test corpus --test rewrite_context
cargo test -p rholang-runtime --lib -- ddl_ast::context_tests language_install::tests::regex_gslt
cargo test -p rholang-runtime --test rewrite_graph_slice --test inline_ddl_demo
```

**Risky points, most risky first** (only a build or a run can settle them):
1. `family_action_fst_lifts_each_step_of_graph_r_once` will fail until batch 1c routes graph-family premises to the graph relation `R`. The other two integration tests do not depend on 1c.
2. No installed fixture has a graph yet. This is the first install of a language with a `RewriteGraph` sort and derivation constructors (`First`, `Second`, `Fst`, `Snd`, codomain `R`) through the installed adapter and source publication.
3. The refuted call is asserted as the reply `[1, 1, [3, 2], usage]`, a premise refutation (`semantic_transition_kernel.rs:5247-5255`), not a proven empty list.
4. The test assumes program ids follow authored rewrite order and action ids follow declaration order. It also assumes the family premise has index 0, with no nested premise receipts.
5. Results must equal the output of `reflect_ground_term_par` exactly (`^gnd` marker, `locally_free`). The owner-label prefix and reply codes are copied into the test, because the originals are crate-private.
6. Guest lexing of `0` and `z` next to the `Grade = BigInt` carrier.
7. `Fst` is a member of the graph it consumes. There is a compile precedent in the `rewrite_family` tests.
8. A language whose only `language/3` content is the graph is promoted to `language/3` and gets the `Oslf` profile (`schema.rs:1853-1854`).
9. Outside the slice: a registry `Data` fragment that carries `graph` is refused by the legacy decoder (`canonical.rs:1157`).

**Progress note:** I could not find a public id for leaf 12347: `work_item_get("12347")` fails and the design documents give only the number. The note therefore went to `rholang14-f1r3lang-working-revision` (progress id 32582), with agent `claude-m1-ms1-draft` and no status change.
