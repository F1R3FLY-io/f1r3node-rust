> **Record of the F1R3Lang M1 takeover of 2026-12-09** (pgmcp epic 5996, milestone 7397).
> Author: the MS1c draft lane (a briefed subagent of the takeover session that wrote drafts out of tree). The text is the report of that subagent.
> `[WORKSPACE_ROOT]` is the directory that holds the campaign checkouts.
> **Status:** Report received on 2026-12-09. Draft only: nothing is compiled or applied. The main thread applies it after the G1 gate.

## MS1 batch 1c (task 11803): all four drafts are done and both patches pass `git apply --check`; nothing has been compiled or tested

I continued the predecessor's draft (it stopped on a usage limit). The repository is untouched: the `.orig` copies are still `cmp`-equal to the checkout. The only things run were `rustfmt` on stdin and `git apply --check --verbose`.

**Files**
- `[SCRATCHPAD]/ms1c/graph_selection.rs`: the new submodule. It goes to `R/dovetail-runtime/src/semantic_transition_kernel/graph_selection.rs` and is rustfmt-clean.
- `[SCRATCHPAD]/ms1c/kernel.patch`: the diff of `dovetail-runtime/src/semantic_transition_kernel.rs`.
- `[SCRATCHPAD]/ms1c/rewrite_families_property.patch`: adds one proptest to `dovetail-runtime/tests/rewrite_families.rs`; rustfmt leaves it unchanged.
- `[SCRATCHPAD]/ms1c/NOTES.md` (150 lines): the verdict, a table of every item used with file:line and visibility, every affected site with its edit, the existing tests for requirement 2, the commands, and the risks.

**Mechanism**
- The matcher field `unnamed_rewrite_programs: Option<Vec<bool>>` becomes `graph_selection: Option<GraphSelection>`, built once in `SemanticTransitionMatcher::restore` from `image.rewrite_registrations`. `GraphSelection` holds:
  - `membership`: the graph that holds each rule program (`None` means unnamed);
  - `family_premises`: one entry per named family, `(rule, premise) → graph`, sorted for binary search.
- `RewriteRelation` gains `membership` and `graph`; `includes` keeps a program when its label equals `graph`.
  - The unnamed relation is `graph: None`, which selects exactly what the old mask did.
  - RewriteStep, Normalize and `match_rewrite_relation_accounted` pass `None` and are otherwise unchanged.
- At the Transition premise (`K:4437-4452`), the call becomes `match_premise_relation_accounted(frame_rule, premise, ..)`.
  - A named family runs the members of its graph.
  - A legacy family, an authored `S ~> T`, or an image with no graph runs the unnamed set.
  - The `Reduce` check, the accounting and the receipts are unchanged, so requirement 3 holds as today.
- Restore fails closed with the existing `TheoryPatternRestoreError::GraphMembership`; there is no new variant or public API. For requirement 4 it refuses:
  - a wrong `premise_index`;
  - `premise_roots[premise_index] != premise`;
  - an arena premise that is not exactly `Transition{source,target}`.
- It also refuses, beyond requirement 4:
  - unsorted programs, a wrong origin, or a program missing from its graph's roster;
  - rosters and registrations that do not match one to one;
  - a named graph that is not a rewrite graph on the source's sort;
  - duplicate keys, registrations with no graph sort, and graph sort ids that are not their positions.

**Hypothesis verdict: it holds for `premise`, which is an arena id. No conversion is needed.**
- `premise_index` is a different number: the premise's position among the rule's top-level premises. It differs from the arena id after a nested `ForAll`. The kernel therefore keys on `premise.0` and only checks `premise_roots[premise_index] == premise`.
- Evidence:
  - the core allocates ids in post-order (`theory_compile.rs:1986-2009`) and sets the family fields at `750-777`;
  - the core validator checks them (`rewrite_registration.rs:166-211`);
  - the image copies them unchanged (`theory_image.rs:796-822`) and keeps the core arena index for index (`2696-2741`);
  - the kernel indexes premises by arena id (`K:11175-11190`, `K:4275-4276`).

**Which interface authors named graphs:** the canonical `language/3` value (`value_to_language_core`) with `rewrite_graphs`, a per-rule `graph` key, and a family declared `f: G`.
- The parent rule `Under` runs through an `oslf` action, because a rule in a graph is not on the unnamed roster.
- `language/3` cannot declare a legacy family next to a graph on the same endpoint, so part (b) clears `plan.graph` on the compiled image's families instead.
- The oracle comes from the declaration alone (graph owners, field kinds, premise order).
- By reading, I checked every helper signature and kernel type the test uses. Neither `restore` nor action execution re-validates the image, so the cleared image runs and each forgery reaches the graph checks first.

**Risks, most risky first (NOTES.md section 8)**
1. The property's authoring path has never run: a named family with no arguments used under `s`/`t`, authored premises in a parent that is in a graph, and an action naming such a rule. If lowering fails, the `expect` message says so; the fallback is an `[N -> G]` family.
2. The premise-id oracle assumes authored premises come first, then families in field order, with no nesting (`rewrite_family.rs:785-801`).
3. The stricter restore would reject any hand-built image that has graph members but no registrations. I found none: the canonical route emits registrations (`registration_storage.rs:7-19`) and the hand-built fixtures call `register_fixture_graphs`.
4. Compile details in `graph_selection.rs`: the `use super::*` import of private kernel items, `&*selection.membership`, and the `NormalizedFamily` pattern inside `matches!`. Clippy has not been run on any new code.

**Commands for the main thread, after the baseline gate**
```
R=[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust; D=[SCRATCHPAD]/ms1c
cp $D/graph_selection.rs $R/dovetail-runtime/src/semantic_transition_kernel/graph_selection.rs
git -C $R apply $D/kernel.patch && git -C $R apply $D/rewrite_families_property.patch
cd $R && cargo build -p dovetail-runtime
cargo test -p dovetail-runtime --test rewrite_families
cargo test -p dovetail-runtime --lib   # the graph_carrier tests and the projected-image test
cargo test -p dovetail-runtime --test positional_native_view --test lookahead_kernel_diff
cargo fmt -p dovetail-runtime -- --check && cargo clippy -p dovetail-runtime --all-targets
```

Progress note 32571 is on `mettail-m1-rewrite-graph-membership-image` (12367), agent `claude-m1-ms1-draft`; no status was changed. pgmcp was available. I confirmed line numbers on disk with `rg`/`sed`, because the index lags (some files were last indexed 2026-11-17).
