> **Record of the F1R3Lang M1 takeover of 2026-12-09** (pgmcp epic 5996, milestone 7397).
> Author: documentation lane (a briefed subagent of the takeover session). The text is the report of that subagent.
> `[WORKSPACE_ROOT]` is the directory that holds the campaign checkouts.
> **Status:** Report received on 2026-12-09. The changes are in the working tree of the MeTTaIL checkout and are not committed. Leaf 9866 keeps one live alarm that waits for the new base.

REPORT, doc lane: leaves 9866 and 9089 (epic 5996, milestone 7397). Nothing committed, no status changed, no Rust source or fixture edited, node checkout read only. pgmcp was available (health 200); line numbers were confirmed on disk.
R = [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust ; S = [SCRATCHPAD]/doc-lane-a (all evidence)

LEAF 9866 (progress note 32558)
Cause: six composed boundary scripts hold the pins: R/scripts/verify-{fresh-descriptor-boundary,source-scope-boundary,initial-graph-correspondence,worklist-construction-correspondence,initial-target-correspondence,worklist-storage-correspondence}.mjs. They were last true at their reviewed commit af981221 (child of baseline 73079ebc). They compared the working tree with their baselines, and no later commit updated them. ae3c6da4 first changed a pinned section; 19983e68 changed the PNew arm (expected 20f9d32b, actual 8ff64e5f, which dates from 33012216) and removed the Kont::New marker; 15bb97d9, b2d445ae, 3175d26e, 1a9b78f5 changed more. All 11 sha256 pins hold at af981221; 9 of 11 fail in the working tree.
Change (option (a)): each script reads the "after" source with `git show af981221:<path>`. verify-fresh-descriptor-boundary.mjs exports `reviewed` and `reviewedSource`; the other five import them. No pin changed, no assertion or control removed. 6 files, +36 -31.
Results (`node scripts/<name>.mjs`): before, all six exit 1 on the PNew digest. After (run twice): five exit 0; verify-initial-graph-correspondence.mjs exit 1 at line 135.
Controls: in-script mutation controls still pass (5+6+3+2+1; the 13 of the graph script run before its node loop). `node S/negative-controls.mjs R`: exit 0, 15 of 15 rejected (one changed token in each of 9 pinned sections; driver source at ae3c6da4, 19983e68, HEAD and working tree; a renamed producer outside the pins).
STOPPED, needs option (b) or a ruling: the remaining failure is a true alarm, not a stale pin. 2 of 12 node helper sections differ from node commit 6781d1d6: `Par::append` (models/src/rust/utils.rs, +10 lines) and `vector_par` (models/src/rust/rholang/implicits.rs, +2 lines), from node commit d367bc11a (cost accounting). All 12 match at node revision 08aa2ec3 (recorded at af981221); 10 of 12 at 4f1167bf (recorded now). I wrote no new pin and left the check live. Choices: (1) review the two node sections, then pin them; (2) read the helpers at the node revision of the reviewed commit (passes, but the live alarm is lost).
Open: the six scripts are evidence for the af981221 increment only (24 later commits on rholang-runtime/src/rholang_ast.rs have no boundary script). R/docs/architecture/rholang-neutral-construction-contract.md (lines 668-675, 805-807, 1015-1018) does not yet say that the checks are anchored (outside my allowed files). Nothing invokes the scripts except that document.

LEAF 9089 (progress note 32559)
Document changed: [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/docs/architecture/installed-flt-judgments.md (+335 -0): new section "Effective limits and their refusals" before "Regex application handoff", plus one pointer sentence in "Resource accounting". 84 file:line citations at commit d233f818, checked by `node S/check-section.mjs` (exit 0).
Field | default (R/grammar-core/src/language_core.rs:859-867) | Regex application (regex_gslt_application.rho:486-489) | bounds | refusal
  max_rule_variables | 65536    | default | install-time bound only                   | install error
  max_term_nodes     | 1000000  | 16384   | install bound; term_nodes                 | install error; [3,5]
  max_premise_nodes  | 1000000  | default | install-time bound only                   | install error
  max_proof_nodes    | 1000000  | 16384   | proof_nodes                               | [3,10]
  max_frontier       | 100000   | 256     | outputs, frontier, proofs                 | [3,6], [3,9], [3,10]
  max_steps          | 10000000 | default | install bound; work, normalization_steps  | install error; [3,0] or [4,7]; [3,11]
  max_grade_bits     | 4096     | 128     | nothing (only the value 0 is refused)     | none
  max_output_nodes   | 1000000  | default | output_nodes                              | [3,6]
  max_output_bytes   | 16777216 | default | term_bytes, output_bytes                  | [3,5], [3,6]
  boundary_payload_bytes | 16777216 (R/rholang-runtime/src/semantic_service.rs:65) | host and request only | [4,8]
Combination: an authored value replaces the default at install, with no minimum (R/mettail-elab/src/schema.rs:2513-2552). Per request, effective = min(installed, host, request) (semantic_service.rs:88-98). Host and request default to the projection of the defaults, so an authored value above its default changes nothing at run time.
Refusals: install reply {"error": {"code": "InvalidSurfaceDdl" or "InvalidCanonicalLanguage", "message": at most 512 characters}}. Request reply [version, 2, [domain, code], usage]: no partial result; usage carries the effective limits.
Regex application, effective words (node host policy is the default; request limits are `[]`): [10000000, 10000000, 256, 256, 256, 16384, 16384, 16777216, 1000000, 16777216, 16777216]. Derived by reading; no test pins it.
Authored limit equal to its default (one): [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/rholang-runtime/tests/fixtures/regex_extension.rho:169 `"max_steps":10000000,`. Proposed removal: delete that whole line (not done). By reading: lowered limits and fingerprints stay the same; the canonical value loses one key; the file digest 466ac1bb changes and is pinned in R/docs/design/audits/task-8997-lookahead-request-abi-evidence.json:936 and R/formal/rocq/prattail_wpda_runtime/evidence/20261203-payload-request-batch-r1/rust-r1-inputs.json:55.
No other default-equal limit: regex_gslt.rho:473-476, regex_gslt_with_actions.rho:494-497, regex_gslt_application.rho:486-489 author four tight values and no max_steps. The node test loads these fixtures by include_str!; the node has none of its own.
Open points:
 1. max_grade_bits is never compared with a grade. The authored 128 only changes the stored record and the fingerprint, so it is not a default-equal removal.
 2. merge_theory_limits (R/mettail-elab/src/schema.rs:1177-1223) writes five of nine fields on an `extends` merge; the other four fall back to defaults. The Regex values are not affected.
 3. A caller gets no reply (interpreter error) when host-and-request limits are below the prepaid reply reservation, or the effective work is below the work already used (R/rholang-runtime/src/semantic_wire/completion.rs:289-308).
 4. R/docs/design/plans/module-ddl-full-surface-syntax.md:78 and :244 still show `max_steps = 10000000` in examples (a second document, not edited).
 5. Line numbers in the new section are those of commit d233f818. language_install.rs has another lane's uncommitted edits, so its lines on disk differ.
 6. The diagram is a text diagram inside the document; a PlantUML figure would need a second file. The Markdown was not rendered on GitHub.
 7. No cargo, rustc or Rocq run: every statement comes from reading the code, and the two linked Rocq models were read, not compiled. The size of the tight values (16384, 16384, 256) was not measured.
