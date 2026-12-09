> **Record of the F1R3Lang M1 takeover of 2026-12-09** (pgmcp epic 5996, milestone 7397).
> Author: a briefed read-only subagent of the takeover session. The text is the report of that subagent.
> `[WORKSPACE_ROOT]` is the directory that holds the campaign checkouts.
> **Status:** Reports received on 2026-12-09. Applied by a checked script: the Moniker move and three more load-path defects. The four capped Rocq targets build, `rocqchk` passes, and 126 of 126 statements are closed under the global context.

## Report part 1 of 2

R = [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust. Paths below are under R/formal/rocq unless stated. [V] = verified, [I] = inferred.

**Recommendation: option (a). Move `MonikerLeafOperations.v` into prattail, as `PrattailWpdaRuntime.MonikerLeafOperations`.**

**Findings**
- [V] The ledger note is right: `MonikerLeafOperations.v` imports only `Stdlib List Arith Lia` (lines 16-17), and `coqdep` finds no other dependency.
- [V] `coqdep` reports module-not-found for `IntegratedRewrite` at `OwnedSynthesizedActions.v:2`. The full closure is MonikerLeafOperations ← OwnedSynthesizedActions ← OwnedReductionSourceProjection ← AccountedRuntimeSourceView.
- [V] Who imports MonikerLeafOperations:
  - `FltSelectorBinding.v:14` (`From RhoBridge`, registered)
  - `BinderPatternCopy.v:27` (partial name `MonikerLeafOperations.KnownRosterLeaves`)
  - `OwnedSynthesizedActions.v:2`
  - `OwnedGuestPredicateSource.v:2` (in prattail, not registered)
  - rewrite_extension `InstalledStoredFieldTransport.v` and `TypedRewriteContext.v` (staged build only)
- [V] The three theories are imported only by each other and by evidence drivers.
- [V] The staged copy was byte-identical to the rho_bridge file (`check.py:28` asserts this; sha `cfccd0c3…`).
- [V] `rewrite_extension/sources.json` pins the rho_bridge path twice (lines 209-215 as IntegratedRewrite, 984-991 as RhoBridge) and pins FltSelectorBinding's sha (line 995). `verify.py:60` asserts these digests, but `formal/Makefile` never runs `verify.py`.
- [V] The zero-admission check scans `rho_bridge/theories` as a whole directory, but scans prattail only through its `_CoqProject`. All four files pass the scanner today.
- [V] rho_bridge already depends on prattail: five of its theories import it, and its `_CoqProject` lines 25-27 map prattail.

**Why the other options lose**
- (b) means 3 moves and 3 changed hashes. It breaks 17 path references in 12 property maps and in 4 f1r3node source manifests, and renames 3 logical names. Prattail-domain M1 models would then build only with the native f1r3node checkout (`rho_bridge/Makefile:19-21`).
- A new base package needs the same import edits, plus a Makefile target, a critical root and a `verify.py` change (its namespace list is at line 68).
- A shim, or a directory inside prattail mapped as RhoBridge, would keep FltSelectorBinding's bytes. Either way it leaves an alias that reads as the forbidden dependency.
- (c) would need a recorded ruling that these models are staged-only. The evidence says the opposite: 14696 registered the theory on purpose (commit 10798ec7), seven M1 leaves cite it (five use it as their model), and a load path is its only blocker. Delisting also drops it from the zero-admission scan.

**Edits**
1. Run `git mv rho_bridge/theories/MonikerLeafOperations.v prattail_wpda_runtime/theories/`. The bytes do not change. Then delete the git-ignored leftovers `rho_bridge/theories/MonikerLeafOperations.{vo,vos,vok,glob}` and `.MonikerLeafOperations.aux`.
2. In `prattail_wpda_runtime/theories/OwnedSynthesizedActions.v`, line 2:
   - old: `From IntegratedRewrite Require Import MonikerLeafOperations.`
   - new: `From PrattailWpdaRuntime Require Import MonikerLeafOperations.`
   - new sha: `8faf0ab9c35ceeb4a39569fde981a758c83706f4ff857a040f737df3287c1d8a`
3. In `rho_bridge/theories/FltSelectorBinding.v`, line 14:
   - old: `From RhoBridge Require Import MonikerLeafOperations.`
   - new: `From PrattailWpdaRuntime Require Import MonikerLeafOperations.`
   - new sha: `de647cdf9e1d2690ed7b1701def43fa31375f444a98b3e1269eec2b3850396b3`
4. In prattail `_CoqProject`, lines 192-193:
   - old: `theories/OwnedBinderDispatchConnection.v` then `theories/OwnedSynthesizedActions.v`
   - new, in order: `theories/OwnedBinderDispatchConnection.v`, `theories/MonikerLeafOperations.v`, `theories/OwnedSynthesizedActions.v`, `theories/OwnedReductionSourceProjection.v`, `theories/AccountedRuntimeSourceView.v`
5. In rho_bridge `_CoqProject`, delete line 84 (`theories/MonikerLeafOperations.v`). After line 27, add `../prattail_wpda_runtime/theories/MonikerLeafOperations.v`. This follows the existing ReconstructionWorkBudget precedent.
6. In `rewrite_extension/sources.json`:
   - Lines 213 and 989: path becomes `formal/rocq/prattail_wpda_runtime/theories/MonikerLeafOperations.v`.
   - Line 985: module becomes `PrattailWpdaRuntime.MonikerLeafOperations`.
   - Line 986: stage_path becomes `deps/PrattailWpdaRuntime/MonikerLeafOperations.v`.
   - Line 995: sha becomes `de647cdf…`.
7. Property maps:
   - Path change as in step 6: `OwnedSynthesizedActions.json:160` and `AccountedRuntimeSourceView.json:55`.
   - `a9bea452…` → `8faf0ab9…` in the prattail maps: OwnedSynthesizedActions:5, OwnedClosedSourceView:7, OwnedSourceValueCarrier:6, OwnedSynthesizedProviderPublication:10, OwnedClosedSemanticKeys:8, OwnedSourceConstructorRoster:60, OwnedReductionSourceProjection:101 and 207, AccountedRuntimeSourceView:18.
   - The same change in the rewrite maps: InstalledMlamSource:36 and InstalledSourcePublication:58.
   - `3a9a5367…` → `de647cdf…` at CompleteStoredPayloadRecords:48 and 156, and InstalledSourcePublication:128.
   - Add one correction record to `OwnedSynthesizedActions.json`, following the 14788 import-fix precedent: import prefix only, statements unchanged, old sha, new receipt.
   - Leave `AccountedRuntimeSourceView.json:234`, `evidence/**` and the work logs as history.
8. Fix two doc links: `R/runtime/docs/binding-infrastructure.md:1121` and `R/docs/architecture/rholang-checked-scope-preparation.md:139`.

No change is needed to any Makefile, to `check_rocq_zero_admission.py`, or to runtime_grammar.

**Build order and verification** (start only after the cargo run ends)
1. In prattail, run `coqdep -Q theories PrattailWpdaRuntime` on the four files. Expect no module-not-found warning.
2. Run `python3 formal/rocq/rewrite_extension/verify.py --check-inputs-only --output <new dir>`.
3. Run `make -C formal check-capped FORMAL_CAPPED_TARGET=rocq-prattail-wpda`, then the same with `rocq-rho-bridge`, then with `rocq-critical-zero-admission`.
4. Under a capped `systemd-run`, expect no axioms from either check:
   - In prattail: `rocqchk -silent -o -Q theories PrattailWpdaRuntime PrattailWpdaRuntime.{MonikerLeafOperations,OwnedSynthesizedActions,OwnedReductionSourceProjection,AccountedRuntimeSourceView}`
   - In rho_bridge: `rocqchk -silent -o <COQMF_COQLIBS_NOML from CoqMakefile.conf> RhoBridge.FltSelectorBinding RhoBridge.FlatBindingLeafReservation RhoBridge.BinderPatternCopy`
5. Print Assumptions:
   - In a scratch directory, compile with `rocq compile -Q <prattail>/theories PrattailWpdaRuntime Assumptions.v`.
   - The driver holds one `Print Assumptions` per declaration: 15 + 31 + 11 + 5 = 62, for example `OwnedSynthesizedActions.OwnedSynthesizedActions.<name>`.
   - Expect exactly 62 `Closed under the global context` lines, and keep the logs as the new receipt.

**Risks**
- A stale RhoBridge `.vo` would hide any importer the edit missed. Delete it before building.
- Both `_CoqProject` files carry unrelated uncommitted lines. Stage only the repair hunks (`git apply --cached`). The gates will also build those other theories.
- `OwnedGuestPredicateSource.v` (14788) loses its MonikerLeafOperations import too. It cannot build in prattail today either. Follow-up: move it into rho_bridge.
- [I] The partial name `MonikerLeafOperations.KnownRosterLeaves` should still resolve under the new prefix. The rho_bridge build will confirm it.
- 65 evidence files and 14700's body cite the old hashes. They stay as history, and the correction record links them to the new ones.

**Tracker leaves** [V] (epic 5996; M1 = milestone 7397)
- Model owners: 14682, 14696 and 14700, all M1 (14700's body cites the old sha). Also 14784, which has no milestone but whose parent 14586 is M1.
- Leaves that only pin the hash: 14695, 14699, 14701, 14702, all M1.
- In progress: 14792 (M1), which reuses AccountedRuntimeSourceView.
- Affected importer: 14788 (M1).
- [I] I found no tracker item for this defect. File one under 14696, since its commit introduced it.

### Critical Files for Implementation
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/formal/rocq/rho_bridge/theories/MonikerLeafOperations.v
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/formal/rocq/prattail_wpda_runtime/_CoqProject
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/formal/rocq/rho_bridge/_CoqProject
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/formal/rocq/prattail_wpda_runtime/theories/OwnedSynthesizedActions.v
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/formal/rocq/rewrite_extension/sources.json

## Report part 2 of 2

## Prattail load-path repair: plan for all three defects (2026-12-09)

I could not create `[SCRATCHPAD]/apply_prattail_loadpath.py` because I am in read-only mode. The full script is below; save it to that path. I ran that exact text in `--check` mode, in memory, on the current tree. All 13 file edits and 2 moves matched their counts, the JSON parses, and the patched Python compiles. A second run stops before writing anything, with "refused: …/RewriteScopeActionAssociation.v exists already".

Paths are relative to `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/formal/rocq` unless noted. V means verified, I means inferred.

**Facts behind the design**
- **Dependency direction (V):** runtime_grammar imports PrattailWpdaRuntime in 8 theories, for example `InstalledFltArena.v:26`. rewrite_extension maps PrattailWpdaRuntime at `verify.py:68`. So prattail must not map either package.
- **Defect 3 is hidden in this checkout (V):**
  - The untracked, generated `prattail_wpda_runtime/CoqMakefile.conf` was made by hand with `-Q ../runtime_grammar/theories RuntimeGrammar` (its lines 2 and 35-37; line 18 of your log). Its regeneration rule keeps adding that flag back.
  - That is how `CollectionAssemblyProjection.vo` was built at 03:21 today; its `.glob` refers to `RuntimeGrammar.CanonicalDispatchTable`.
  - A clean checkout fails on this file.
- **Evidence (V):** the evidence runs compiled today's bytes of both files, differing only in the import prefix. OwnedBinderDispatchConnection passed in `attempt-2.json` with 13 of 13 laws closed. OwnedActionSourceRetention passed in `proof-before-rust.json` with 15 of 15.
- **Moved files (V):** both import only Stdlib, contain no banned commands, and nothing else imports them.

**Defect 1** (no `_CoqProject` change)
- `OwnedBinderDispatchConnection.v:2`: `From OwnedBinderDispatch` becomes `From PrattailWpdaRuntime`.
- sha `ed37229f…` becomes `7dc7c6b1efd95c4eeeeab1655d35e9aafa02fa48a4f78feba59b53e959b35e0a`.
- Pins: `OwnedBinderDispatchConnection.json` lines 4 and 251, plus a `load_path_correction` record.

**Defect 2**
- Move `rewrite_extension/theories/RewriteScopeActionAssociation.v` (`b7fa5881…`, bytes unchanged) into prattail. List it between prattail `_CoqProject` lines 188 and 189.
- `OwnedActionSourceRetention.v:2`: `From IndexedScope` becomes `From PrattailWpdaRuntime`.
- sha `294f4bbd…` becomes `0f6893e9dc069fe6fd273db8b90e68e68fd3c795565e7e248bddf342eb28ae47`.
- Pins:
  - `OwnedActionSourceRetention.json:4`, plus a correction record
  - `OwnedSynthesizedActions.json:173`
  - `OwnedReductionSourceProjection.json:126`
  - `OwnedClosedSourceView.json:137`
  - the path at `IndexedScopeConsumers.json:329`
- `scripts/verify-scope-field-batch.py:28` gets a three-line change to follow the move. `rewrite_extension/docs/ScopeFieldMetadata.md:240` documents this runner, and without the change it fails at startup.
- `RewriteFieldSamplingDispatch.v:2` and `RewriteActionOccurrenceSelection.v:2` keep their staged `IndexedScope` prefix. No package builds them, and editing them would change the `b3509ebd` pin and their receipts.

**Defect 3** (CanonicalDispatchTable moves down into prattail)
- Move `runtime_grammar/theories/CanonicalDispatchTable.v` (`f4c0d3e5…`, bytes unchanged). Remove runtime_grammar `_CoqProject:65`, and list the file between prattail lines 163 and 164.
- `CollectionAssemblyProjection.v:27`: `From RuntimeGrammar` becomes `From PrattailWpdaRuntime`.
- sha `4e68d674…` becomes `3934a5578d369f2920a93807d9f80fcc898f5e8a6726708b7e53c92a0cc231ae`.
- `DeclaredMapCategoryConnection.json`: line 57 takes the new sha, line 58 stays, and line 59 becomes `false`, with a note added.
- The script moves aside the stale runtime_grammar `CanonicalDispatchTable` outputs (`.vo`, `.vos`, `.vok`, `.glob`, `.aux`) and the three generated prattail makefiles. make rebuilds the makefiles from `_CoqProject`.

**Left as history**
- Evidence and its runners.
- The f1r3node work logs (`m1-*-sources.json:162`).
- `scripts/verify-scope-action-association-proof.py` and `scripts/verify-indexed-scope-consumer-proof.py`. These one-time runners read prebuilt `target/` objects and will now fail if re-run.

**verify.py: record it as a defect that existed before this change, since 2026-11-05. Do not patch it.**
- It is unchanged since `fa5cadf4`. Its last receipt, `evidence/20261104-g01-r1/result.json`, passed.
- 16 contracts from later tasks share its directory:
  - Twelve have no `proof_source` key, which raises KeyError at line 49.
  - Four hold a string instead: `RewriteBindingRoles` and three `RewriteFunction*` contracts. That would raise TypeError at line 54.
- A guard on the contract schema would bring back exactly the 31 original contracts. A replica of the input check still fails 181 digests: `SyntheticRuleProjection.v` (changed by `d13497df`) and 180 Rust `source_observations`. Passing would mean re-checking those source claims, which is more than a repair.
- The other 131 `sources.json` rows match, including the three Moniker rows. This repair changes no row.

**How to verify**
1. Run the script with `--check`, apply it, then run it again and expect the refusal.
2. Run coqdep for prattail, runtime_grammar and rho_bridge and expect no module-not-found warnings. The regenerated `CoqMakefile.conf` must not mention RuntimeGrammar.
3. Run `check-capped` for each of `rocq-prattail-wpda`, `rocq-runtime-grammar`, `rocq-rho-bridge` and `rocq-critical-zero-admission`.
4. Run `rocqchk -silent -Q formal/rocq/prattail_wpda_runtime/theories PrattailWpdaRuntime` on the five changed or moved modules, plus OwnedSynthesizedActions, OwnedReductionSourceProjection and AccountedRuntimeSourceView. Those three have never compiled in the package; they have no `.vo` (V).
5. Run `Print Assumptions <File>.<File>.<name>` for every Theorem and Lemma in the three repaired files (14, 15 and 16). Expect all closed, then write the receipt.

**Still open (I):** `OwnedGuestPredicateSource.v` is not registered and still imports `RhoBridge.MonikerLeafOperations`.

### apply_prattail_loadpath.py

```python
#!/usr/bin/env python3
"""Repair three prattail load-path defects (design of 2026-12-09).

1. OwnedBinderDispatchConnection.v names its two same-package dependencies
   with the package prefix, not the evidence-only OwnedBinderDispatch prefix.
2. RewriteScopeActionAssociation.v (Stdlib only) moves byte-identical from
   rewrite_extension, which depends on this package, into this package.
   OwnedActionSourceRetention.v imports it with the package prefix, not the
   evidence-only IndexedScope prefix.
3. CanonicalDispatchTable.v (Stdlib only) moves byte-identical from
   runtime_grammar, which imports this package, into this package.
   CollectionAssemblyProjection.v imports it with the package prefix.

Every edit is an exact, counted replacement. All edits are prepared and
checked in memory before anything is written, so a refused run changes
nothing. Each edited or moved file is copied to the backup folder first.
Stale compiled outputs, and a generated CoqMakefile that maps RuntimeGrammar
into this package, are moved aside, not deleted. --check writes nothing.
"""
import hashlib
import json
import pathlib
import shutil
import sys

R = pathlib.Path('[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust')
F = R / 'formal/rocq'
P = F / 'prattail_wpda_runtime'
MAPS = P / 'property-maps'
S = pathlib.Path('[SESSION_TMP]')
BACKUP = S / 'backup/pre-prattail-loadpath'
RECEIPT = 'formal/rocq/prattail_wpda_runtime/evidence/20261209-prattail-load-path-r1/receipt.json'

OBD = P / 'theories/OwnedBinderDispatchConnection.v'
OAS = P / 'theories/OwnedActionSourceRetention.v'
CAP = P / 'theories/CollectionAssemblyProjection.v'
OBD_OLD = 'ed37229ff54efaaa1dceb54bb7dc89782e64ebf4c0511f1636de37a89bfdcca3'
OBD_NEW = '7dc7c6b1efd95c4eeeeab1655d35e9aafa02fa48a4f78feba59b53e959b35e0a'
OAS_OLD = '294f4bbd5965e101c7ae495a4f9e76153e80245bd9eef92c221a1d369af4c55b'
OAS_NEW = '0f6893e9dc069fe6fd273db8b90e68e68fd3c795565e7e248bddf342eb28ae47'
CAP_OLD = '4e68d67478c509600ee96ec3a20956bece1ca0d133e39279275f5b131e687e5a'
CAP_NEW = '3934a5578d369f2920a93807d9f80fcc898f5e8a6726708b7e53c92a0cc231ae'
RSA_SHA = 'b7fa5881fd38f13b9dce3bd643d0eb832be2104b93ddc86a4a0e1f186367c98a'
CDT_SHA = 'f4c0d3e53604203a3fa18a380594919957659f8c2f16e4b871d0756b95eb753f'
RSA_PATH = 'rewrite_extension/theories/RewriteScopeActionAssociation.v'
RSA_PATH_NEW = 'prattail_wpda_runtime/theories/RewriteScopeActionAssociation.v'
MOVES = [(F / RSA_PATH, F / RSA_PATH_NEW, RSA_SHA),
         (F / 'runtime_grammar/theories/CanonicalDispatchTable.v',
          P / 'theories/CanonicalDispatchTable.v', CDT_SHA)]
STALE = [F / 'runtime_grammar/theories' / name for name in
         ['CanonicalDispatchTable.vo', 'CanonicalDispatchTable.vos', 'CanonicalDispatchTable.vok',
          'CanonicalDispatchTable.glob', '.CanonicalDispatchTable.aux']]
GENERATED = [P / 'CoqMakefile', P / 'CoqMakefile.conf', P / '.CoqMakefile.d']
CYCLE_FLAG = '-Q ../runtime_grammar/theories RuntimeGrammar'


def sha(data):
    return hashlib.sha256(data).hexdigest()


def correction(cause, change, old, new, moved=None):
    record = {'date': '2026-12-09', 'cause': cause, 'correction': change,
              'previous_model_sha256': old, 'model_sha256': new}
    if moved:
        record['moved_source_sha256'] = moved
    record['receipt'] = RECEIPT
    return '  "load_path_correction": ' + json.dumps(record, indent=2).replace('\n', '\n  ') + '\n}\n'


UNCHANGED = 'Statements, definitions and proofs are unchanged.'
EDITS = {
    # Defect 1: both dependencies are registered in this package already.
    OBD: [('From OwnedBinderDispatch Require Import BinderTraversalFrames TransitionBodyRelocation.\n',
           'From PrattailWpdaRuntime Require Import BinderTraversalFrames TransitionBodyRelocation.\n', 1)],
    MAPS / 'OwnedBinderDispatchConnection.json': [
        (OBD_OLD, OBD_NEW, 2),
        ('before any correction."\n  }\n}\n', 'before any correction."\n  },\n' + correction(
            'The model imported BinderTraversalFrames and TransitionBodyRelocation from OwnedBinderDispatch, '
            'a namespace that only the evidence runner provides, so the prattail package could not build it.',
            'The import prefix became PrattailWpdaRuntime, where both files are registered. ' + UNCHANGED,
            OBD_OLD, OBD_NEW), 1)],
    # Defect 2: the Stdlib-only dependency moves down into this package.
    OAS: [('From IndexedScope Require Import RewriteScopeActionAssociation.\n',
           'From PrattailWpdaRuntime Require Import RewriteScopeActionAssociation.\n', 1)],
    P / '_CoqProject': [
        ('theories/TraversalMarkerProjection.v\ntheories/CollectionAssemblyProjection.v\n',
         'theories/TraversalMarkerProjection.v\ntheories/CanonicalDispatchTable.v\n'
         'theories/CollectionAssemblyProjection.v\n', 1),
        ('theories/OwnedActionAdapter.v\ntheories/OwnedActionSourceRetention.v\n',
         'theories/OwnedActionAdapter.v\ntheories/RewriteScopeActionAssociation.v\n'
         'theories/OwnedActionSourceRetention.v\n', 1)],
    MAPS / 'OwnedActionSourceRetention.json': [
        (OAS_OLD, OAS_NEW, 1),
        ('fabricated Core productions."\n    }\n  ]\n}\n',
         'fabricated Core productions."\n    }\n  ],\n' + correction(
            'The model imported RewriteScopeActionAssociation from IndexedScope, a namespace that only '
            'evidence runners provide, and the source lived in rewrite_extension, which depends on this '
            'package.',
            'RewriteScopeActionAssociation.v moved byte-identical from rewrite_extension/theories to '
            'prattail_wpda_runtime/theories, and the import prefix became PrattailWpdaRuntime. ' + UNCHANGED,
            OAS_OLD, OAS_NEW, RSA_SHA), 1)],
    MAPS / 'OwnedClosedSourceView.json': [(OAS_OLD, OAS_NEW, 1)],
    MAPS / 'OwnedReductionSourceProjection.json': [(OAS_OLD, OAS_NEW, 1)],
    MAPS / 'OwnedSynthesizedActions.json': [(OAS_OLD, OAS_NEW, 1)],
    F / 'rewrite_extension/contracts/IndexedScopeConsumers.json': [
        (f'"formal/rocq/{RSA_PATH}"', f'"formal/rocq/{RSA_PATH_NEW}"', 1)],
    R / 'scripts/verify-scope-field-batch.py': [
        ("    assert digest(root / proof['source']) == proof['source_sha256']\n",
         "    # RewriteScopeActionAssociation.v moved byte-identical to prattail_wpda_runtime on 2026-12-09.\n"
         f"    source = proof['source'].replace('{RSA_PATH}', '{RSA_PATH_NEW}')\n"
         "    assert digest(root / source) == proof['source_sha256']\n", 1)],
    # Defect 3: runtime_grammar imports PrattailWpdaRuntime, so the dependency moves down.
    CAP: [('From RuntimeGrammar Require Import CanonicalDispatchTable.\n',
           'From PrattailWpdaRuntime Require Import CanonicalDispatchTable.\n', 1)],
    F / 'runtime_grammar/_CoqProject': [
        ('theories/AuthoredRegexBoundary.v\ntheories/CanonicalDispatchTable.v\n',
         'theories/AuthoredRegexBoundary.v\n', 1)],
    MAPS / 'DeclaredMapCategoryConnection.json': [
        (f'"current_sha256": "{CAP_OLD}",\n      "checked_inventory_sha256": "{CAP_OLD}",\n'
         '      "matches_checked_inventory": true,\n',
         f'"current_sha256": "{CAP_NEW}",\n      "checked_inventory_sha256": "{CAP_OLD}",\n'
         '      "matches_checked_inventory": false,\n'
         '      "load_path_correction": "2026-12-09: line 27 imports CanonicalDispatchTable from '
         'PrattailWpdaRuntime, after that Stdlib-only file moved byte-identical out of runtime_grammar, '
         'which imports this package. ' + UNCHANGED + ' rocq-prattail-wpda compiles this source.",\n', 1)],
}
EXPECTED = {OBD: OBD_NEW, OAS: OAS_NEW, CAP: CAP_NEW}


def prepare():
    for old, new, digest in MOVES:
        if new.exists():
            sys.exit(f'refused: {new} exists already')
        if not old.exists() or sha(old.read_bytes()) != digest:
            sys.exit(f'refused: {old} is missing or changed')
    plan = {}
    for path, edits in EDITS.items():
        text = path.read_bytes().decode('utf-8')
        for old, new, count in edits:
            found = text.count(old)
            if found != count:
                sys.exit(f'refused: {path}: expected {count} of {old[:60]!r}, found {found}')
            text = text.replace(old, new)
        if path.suffix == '.json':
            json.loads(text)
        if path.suffix == '.py':
            compile(text, str(path), 'exec')
        if path in EXPECTED and sha(text.encode('utf-8')) != EXPECTED[path]:
            sys.exit(f'refused: {path}: result is not the predicted {EXPECTED[path]}')
        plan[path] = text
    return plan


def backup(path):
    target = BACKUP / path.relative_to(R)
    target.parent.mkdir(parents=True, exist_ok=True)
    if not target.exists():
        shutil.copy2(path, target)


def set_aside(path):
    target = BACKUP / 'stale-outputs' / path.relative_to(R)
    target.parent.mkdir(parents=True, exist_ok=True)
    shutil.move(path, target)
    print('moved aside', path.relative_to(R))


def apply(plan):
    for path in plan:
        backup(path)
    for old, new, digest in MOVES:
        backup(old)
        shutil.move(old, new)
        assert sha(new.read_bytes()) == digest, new
        print('moved', old.relative_to(R), '->', new.relative_to(R))
    for path in STALE:
        if path.exists():
            set_aside(path)
    conf = P / 'CoqMakefile.conf'
    if conf.exists() and CYCLE_FLAG in conf.read_text():
        for path in GENERATED:
            if path.exists():
                set_aside(path)
    for path, text in plan.items():
        path.write_bytes(text.encode('utf-8'))
    for path, digest in EXPECTED.items():
        assert sha(path.read_bytes()) == digest, path
    for path in plan:
        print(sha(path.read_bytes()), path.relative_to(R))


if __name__ == '__main__':
    plan = prepare()
    if sys.argv[1:] == ['--check']:
        print(f'check passed: {len(plan)} files and {len(MOVES)} moves ready; nothing written')
        sys.exit(0)
    apply(plan)
```

**Expected hashes after the edits.** These came from the in-memory run of the final text.
- Property maps (all under `prattail_wpda_runtime/property-maps`):
  - `OwnedBinderDispatchConnection.json`: `6c26e122…`
  - `OwnedActionSourceRetention.json`: `fa4bee01…`
  - `OwnedClosedSourceView.json`: `e907d8e1…`
  - `OwnedReductionSourceProjection.json`: `52dac182…`
  - `OwnedSynthesizedActions.json`: `13dc6742…`
  - `DeclaredMapCategoryConnection.json`: `68938fbf…`
- Project files:
  - prattail `_CoqProject`: `533ba60d…`
  - runtime_grammar `_CoqProject`: `17c506fd…`
- Other files:
  - `IndexedScopeConsumers.json`: `a0cf3325…`
  - `verify-scope-field-batch.py`: `b6a8099f…`

### Critical Files for Implementation
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/formal/rocq/prattail_wpda_runtime/_CoqProject
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/formal/rocq/prattail_wpda_runtime/theories/OwnedActionSourceRetention.v
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/formal/rocq/prattail_wpda_runtime/theories/CollectionAssemblyProjection.v
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/formal/rocq/prattail_wpda_runtime/theories/OwnedBinderDispatchConnection.v
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/formal/rocq/runtime_grammar/_CoqProject
