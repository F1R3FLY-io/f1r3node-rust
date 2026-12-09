> **Record of the F1R3Lang M1 takeover of 2026-12-09** (pgmcp epic 5996, milestone 7397).
> A read-only Plan agent of the takeover session wrote this specification (owner ruling Q1-REVISIT, leaves 12010-12012, 12072, 12073).
> `[WORKSPACE_ROOT]` is the directory that holds the campaign checkouts.
> **Status:** Implementation specification. The owner chose D1 on 2026-12-09: a successful F1R3Lang REPL request commits the eval RSpace. Finding F1 (section 15, risk 1) is fixed in M1 by a separate MeTTaIL record.

# F1R3Lang Registry startup pin for M1: implementation specification

Status: design only. I changed no file.

Roots used below:
- **N** = [WORKSPACE_ROOT]/f1r3node-rust-f1r3lang (feature/f1r3lang-mettail-only)
- **R** = [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust (feature/rholang-mettail-modules)

Marks:
- [V] means I read the cited code.
- [U] means I did not verify it. A named test or step settles each [U].
- Sentences with "must" or "add" are the specification and have no mark.

Where the brief's 8 points are answered:
1. Elaboration API and `source`: §6.
2. Reply capture: §5.2–5.3.
3. Exactness, the placeholder key and a precomputed URN: §4.
4. Environment variable and errors: §4 and §10.
5. Snapshot semantics: §9.
6. Placement: §2 and §0.
7. Tests: §12.
8. Do-not-build list: §14.

---

## 0. Result and owner decisions

1. **The pin needs no R change.**
   - All new code goes in N, behind the `mettail-frontend` feature.
   - N gets one new optional direct dependency, `mettail-elab` (§2).

2. **Decision D1 or D2 is needed (durability, finding F2).**
   - The F1R3Lang REPL never makes a hard checkpoint. It takes a soft checkpoint and reverts only on errors [V N/node/src/rust/api/repl_grpc_service.rs:132-153].
   - In node/src, `create_checkpoint` occurs only in `ensure_eval_registry` and in one test [V N/node/src/rust/runtime/f1r3lang.rs:153, :418].
   - So a restart loses every REPL publication, and a production pin can never find one [U, test 12.2 #5 settles it].
   - **D1 (recommended):** commit the eval RSpace after each successful F1R3Lang REPL request (§11). Without D1, the pin works only in tests, which conflicts with M1-FUNCTIONAL.
   - **D2:** keep the REPL contract and document the limit.

3. **Finding F1 is an R limit for language/4.**
   - A Registry module with a projection export cannot be installed by URI today.
   - Cause:
     - `canonical_registry_module` converts each export to `LanguageCoreV1` [V R/mettail-elab/src/resolve.rs:777-788].
     - `lower_language` refuses projections [V R/mettail-elab/src/schema.rs:5399-5405].
     - The installer runs `Program::load` before `export_records` [V R/rholang-runtime/src/language_install.rs:892-896], even though `install_candidate_set` supports language/4 [V :553-564].
   - The pin refuses such an entry at startup with `NotInstallable`.
   - The Regex application has projections [V R/rholang-runtime/tests/fixtures/regex_gslt_application.rho:471-481]. It cannot use a pin until a separate R leaf fixes this (§15, risk 1).
   - 12073 depends on that leaf.

## 1. Leaf coverage

| Leaf | Covered in M1 | Deferred |
|---|---|---|
| 12010 Validate signed canonical module records | Malformed payload: `NotAModule`/`Decode` at startup. Deprecated: `NotPublished` at startup. Altered or equivocated payload: trust refusal against the pin. Stale dependency commitment: `NotInstallable` at startup. | Wrong signer and revoked signer stay with Casper (M2). |
| 12011 Resolve exact library URIs from an immutable snapshot | Missing: `NotPublished` at startup, `RegistryModuleNotFound` at install. Ambiguous prefix: refused by configuration, `RegistryModuleNotFound` at install, `InvalidSurfaceDdl` for an inline import. Wrong version: `RegistryModuleNotFound`. Fingerprint mismatch: trust refusal or `NotInstallable`. | None |
| 12012 Inject the pinned snapshot into startup | Composition and setup wiring. The fill reverts. The installer is unchanged, so its validation and image-install refusals stay the same. | None |
| 12072 Verify signed host-profile payloads | Only the altered-payload case, for module records | Unsigned, wrong signer and revoked signer go to Casper (M2). M1 has no Registry host-profile payload. |
| 12073 Match Registry profiles with codecs | None | Blocked by F1. M1 has only the compiled built-in profile. |

Design doc 06, line 76 already states that a startup pin needs only a regression property and no Rocq change [V, earlier read].

## 2. Code placement and build (N only)

| File | Change |
|---|---|
| N/node/src/rust/runtime/registry_pin.rs | **New.** Configuration, fill, decode, elaboration, ordering, snapshot and unit tests. |
| N/node/src/rust/runtime/mod.rs | Add `#[cfg(feature = "mettail-frontend")] pub mod registry_pin;` beside `pub mod f1r3lang;` [V]. |
| N/node/src/rust/runtime/f1r3lang.rs | The composition keeps the pin registry and the install service. Add a constructor and a fill method (§3.2). |
| N/node/src/rust/runtime/setup.rs | One call after `ensure_eval_registry` [V :293-295]. |
| N/node/Cargo.toml, N/Cargo.lock | Add `mettail-elab = { path = "../../mettail-module-dev/mettail-rust/mettail-elab", optional = true }`. Set the feature to `mettail-frontend = ["dep:mettail-rholang-runtime", "dep:mettail-elab"]` [V current :9]. |
| N/node/src/rust/api/repl_grpc_service.rs | Add `mod registry_pin;` to `prepared_route_tests` [V :196-199]. Add the D1 commit only if D1 is chosen (§11). |
| N/node/src/rust/api/repl_grpc_service/prepared_route_tests/registry_pin.rs | **New.** Public-route tests and the property test. |
| N/docs/node/f1r3lang-evaluation.md | See §13. |

**Why N needs `mettail-elab` directly.**
- `RegistrySnapshot` names `RegistryModuleValue` and `RhoValue` in its signatures [V language_install.rs:99-108].
- rholang-runtime re-exports neither type. language_install.rs:60-69 re-exports only semantic-service items and `DDL_AST_ENVELOPE_V2`, and lib.rs has no `mettail_elab` re-export [V].
- N/Cargo.lock already contains the `mettail-elab` package [V :3716], but the `node` entry must list it.
- Refresh the lock once with a build that does not use `--locked`, then commit Cargo.lock. Until then, `--locked` builds fail [U].

## 3. Types and signatures

### 3.1 N/node/src/rust/runtime/registry_pin.rs

```rust
pub const REGISTRY_PINS_ENVIRONMENT: &str = "F1R3LANG_REGISTRY_PINS";
pub const MAX_REGISTRY_PINS: usize = 256;
const REGISTRY_SERVICE_VERSION: &str = "1.0.0";
const REPLY_URN_PREFIX: &str = "rho:f1r3lang:registry-pin:";
const FILL_SOURCE_NAME: &str = "F1r3langRegistryPins.rho";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RegistryPins { uris: Vec<String> }
impl RegistryPins {
    pub fn from_setting(setting: Option<&str>) -> Result<Self, RegistryPinError>;
    pub fn from_uris<I, S>(uris: I) -> Result<Self, RegistryPinError>
    where I: IntoIterator<Item = S>, S: AsRef<str>;
    pub fn uris(&self) -> &[String];
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PinnedModule {
    pub(crate) record: RegistryModuleRecord,
    pub(crate) signed_payload: Vec<u8>,
    pub(crate) content_commitment: [u8; 32],
}

pub struct PinnedVersionedRegistry {
    pins: RegistryPins,
    pinned: OnceLock<BTreeMap<String, PinnedModule>>,
}
impl PinnedVersionedRegistry {
    pub fn new(pins: RegistryPins) -> Self;
    pub fn pins(&self) -> &RegistryPins;
    pub fn is_filled(&self) -> bool;
    pub(crate) async fn fill(&self, service: &LanguageInstallService, runtime: &mut RhoRuntimeImpl)
        -> Result<(), RegistryPinError>;
    fn set(&self, pinned: BTreeMap<String, PinnedModule>) -> Result<(), RegistryPinError>;
    fn filled(&self) -> Result<&BTreeMap<String, PinnedModule>, String>;
}
impl RegistrySnapshot for PinnedVersionedRegistry { /* §9 */ }

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum RegistryPinError { /* §10 */ }

pub(crate) fn reply_urn(index: usize) -> String;               // format!("{REPLY_URN_PREFIX}{index}")
pub(crate) fn fill_program(uris: &[String]) -> String;          // §5.2
async fn read_payloads(runtime: &mut RhoRuntimeImpl, uris: &[String]) -> Result<Vec<Par>, RegistryPinError>;
async fn evaluate_and_read(runtime: &mut RhoRuntimeImpl, term: Par, uris: &[String], replies: &[Par])
    -> Result<Vec<Par>, RegistryPinError>;
pub(crate) fn pin_values(uris: &[String], values: Vec<RhoValue>, service: &LanguageInstallService)
    -> Result<BTreeMap<String, PinnedModule>, RegistryPinError>;   // pure core, §6-§8

enum PinPayload { Record(RegistryModuleRecord), Module(ModuleFile) }
fn check_pin_uri(uri: &str) -> Result<(), RegistryPinError>;
fn classify(uri: &str, value: RhoValue) -> Result<PinPayload, RegistryPinError>;
fn dependency_uris(uri: &str, payload: &PinPayload, configured: &BTreeSet<&str>)
    -> Result<BTreeSet<String>, RegistryPinError>;
fn admit(uri: &str, record: RegistryModuleRecord, pinned: &BTreeMap<String, PinnedModule>)
    -> Result<PinnedModule, RegistryPinError>;
fn check_pin(uri: &str, pin: Option<&PinnedModule>, signed_payload: &[u8], signatures: &RhoValue)
    -> Result<(), String>;

struct PinReader<'a> {
    pinned: &'a BTreeMap<String, PinnedModule>,
    entry: Option<(&'a str, &'a PinnedModule)>,
}
impl VersionedRegistryReader for PinReader<'_> { /* §8 */ }
```

Import paths [V]:
- From R:
  - `mettail_elab::{elaborate_module_ast_at, elaborate_module_ast_at_with_host}`
  - `mettail_elab::canonical::RhoValue`
  - `mettail_elab::ast::ModuleFile`
  - `mettail_elab::module::CanonicalModuleValue`
  - `mettail_elab::registry::{RegistryLanguageRecord, RegistryModuleRecord, REGISTRY_MODULE_SCHEMA_V1}`
  - `mettail_elab::resolve::{ModuleRef, Program, RegistryResolver, VersionedRegistryReader}`
  - `mettail_elab::wire::{decode_ddl_value, ParsedDdl}`
  - `mettail_rholang_runtime::language_install::{par_to_canonical_value, CanonicalValueLimits, LanguageInstallService, RegistrySnapshot}`
- From N:
  - `rholang::rust::build::compile_rholang_source::CompiledRholangSource`
  - `rholang::rust::interpreter::{accounting::costs::Cost, frontend::PreparedProgram, rho_runtime::{RhoRuntime, RhoRuntimeImpl}}`
  - `rholang::rust::interpreter::registry::{versioned_urn::parse_urn, semver::{parse_pattern, Pattern}}`. Visibility: interpreter/mod.rs:45 and registry/mod.rs:3-4.
  - `models::rust::rholang::implicits::GPrivateBuilder`
  - `models::rhoapi::Par`
  - `crypto::rust::hash::blake2b512_random::Blake2b512Random`

N rules apply:
- Add no new comments.
- Use `.expect("...")`, never `unwrap`.
- Use pattern matching.
- Preallocate `Vec` and `String` with `with_capacity`.

### 3.2 N/node/src/rust/runtime/f1r3lang.rs

```rust
pub struct F1r3langComposition {
    pub definitions: Vec<Definition>,
    pub evaluation: F1r3langEvaluation,
    pub(crate) registry_pins: Option<Arc<PinnedVersionedRegistry>>,
    pub(crate) install_service: Arc<LanguageInstallService>,
}
impl F1r3langComposition {
    pub fn from_environment() -> Result<Self, String>;
    pub fn new(snapshot: Arc<dyn RegistrySnapshot>, policy: LanguageInstallPolicy,
               preparation: RholangPreparationPolicy, funding: i64) -> Result<Self, String>;
    pub fn with_registry_pins(pins: RegistryPins, policy: LanguageInstallPolicy,
                              preparation: RholangPreparationPolicy, funding: i64) -> Result<Self, String>;
    fn build(snapshot: Arc<dyn RegistrySnapshot>, registry_pins: Option<Arc<PinnedVersionedRegistry>>,
             policy: LanguageInstallPolicy, preparation: RholangPreparationPolicy, funding: i64)
        -> Result<Self, String>;
    pub(crate) async fn fill_registry_pins(&self, runtime: &mut RhoRuntimeImpl) -> Result<(), String>;
}
```

- **`build`.** Its body is the current body of `new` [V :230-276]. It also stores a clone of the `service` Arc, created at :252 [V], in `install_service`.
- **`new`.** Keep its signature and delegate to `build(snapshot, None, ...)`. The 6 existing callers need no change [V f1r3lang.rs:537, :586, repl_grpc_service.rs:313, :769, projection.rs:112, :134].
- **`with_registry_pins`.** Create `Arc::new(PinnedVersionedRegistry::new(pins))`. Pass one clone as the snapshot and one clone as `registry_pins`.
- **`from_environment`.** Read the host policy as today [V :214-227]. Then read the pins (§4) and call `with_registry_pins(pins, inline_language_install_policy(), preparation, funding)`.
- **`fill_registry_pins`.**
  - With `None`, return `Ok(())`.
  - Otherwise call `registry.fill(&self.install_service, runtime)` and map the error with `to_string()`.
- Update the doc comment at :212-213. Its text "registry reads remain unavailable" becomes false.

### 3.3 N/node/src/rust/runtime/setup.rs

Put the call between `ensure_eval_registry` and `bind_standalone_host` [V :293-310]:

```rust
super::f1r3lang::ensure_eval_registry(&mut runtime).await.map_err(CasperError::Other)?;
f1r3lang.fill_registry_pins(&mut runtime).await.map_err(CasperError::Other)?;
```

- The registry must be installed before the fill.
- The fill uses the same trusted budget as the registry install, before the lookahead binding.

## 4. Configuration and exactness

**Variable `F1R3LANG_REGISTRY_PINS`.** It is optional.
- Read it with `std::env::var` and match the result:
  - `Ok(s)` → `from_setting(Some(&s))`
  - `Err(NotPresent)` → no pins
  - `Err(NotUnicode(_))` → `RegistryPinError::NotUnicode`
- Do not use the existing `read` closure, because it maps both errors to `None` [V f1r3lang.rs:215].

**Format.**
- URIs are separated by commas. Whitespace around each entry is trimmed.
- An absent, empty or whitespace-only value gives no pins.

**Checks, in order, for each entry** (`rho:lib:1.0.0:<pk>:<project>:<version>`):
1. The entry is not empty after the trim. Otherwise `EmptyPinEntry { index }`.
2. Every byte is in `[A-Za-z0-9:._-]`. This makes it safe to insert the URI into a Rholang string literal.
3. `parse_urn(uri)` returns `Some` [V N/rholang/src/rust/interpreter/registry/versioned_urn.rs:35-63]. The parser splits on `:` and keeps wildcards.
4. The namespace is `lib`. `serve` payloads are not checked by `closedValue` [V N/casper/src/main/resources/VersionedRegistry.rho:127]. `rho:registry:<v>` has no project [V versioned_urn.rs:40-46].
5. The service version is `1.0.0`. `lookupVersion` ignores the service segment [V VersionedRegistry.rho:242]. Without this rule, several strings would name one entry, and the snapshot key would not be canonical.
6. The public key is lowercase hexadecimal with an even length. The store key comes from `authenticatedPkHex`, which uses `bytesToHex` [V VersionedRegistry.rho:92-101], and `bytesToHex` writes `{:02x}` [V N/rholang/src/rust/interpreter/reduce.rs:5938-5939].
7. `parse_pattern(version)` is `Ok(Pattern::Exact(v))` and `v.to_string() == version` [V semver.rs:153-183, Display :95-103].
   - This refuses `*`, `1.*`, `1.2.*`, `1.0`, `01.0.0` and `1.0.0-rc.1`.
   - `selectBestVersion` uses the same `parse_pattern` [V system_processes.rs:133-135], and an exact match is equality [V semver.rs:198-200]. So an accepted entry resolves only to itself.

**Set rules.**
- More than 256 entries gives `TooManyPins { count, limit }`. 256 equals `ResolveLimits.max_modules` [V, earlier read].
- A repeated URI gives `DuplicatePin { uri }`.
- The order of entries does not change the result (§7).

**Startup errors.**
- Configuration errors occur in `from_environment`, before a runtime exists [V setup.rs:228-230].
- Fill errors occur after `ensure_eval_registry`, before the REPL service exists.
- Both errors return `CasperError::Other(message)`, so the node does not start [U for the process exit path].
- A refused fill leaves the eval store unchanged (§5.4, test 12.2 #2).

**Placeholder REPL key and a precomputed URN.**
- REPL evaluation uses `DeployData::empty()` [V N/rholang/src/rust/interpreter/rho_runtime.rs:1655]. Its authority is `Legacy(PublicKey::from_bytes(&[0]))` [V system_processes.rs:903-910]. The node never calls `set_deploy_data` [V, earlier rg].
- So every REPL publication is keyed by `00`, and its URI is `rho:lib:1.0.0:00:<project>:<version>`.
- A test can therefore compute the URI before it publishes. The publish helper also reads the key and asserts `"00"`.

## 5. Fill

### 5.1 Sequence (`PinnedVersionedRegistry::fill`)
1. If the registry is already filled, return `AlreadyFilled`.
2. With no URIs, set an empty map and do not evaluate.
3. Run `read_payloads`: one evaluation under a soft checkpoint that is always reverted (§5.4).
4. Decode each payload with `par_to_canonical_value(payload, CanonicalValueLimits::default())` [V language_install.rs:1238-1271]. An error gives `Decode { uri, message }`.
5. Call `pin_values(uris, values, service)`.
6. Log one `tracing::info!` for each entry: URI, module name, export names and `hex::encode(content_commitment)`.
7. Set the `OnceLock`. If another fill set it first, return `AlreadyFilled`.

### 5.2 Fill program (output of `fill_program` for 2 URIs)
```rholang
new getRegistry(`rho:registry:1.0.0`), registryReply, notify,
    reply0(`rho:f1r3lang:registry-pin:0`),
    reply1(`rho:f1r3lang:registry-pin:1`) in {
  getRegistry!(*registryReply, *notify) |
  for (@registry <- registryReply) {
    @registry!("lookupVersion", "rho:lib:1.0.0:00:pin-base:1.0.0", Nil, *reply0) |
    @registry!("lookupVersion", "rho:lib:1.0.0:00:pin-pair:1.0.0", Nil, *reply1)
  }
}
```
Build the text with `std::fmt::Write` into a preallocated `String`. Each URI is inserted as is, which check 2 makes safe.

### 5.3 How the fill captures replies
- **Compiler.** The legacy compiler compiles the program through `CompiledRholangSource::new(program, environment, FILL_SOURCE_NAME)` [V N/rholang/src/rust/build/compile_rholang_source.rs:25-34]. `ensure_eval_registry` compiles VersionedRegistry.rho in the same way [V f1r3lang.rs:98-103]. The program is trusted startup material that the node generates. It is not application source.
- **`rho:registry:1.0.0`.**
  - The normalizer records the URN and does not resolve it. The reducer binds the URN from the runtime URN map [V N/rholang/src/rust/interpreter/util/mod.rs:211-213].
  - The map entry is `bundle+{FixedChannels::reg_v1()}` [V rho_runtime.rs:1479-1490].
  - VersionedRegistry.rho binds the same URN [V :43] and installs `contract publicV1(ret, _notify) = { ret!(bundle+{*v1Api}) }` [V :112-116].
  - The Regex fixture makes the same calls [V fixture lines 3, 7-8].
- **Reply names.**
  - The environment maps `reply_urn(i)` to `GPrivateBuilder::new_par()` [V N/models/src/rust/rholang/implicits.rs:29-38].
  - For a URN that is not in the URN map, the reducer takes the value from `New.injections`. It binds a value with one unforgeable name as is [V util/mod.rs:214-225].
  - The normalizer copies the environment into the injections [V, earlier read of p_new_normalizer.rs:25-121]. Casper injects deploy identities in the same way [V N/models/src/rust/normalizer_env.rs:89-117].
  - No system URN starts with `rho:f1r3lang:` [V rg].
- **Reply shape.**
  - `lookupVersion` replies `ret!(verMap.get(v).get("code"))`, which is the stored value.
  - It replies `ret!(Nil)` for a malformed URN, an unknown project, or no matching version that is not deprecated [V VersionedRegistry.rho:236-300].
  - With `notifyCh = Nil`, the store is put back unchanged [V :263-266].
  - The stored value is the argument given to `insertVersion` [V :132-140]. For `lib`, `closedValue` admits only closed values [V :125-127].
- **Collection.**
  - After `evaluate_prepared`, read each reply with `get_data(&reply_i)` [V rho_runtime.rs:215-218].
  - Require exactly 1 datum with exactly 1 Par in `datum.a.pars`. Anything else gives `NoReply { uri }`.
  - A `Nil` reply is an empty Par, and `par_to_canonical_value` maps it to `RhoValue::Nil` [V language_install.rs:1268-1271]. `classify` maps that to `NotPublished`.

### 5.4 Body of `read_payloads`
```rust
let replies: Vec<Par> = (0..uris.len()).map(|_| GPrivateBuilder::new_par()).collect();
let environment: HashMap<String, Par> =
    replies.iter().enumerate().map(|(index, reply)| (reply_urn(index), reply.clone())).collect();
let compiled = CompiledRholangSource::new(fill_program(uris), environment, FILL_SOURCE_NAME.to_owned())
    .map_err(|error| RegistryPinError::Compile(error.to_string()))?;
let checkpoint = runtime.create_soft_checkpoint().await;
let outcome = evaluate_and_read(runtime, compiled.term, uris, &replies).await;
runtime.revert_to_soft_checkpoint(checkpoint).await;
outcome
```

- `evaluate_and_read` calls `runtime.evaluate_prepared(PreparedProgram::from_normalized(term), Cost::unsafe_max(), Blake2b512Random::create_from_length(128))`. This is the call that `ensure_eval_registry` makes [V f1r3lang.rs:121-127].
- `Err` gives `Evaluation`. A non-empty `result.errors` gives `EvaluationErrors`.
- The fill always reverts and never calls `create_checkpoint`.

## 6. Decode and elaboration path

**`classify(uri, value)`:**

| Value | Action | Result |
|---|---|---|
| `RhoValue::Nil` | none | `NotPublished` |
| `Map` with `"schema" == REGISTRY_MODULE_SCHEMA_V1` | `RegistryModuleRecord::from_rho_value` [V R/mettail-elab/src/registry.rs:96-178] | `Record`. A decode error gives `NotAModule` with the message. |
| `List` | `decode_ddl_value(value)` [V R/mettail-elab/src/wire.rs:68] | `ParsedDdl::Module(m)` gives `Module(m)`. `ParsedDdl::Theory` [V wire.rs:25-28] or an error gives `NotAModule`. |
| anything else | none | `NotAModule` |

Process leaves and unforgeable names fail in `par_to_canonical_value` [V language_install.rs:1235-1237] and give `Decode`. `closedValue` already refuses them when they are published [V VersionedRegistry.rho:118-127].

**APIs on the path:**

| Step | API | Location [V] |
|---|---|---|
| Par to value | `par_to_canonical_value`, `CanonicalValueLimits::default()` | language_install.rs:1238, :1194-1207 |
| Record map | `RegistryModuleRecord::from_rho_value` | registry.rs:96 |
| DDL value | `decode_ddl_value`, `ParsedDdl` | wire.rs:68, :25 |
| Imports | `ModuleFile.imports`, `Import::url()` | ast.rs:21-29, :74-79 |
| Reference | `ModuleRef::parse` (`rho:` gives `Registry`; `file:` or a bare path gives `File`) | resolve.rs:23-43 |
| Elaborate | `elaborate_module_ast_at_with_host` / `elaborate_module_ast_at` | R/mettail-elab/src/lib.rs:143-151, :134-141 |
| Host signature | `LanguageInstallService::builtin_host_profile_binding()`, then `raw_signature()` | language_install.rs:457-471; R/grammar-core/src/installed/host_profile.rs:142 |
| Module value | `ElaboratedModule.canonical_value`: module/1 with a transitive lockfile that excludes the root | lib.rs:52-57, :232-263; resolve.rs:632-660 |
| Canonical module | `CanonicalModuleValue::from_rho_value` | module.rs:36 |
| Record | `RegistryModuleRecord::new(String::new(), canonical, RhoValue::Nil)` | registry.rs:47-70 |
| Admission | `export_records`, `signed_payload`, `content_commitment` | registry.rs:246, :218, :234 |
| Dry run | `RegistryResolver::new`, `Program::load` | resolve.rs:175-215, :301 |

**Elaboration of a `Module` entry, inside `pin_values`:**
```rust
let entry = ModuleRef::Registry(uri.clone());
let resolver = RegistryResolver::new(PinReader { pinned: &pinned, entry: None });
let elaborated = match host.as_ref() {
    Some(host) => mettail_elab::elaborate_module_ast_at_with_host(&entry, module, &resolver, host),
    None => mettail_elab::elaborate_module_ast_at(&entry, module, &resolver),
}
.map_err(|error| RegistryPinError::Elaboration { uri: uri.clone(), message: error.to_string() })?;
let canonical = CanonicalModuleValue::from_rho_value(&elaborated.canonical_value)
    .map_err(|error| RegistryPinError::Elaboration { uri: uri.clone(), message: error.to_string() })?;
let record = RegistryModuleRecord::new(String::new(), canonical, RhoValue::Nil);
```

- **Host signature.** Compute `host` once for each fill:
  ```rust
  service.builtin_host_profile_binding().ok().and_then(|(_, snapshot)| snapshot.raw_signature().ok())
  ```
  This is the same expression as the inline install path [V language_install.rs:935-944]. Type inference supplies `ProjectionHostSignatureV1`, so N needs no direct `mettail-grammar-core` dependency.
- **Why the `_at` form.**
  - It takes the real URI as the entry. The elaborator documents this form for a Registry entry that the caller has already fetched [V lib.rs:130-133].
  - Diagnostics then name the real URI, and the lockfile excludes the correct root.
  - An R test helper builds records in the same way [V language_install.rs:4419-4428].
- **The `source` string is `""`.**
  - The Registry stores a DDL value, not text. Any text rendering would be a new, unverified wire.
  - `source` is a non-authoritative oracle. `validate_structure` ignores it [V registry.rs:180-203], and `signed_payload` covers only `source_commitment` [V :218-228].
  - A Registry fetch always sets `canonical_module: Some(..)` [V resolve.rs:203-208], so `Program::load` never parses `source` [V :411-459].
  - `blake3("")` is constant. So the same payload and the same elaborator give the same record on every node [U across elaborator versions].

## 7. Dependency order

**Dependencies of an entry:**
- `Record(r)`: every `r.dependencies[i].reference` [V registry.rs:40]. For an elaborated record this is the transitive lockfile [V lib.rs:232].
- `Module(m)`: `ModuleRef::parse(import.url())` for every direct import. Transitive imports resolve through the pinned records of the direct imports.

**Rules:**
- `Registry(d)` with `d` configured: add `d`.
- `Registry(d)` with `d` not configured: `Import { uri, import: d, reason: "is not configured in F1R3LANG_REGISTRY_PINS" }`.
- `File(_)` or a parse error: `Import { reason: "is not a Registry reference" }`. No filesystem loader exists.
- A self-import stays in the set, so it becomes a cycle. This matters because `Program::load_from_ast` with the real entry URI would skip a self-import [V resolve.rs:359-369].

**Algorithm.** It is deterministic, with O(n²) cost for n ≤ 256:
```rust
let configured: BTreeSet<&str> = uris.iter().map(String::as_str).collect();
let mut pending = BTreeMap::new();
for (uri, value) in uris.iter().zip(values) {
    let payload = classify(uri, value)?;
    let dependencies = dependency_uris(uri, &payload, &configured)?;
    pending.insert(uri.clone(), (payload, dependencies));
}
let mut pinned = BTreeMap::new();
while !pending.is_empty() {
    let ready: Vec<String> = pending.iter()
        .filter(|(_, (_, dependencies))| dependencies.iter().all(|d| pinned.contains_key(d)))
        .map(|(uri, _)| uri.clone()).collect();
    if ready.is_empty() {
        return Err(RegistryPinError::ImportCycle { uris: pending.into_keys().collect() });
    }
    for uri in ready {
        let (payload, _) = pending.remove(&uri).expect("a ready pin is pending");
        let record = match payload { PinPayload::Record(record) => record, PinPayload::Module(module) => /* §6 */ };
        let entry = admit(&uri, record, &pinned)?;
        pinned.insert(uri, entry);
    }
}
Ok(pinned)
```

- The entries in one round depend only on entries that are already pinned. So processing them in BTreeMap order is safe and deterministic.
- `ImportCycle` lists every remaining entry, including entries that only depend on a cycle.
- The first error stops the fill.

## 8. Admission (dry run)

`admit` repeats the install-by-URI checks that run before the language table [V language_install.rs:868-896]:
1. `record.export_records()`. This also runs `validate_structure` [V registry.rs:246-249].
2. `signed_payload()` and `content_commitment()`. These form the candidate `PinnedModule`.
3. `Program::load(&ModuleRef::Registry(uri), &RegistryResolver::new(PinReader { pinned, entry: Some((uri, &candidate)) }))`.

Any error gives `NotInstallable`. The dry run catches:
- language/4 exports (F1) [V resolve.rs:777-788];
- dependency commitment mismatches [V :399-410];
- unpinned transitive dependencies [V :189-193];
- cycles and resolve limits [V, earlier read].

`PinReader`:
- It serves the candidate for its own URI and `pinned` for every other URI.
- Its `verify_module_trust` is `check_pin` (§9). This mirrors `PinnedRegistryReader` [V language_install.rs:1017-1071].

Do not install into a throwaway table. 12012 keeps install refusals at install time, and a throwaway install would compile parsers at startup.

## 9. Snapshot semantics

```rust
fn lookup_module(&self, uri: &str) -> Result<Option<RegistryModuleRecord>, String> {
    Ok(self.filled()?.get(uri).map(|pin| pin.record.clone()))
}
fn lookup_language(&self, _name: &str) -> Result<Option<RegistryLanguageRecord>, String> {
    self.filled().map(|_| None)
}
fn verify_module_trust(&self, uri: &str, signed_payload: &[u8], signatures: &RhoValue) -> Result<(), String> {
    check_pin(uri, self.filled()?.get(uri), signed_payload, signatures)
}
fn check_pin(uri: &str, pin: Option<&PinnedModule>, signed_payload: &[u8], signatures: &RhoValue) -> Result<(), String> {
    match pin {
        Some(pin) if pin.signed_payload == signed_payload && &pin.record.signatures == signatures => Ok(()),
        Some(_) => Err(format!("registry payload for `{uri}` differs from its startup pin")),
        None => Err(format!("`{uri}` is not a startup-pinned registry module")),
    }
}
```

- **Before the fill.** All 3 methods return `Err("F1R3Lang registry pins are not filled")`. The installer maps this to `RegistryUnavailable` [V language_install.rs:872, :4129].
- **`lookup_module`.**
  - It matches the exact string, with no trim, case folding or pattern.
  - A miss gives `Ok(None)`. Install by URI then reports `RegistryModuleNotFound` [V :873, :4133-4135].
  - An inline import of an unpinned URI gives a `NotFound` resolve error, which the installer reports as `InvalidSurfaceDdl` [V resolve.rs:189-193, language_install.rs:933-945, :4115].
- **`lookup_language`.**
  - It returns `Ok(None)` after the fill, as `DemoRegistry` does [V R/rholang-runtime/tests/inline_ddl_demo.rs:171-282].
  - A named-language reference then gives `RegistryLanguageNotFound` [V :862-864, :4131].
  - Pins never supply named languages or rights.
- **`verify_module_trust`.**
  - This is the ruling's "check each payload against its pin". It is equality against the startup pin, not a signature check. Signer checks stay with Casper.
  - An `Err` gives `RegistryTrustFailure` [V :880-882, :4142-4144].
  - The installer keeps its own in-transaction check through `PinnedRegistryReader` [V :1045-1071].
- **Constancy.** The map never changes after `set`, so the snapshot stays constant for the life of the process.

## 10. Errors

```rust
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum RegistryPinError {
    #[error("F1R3LANG_REGISTRY_PINS is not valid Unicode")] NotUnicode,
    #[error("F1R3LANG_REGISTRY_PINS entry {index} is empty")] EmptyPinEntry { index: usize },
    #[error("F1R3LANG_REGISTRY_PINS lists `{uri}` more than once")] DuplicatePin { uri: String },
    #[error("F1R3LANG_REGISTRY_PINS lists {count} URIs, above the limit of {limit}")] TooManyPins { count: usize, limit: usize },
    #[error("registry pin `{uri}` is invalid: {reason}")] InvalidPinUri { uri: String, reason: &'static str },
    #[error("registry pin program did not compile: {0}")] Compile(String),
    #[error("registry pin evaluation failed: {0}")] Evaluation(String),
    #[error("registry pin evaluation reported errors: {0}")] EvaluationErrors(String),
    #[error("registry pin `{uri}` received no single registry reply")] NoReply { uri: String },
    #[error("registry pin `{uri}` is not published, is deprecated, or is not committed in the eval registry")] NotPublished { uri: String },
    #[error("registry pin `{uri}` payload is not a closed canonical value: {message}")] Decode { uri: String, message: String },
    #[error("registry pin `{uri}` payload is not a registry module: {message}")] NotAModule { uri: String, message: String },
    #[error("registry pin `{uri}` import `{import}` {reason}")] Import { uri: String, import: String, reason: &'static str },
    #[error("registry pins contain an import cycle or depend on one: {}", uris.join(", "))] ImportCycle { uris: Vec<String> },
    #[error("registry pin `{uri}` does not elaborate: {message}")] Elaboration { uri: String, message: String },
    #[error("registry pin `{uri}` cannot install by URI: {message}")] NotInstallable { uri: String, message: String },
    #[error("registry pins are already filled")] AlreadyFilled,
}
```

- `thiserror` is already a node dependency [V N/node/Cargo.toml:65].
- Test assertions use the variant or the substrings quoted in §12.

## 11. D1 change (only if the owner approves D1)

In `execute_code`, insert the commit after `pretty_storage` is computed and before `error_str` uses `errors` [V repl_grpc_service.rs:155-174]:
```rust
#[cfg(feature = "mettail-frontend")]
if errors.is_empty() {
    runtime.create_checkpoint().await;
}
```

- The commit comes after the storage print, so the response text stays as it is today [U whether a commit would change the print].
- **Cost.** Each successful request pays for one merkleization [U how much].
- **Rocq.** The wrapper laws still hold. A commit does not change the abstract space, and the model has no notion of durability [V N/formal/rocq/cost_accounted_rho/theories/PreparedProgramAdmission.v:469-503].
- **Language handles.** Installed languages exist only in memory. Handles saved in committed data become `UnknownHandle` after a restart [U].
- **Fixed channels.** If committed REPL state ever disturbs a fixed registry channel, the next `ensure_eval_registry` refuses startup. This fails closed [V classifier f1r3lang.rs:34-57; U whether this can happen].
- Update N/docs/node/f1r3lang-evaluation.md:29-34.

## 12. Tests

### 12.1 Unit tests (N/node/src/rust/runtime/registry_pin.rs, `#[cfg(test)] mod tests`)

Fixtures:
- **Install service:** `LanguageInstallService::new(Arc::new(EmptyRegistrySnapshot), inline_language_install_policy())`.
- **DDL values:**
  - Build `RholangProgramFrontend::new(policy, Arc::new(EmptyFltResolver)).prepare(src, HashMap::new())`, then `par_to_canonical_value(prepared.as_par(), CanonicalValueLimits::default())`.
  - The Regex test uses the same pattern [V repl_grpc_service.rs:794-801].
  - An R test shows that a top-level `import "..." as b Module M { theory b.T() }` parses [V language_install.rs:7410-7427].
- The pure core takes `RhoValue`, so the tests need no RhoValue-to-Par converter. R has none [V, earlier search].

| Test | Assertions |
|---|---|
| `absent_or_blank_pin_setting_has_no_pins` | `None`, `Some("")` and `Some(" \t ")` each give `Ok(RegistryPins::default())`. |
| `pin_setting_keeps_trimmed_exact_uris_in_order` | `" B , A "` gives `uris() == [B, A]`. |
| `valid_pin_uris_are_accepted` | `rho:lib:1.0.0:00:p:1.0.0`, `rho:lib:1.0.0:0a1b:p-q_r.s:10.20.30` and `rho:lib:1.0.0:00:p:1.0.0-rc1` give `Ok`. |
| `invalid_pin_uris_refuse_with_the_offending_uri` | Each input below gives `InvalidPinUri { uri }` with `uri` equal to the input: `…:p:1.*`, `…:p:*`, `…:p:1.0`, `…:p:01.0.0`, `…:p:1.0.0-rc.1`, `rho:serve:1.0.0:00:p:1.0.0`, `rho:registry:1.0.0`, `rho:lib:2.0.0:00:p:1.0.0`, `rho:lib:1.0.0:0A:p:1.0.0`, `rho:lib:1.0.0:0:p:1.0.0`, `rho:lib:1.0.0:zz:p:1.0.0`, `rho:lib:1.0.0:00:p"x:1.0.0`, `rho:lib:1.0.0:00:p:1.0.0:x`, `lib:1.0.0:00:p:1.0.0`, `rho:lib:1.0.0:00::1.0.0`. |
| `empty_duplicate_and_excess_pin_entries_refuse` | `"A,,B"` gives `EmptyPinEntry{index:1}`. `"A,A"` gives `DuplicatePin{uri:A}`. 257 distinct URIs give `TooManyPins{count:257,limit:256}`. 256 URIs give `Ok`. |
| `unfilled_registry_refuses_every_snapshot_query` | `!is_filled()`. All 3 trait methods return `Err` containing "not filled". |
| `fill_program_compiles_and_binds_one_reply_per_uri` | For 1 and for 3 URIs, `CompiledRholangSource::new(fill_program(..), env, ..)` is `Ok`. The text contains each URI once and each `reply_urn(i)` once. |
| `pin_values_orders_imports_independently_of_configuration_order` | `[PAIR, BASE]` gives the same map as `[BASE, PAIR]`. PAIR `dependencies == [CanonicalModuleDependency{reference: Registry(BASE), commitment: base.content_commitment}]`. PAIR `source == ""` and `signatures == Nil`. The module names are `PinBase` and `PinPair`. |
| `pin_values_accepts_published_record_maps` | BASE `record.to_rho_value()`, pinned again, gives an equal `PinnedModule`. |
| `pin_values_refuses_cycles_and_self_imports` | A↔B gives `ImportCycle{uris:[A,B]}`. S imports S gives `ImportCycle{uris:[S]}`. |
| `pin_values_refuses_unconfigured_file_and_relative_imports` | An unconfigured C gives `Import{uri:A, import:C, ..}`. `import "file:base.module" as b` and `import "base" as b` give `Import`. |
| `pin_values_classifies_non_module_payloads` | `Nil` → `NotPublished`. `String` → `NotAModule`. A `Theory T() {..}` DDL → `NotAModule`. A map without `schema` → `NotAModule`. A record map without `exports` → `NotAModule`. |
| `pin_values_refuses_language4_exports_until_registry_projections_exist` | A copy of the Identity-projection module from prepared_route_tests/projection.rs:19-54 [V] gives `NotInstallable` containing "cannot lower" [V message resolve.rs:780-781]. Change this test when F1 is fixed. |
| `pin_values_refuses_stale_dependency_commitments` | Rebuild PAIR through `CanonicalModuleValue` with `dependencies[0].commitment = [0;32]`, then `RegistryModuleRecord::new(..).to_rho_value()`. This gives `NotInstallable`. |
| `filled_registry_answers_exact_uris_and_pinned_payloads_only` | After `set`: the exact URI gives `Some`. `"{BASE} "` and the upper-case URI give `None`. The same payload gives `Ok`. PAIR's payload for BASE gives `Err` containing "differs from its startup pin". Altered signatures give `Err`. An unpinned URI gives `Err` containing "is not a startup-pinned". `lookup_language` gives `Ok(None)`. A second `set` gives `AlreadyFilled`. |

### 12.2 Public-route tests (new prepared_route_tests/registry_pin.rs)

**Constants:**
```rust
const PUBLISHER: &str = "00";
const BASE_URI: &str = "rho:lib:1.0.0:00:pin-base:1.0.0";
const BASE_NEXT_URI: &str = "rho:lib:1.0.0:00:pin-base:1.0.1";
const BASE_WILDCARD_URI: &str = "rho:lib:1.0.0:00:pin-base:1.*";
const PAIR_URI: &str = "rho:lib:1.0.0:00:pin-pair:1.0.0";
const LATE_URI: &str = "rho:lib:1.0.0:00:pin-late:1.0.0";
const OLD_URI: &str = "rho:lib:1.0.0:00:pin-old:1.0.0";
const BAD_URI: &str = "rho:lib:1.0.0:00:pin-bad:1.0.0";
const MISSING_URI: &str = "rho:lib:1.0.0:00:pin-missing:1.0.0";
```

**Module literals:**
```
BASE      Module PinBase { Theory Base() { Types { BaseExpr; } Terms { BaseLiteral . |- "base" : BaseExpr; } } theory Base() }
BASE_NEXT the same, with literal "next"
PAIR      (import "rho:lib:1.0.0:00:pin-base:1.0.0" as base
           Module PinPair { Theory Pair() { Types { PairExpr; } Terms { PairLiteral . |- "pair" : PairExpr; } } theory Pair() theory base.Base() })
LATE      Module PinLate { Theory Late() { Types { LateExpr; } Terms { LateLiteral . |- "late" : LateExpr; } } theory Late() }
OLD       Module PinOld  { Theory Old()  { Types { OldExpr; }  Terms { OldLiteral . |- "old" : OldExpr; } }  theory Old() }
```

Where the forms come from:
- The theory and re-export forms come from R tests [V language_install.rs:7412-7417].
- A `Module` literal as an argument comes from the Regex fixture [V lines 13-14].
- The grammar lists both `DdlModule` and `DdlModuleImported` as `Proc` [V R/languages/src/rholang.rs:2770-2773].
- An `import … Module` literal as an argument is [U]. Keep the parentheses.

**Helpers:**
- `pinned_composition(pins)`: calls `with_registry_pins(RegistryPins::from_uris(..), inline_language_install_policy(), …, 100_000_000)`. The preparation policy is `{max_source_bytes: 1_000_000, max_import_entries: 16, max_import_nodes: 4096, max_import_payload_bytes: 65_536, lowering: NO_DISCHARGE}`, the values of the Regex test [V repl_grpc_service.rs:769-789].
- `pinned_runtime(stores, &mut composition)`: calls `create_runtime_from_kv_store_for_epoch(CostV2, stores.eval_stores(), …, &mut composition.definitions, matcher, ExternalServices::noop())` [V :815-827].
- `pinned_service(stores, pins) -> Result<(ReplGrpcServiceImpl, Arc<PinnedVersionedRegistry>), String>`: runs `ensure_eval_registry`, then `fill_registry_pins`, then `bind_standalone_host`, then `with_f1r3lang` [V order :828-839].
- `publish(stores, commit)`:
  1. Start with no pins and send `publish_source()`.
  2. Assert a clean response.
  3. Assert `pin.publisher == ["00"]`, `pin.inserted == [[true×6]]` and `pin.deprecated == [true]`.
  4. If `commit` is true, call `service.runtime.lock().await.create_checkpoint().await`.
  5. Drop the service.
- **Restarts:** reuse the same `InMemoryStoreManager`, as the existing restart test does [V f1r3lang.rs:386-411]. Drop each service before the next start.
- `assert_clean`: the output contains "Storage Contents", does not contain "Errors received", and does not start with "Error:".

**`publish_source()`** (the key pattern comes from the Regex fixture [V lines 1-12], and `deprecateVersion` from [V VersionedRegistry.rho:158-194]):
```rholang
new getRegistry(`rho:registry:1.0.0`), deployData(`rho:deploy:data`),
    deployerIdOps(`rho:system:deployerId:ops`) in {
  new registryReply, notify, deployReply, keyReply,
      baseDone, nextDone, pairDone, lateDone, oldDone, badDone, oldDeprecated in {
    getRegistry!(*registryReply, *notify) |
    deployData!(*deployReply) |
    for (@_timestamp, @deployerId, @_phlo <- deployReply) {
      deployerIdOps!("pubKeyBytes", deployerId, *keyReply) |
      for (@key <- keyReply) { @"pin.publisher"!(key.bytesToHex()) }
    } |
    for (@registry <- registryReply) {
      @registry!("insertVersion", "lib", "pin-base", "1.0.0", BASE, *baseDone) |
      @registry!("insertVersion", "lib", "pin-base", "1.0.1", BASE_NEXT, *nextDone) |
      @registry!("insertVersion", "lib", "pin-pair", "1.0.0", PAIR, *pairDone) |
      @registry!("insertVersion", "lib", "pin-late", "1.0.0", LATE, *lateDone) |
      @registry!("insertVersion", "lib", "pin-old", "1.0.0", OLD, *oldDone) |
      @registry!("insertVersion", "lib", "pin-bad", "1.0.0", "not a module", *badDone) |
      for (@base <- baseDone; @next <- nextDone; @pair <- pairDone;
           @late <- lateDone; @old <- oldDone; @bad <- badDone) {
        @"pin.inserted"!([base, next, pair, late, old, bad]) |
        @registry!("deprecateVersion", "lib", "pin-old", "1.0.0", *oldDeprecated)
      } |
      for (@deprecated <- oldDeprecated) { @"pin.deprecated"!(deprecated) }
    }
  }
}
```

**`install_source()`.** The reference shape comes from [V language_install.rs:3985-4002], the reply keys from [V :4087-4098], the parse status from [V :4025-4043], and the handle pattern from [V R/demos/mettail-registry-modules/registry-modules.rho:4-30; projection.rs:79-90].
- It sends 5 by-URI installs: BASE, PAIR, LATE, BASE_NEXT and BASE_WILDCARD. Each uses `install!({"mettail": "mettail-registry-module-ref/1", "uri": "<uri>"}, *reply)`.
- It sends 2 inline installs:
  - `install!((import "BASE_URI" as base Module PinInline { theory base.Base() }), *inline)`
  - `install!((import "LATE_URI" as late Module PinLateImport { theory late.Late() }), *unpinnedImport)`
- On success, it writes `reply.get("ok").get("module")` to `pin.<x>.module`. It then calls `parse!(["mettail-language-parse/1", reply.get("ok").get("exports_by_name").get("<Export>"), "<text>", "<Category>", *parsed])` and writes `result.get("ok").get("status")` to `pin.<x>.parse`.
- The parses are:
  - "base"/BaseExpr through BASE's `Base`;
  - "pair"/PairExpr through PAIR's `Pair`;
  - "base"/BaseExpr through PAIR's `Base`, written to `pin.pair.base.parse`;
  - "base"/BaseExpr through PinInline's `Base`.
- For the expected failures, it writes `reply.get("error").get("code")` to `pin.late.code`, `pin.next.code`, `pin.wildcard.code` and `pin.unpinned-import.code`.

**Tests:**

| # | Test | Steps and assertions |
|---|---|---|
| 1 | `published_modules_pin_at_restart_and_install_by_uri` | 1. `publish(commit: true)`. 2. Start with `[PAIR_URI, BASE_URI]` (reversed order). 3. Assert that PAIR `dependencies` hold BASE's `content_commitment()` and that PAIR `source == ""`. 4. Send `install_source()` and assert a clean response. 5. Assert the modules `PinBase`, `PinPair` and `PinInline`. 6. Assert that all 4 parse statuses are `"accepted"`. 7. Assert that `pin.late.code`, `pin.next.code` and `pin.wildcard.code` are `"RegistryModuleNotFound"`. 8. Assert that `pin.unpinned-import.code` is `"InvalidSurfaceDdl"`. |
| 2 | `startup_refuses_missing_deprecated_non_module_and_unconfigured_import_pins` | 1. `publish(commit: true)`. 2. Start with no pins and record `get_root()`. 3. Each start below refuses, with the URI and the phrase in the error: `[MISSING_URI]` "is not published", `[OLD_URI]` "is not published", `[BAD_URI]` "is not a registry module", `[PAIR_URI]` "is not configured". 4. `[BASE_URI]` then starts, and `get_root()` equals the recorded root. |
| 3 | `registry_pin_fill_leaves_the_eval_rspace_unchanged` | 1. `publish(commit: true)`. 2. Build the composition and runtime by hand, then run `ensure_eval_registry`. 3. Record `get_root()` and `storage_printer::pretty_print(&runtime)`. 4. Fill `[BASE_URI, PAIR_URI]`. 5. Assert that both recorded values are unchanged [U for print order]. 6. A second fill gives an error containing "already filled". |
| 4 | `pinned_snapshot_refuses_differing_payloads_and_unpinned_uris` | The installer reads only from the snapshot, so `eval` cannot present a different payload. These calls go to the trait directly. Start with `[BASE_URI, PAIR_URI]`, then: the BASE payload gives `Ok`. The PAIR payload presented for BASE gives `Err` containing "differs from its startup pin". `RhoValue::String("forged")` as signatures gives `Err`. `LATE_URI` gives `Err` containing "is not a startup-pinned". `lookup_module` of LATE, BASE_NEXT and `"{BASE_URI} "` gives `Ok(None)`. `matches!(lookup_language("Base"), Ok(None))` holds. |
| 5 | D1: `successful_public_request_is_durable_for_startup_pins`; D2: `uncommitted_publication_is_invisible_to_startup_pins` | `publish(commit: false)`, drop the service, then start with `[BASE_URI]`. Under D1 the start gives `Ok`. Under D2 it gives `Err` containing "is not published". |
| 6 | `startup_pin_is_constant_under_later_registry_operations` | See §12.3. |

For refused starts, use `match` rather than `expect_err`, because `ReplGrpcServiceImpl` may not implement `Debug` [U].

### 12.3 Regression property (in the same module)
```rust
#[derive(Clone, Debug)]
enum RegistryOperation {
    PublishBaseVersion { minor: u8, patch: u8 },
    RepublishPinnedBase,
    PublishUnpinned { project: &'static str },
    DeprecatePinnedBase,
    ApprovePinnedBase,
}
fn registry_operation() -> impl Strategy<Value = RegistryOperation> {
    prop_oneof![
        (1u8..=3, 0u8..=3).prop_map(|(minor, patch)| RegistryOperation::PublishBaseVersion { minor, patch }),
        Just(RegistryOperation::RepublishPinnedBase),
        prop::sample::select(vec!["pin-late", "pin-other"]).prop_map(|project| RegistryOperation::PublishUnpinned { project }),
        Just(RegistryOperation::DeprecatePinnedBase),
        Just(RegistryOperation::ApprovePinnedBase),
    ]
}
```

**What each operation sends.** `source()` makes 1 REPL program for each operation:
- `PublishBaseVersion`: inserts `pin-base` version `1.{minor}.{patch}`, with literal `v{minor}{patch}`.
- `RepublishPinnedBase`: inserts `pin-base` version `1.0.0` again, with literal `forged`. The registry returns `false` [V VersionedRegistry.rho:142-145].
- `PublishUnpinned`: inserts the project at `1.0.0`.
- `DeprecatePinnedBase` / `ApprovePinnedBase`: deprecate or approve `pin-base` `1.0.0` [V :158-222].

**Test body.**
- Make it a `#[test]` that builds a multi-thread Tokio runtime with `enable_all`.
- **Fixture:** `publish(commit: true)`, start with `[BASE_URI]`, then record `root`, BASE's record and BASE's payload.
- **Runner:** `TestRunner::new(Config { cases: 12, failure_persistence: None, ..Config::default() })` over `prop::collection::vec(registry_operation(), 1..=4)`.
- **For each case:**
  1. Call `reset(&root)` on the service runtime. `reset` rebuilds the hot store from that root [V N/rspace++/src/rspace/rspace/ispace_impl.rs:144-162]. So every case starts from the same state, and shrinking is deterministic.
  2. Send the operations and assert a clean response for each.
  3. Assert `lookup_module(BASE_URI) == Ok(Some(base))`.
  4. Assert that this trust table is unchanged:
     - (BASE, payload, Nil): `Ok`
     - (BASE, b"altered", Nil): `Err`
     - (BASE, payload, String("forged")): `Err`
     - (LATE, payload, Nil): `Err`
  5. Assert that LATE, BASE_NEXT and `…:pin-base:1.1.0` give `Ok(None)`.
  6. Install `BASE_URI` by URI, parse "base"/BaseExpr, and assert `pin.base.parse == ["accepted"]`. This must also hold after `DeprecatePinnedBase`. That is the regression that the pin prevents.
- **End:** `runner.run(..).expect("startup pins stay constant under later registry operations")`.

## 13. Documentation (N/docs/node/f1r3lang-evaluation.md)

- **Host policy (:36-47).** The text says that every setting is required [V :38-39]. Add `F1R3LANG_REGISTRY_PINS` as an optional setting, with its format, the checks and the placeholder key `00`.
- **New section after :125-159, "Registry startup pins".** Describe the fill, the revert, the refusals, the snapshot rules, the D1 or D2 durability text, and the language/4 limit.
- **Deliberate boundaries (:161-167).** Replace "still receives an empty immutable RegistrySnapshot". State that trust means equality against the startup pin and is not a signature check.
- **Inventory (:177-188).** Add a row: "Registry pin fill: a node-generated trusted program, compiled by the legacy compiler under a reverted soft checkpoint. It is not admitted application source."
- Write `[WORKSPACE_ROOT]` instead of absolute paths. Use ASD-STE100 prose, as the N CLAUDE.md requires [V].

## 14. Do-not-build list

- Do not read the private `_versionedRegistryStore` channel. The fill uses only the public `lookupVersion` [V VersionedRegistry.rho:236].
- Do not change VersionedRegistry.rho.
- Add no signature scheme and no record wire. Use only `mettail-registry-module/1` [V registry.rs:23] and `mettail-ddl-ast/2` [V wire.rs:22].
- Add no filesystem loader. `File` references are refused (§7).
- Add no evaluation inside `install!`. The only evaluation runs at startup.
- Take no rights from a record. Only the host policy grants rights [V f1r3lang.rs:202-209].
- Add no list or enumeration operation on the Registry.
- Do not accept a bare `module/1` payload. It gives `NotAModule`. Add it later only if someone requests it.

## 15. Risks

1. **F1 (R side).** Language/4 entries are refused at startup, so the Regex application cannot use a pin. A separate R leaf must make the Registry graph check aware of projections [U which fix is best]. Two options:
   - (a) Give `Program::load` an optional host signature, so that it lowers language/4 exports with the projected lowering.
   - (b) In the RegistryModule arm, check the graph only by commitments and leave the semantics to `install_candidate_set`.
2. **F2.** Without D1, production pins find nothing.
3. **[U] Argument-position parse.** `import … Module` might not parse as an argument. The unit tests still cover imports. If it fails, record a frontend defect.
4. **[U] Duplicate `Base` installs.** PinBase, PinPair and PinInline all install the identical `Base` language, which must deduplicate. The table accepts an identical entry [V R/grammar-core/src/installed.rs:2491-2513]. Fallback: drop `theory base.Base()` from PinPair. The import alone still creates the dependency [V resolve.rs:1564-1589].
5. **Shared REPL key `00`.** Every REPL client shares the key `00`. An exact URI therefore does not bind content across fresh eval stores. The first publication of a version wins, because a second insert returns false [V VersionedRegistry.rho:132-145]. Casper signer checks (M2) close this. Until then, operators must restrict REPL access.
6. **Deprecation stops the next start.** Deprecating a pinned entry makes the next start refuse with `NotPublished`. This is intended. Document it.
7. **Elaborator version.** Records derived from DDL depend on the elaborator version, so a MeTTaIL upgrade can change their commitments [U]. Startup recomputes them, so one process is always consistent.
8. **Startup time.** It grows with the pins: 1 evaluation, plus 1 elaboration and 1 graph check for each entry, up to 256 entries.
9. **Lock refresh.** Cargo.lock must be refreshed before `--locked` builds work.
10. **[U] Test duration.** The property test sends up to 60 REPL requests.
11. **D1 effects.** See §11.

## 16. Estimate and order

**Order:**
1. Cargo and mod.rs.
2. Configuration with its unit tests.
3. The pure core (`classify`, `dependency_uris`, elaboration, `admit`) with its unit tests.
4. The fill and the snapshot implementation.
5. Composition and setup.
6. Public-route tests and the property test.
7. D1, if it is approved.
8. Documentation.

**Effort:**

| Part | Size | Time |
|---|---|---|
| registry_pin.rs with unit tests | about 750 lines | 1.5 days |
| Composition, setup and build | — | 0.25 day |
| Public-route tests and property, including the [U] items | about 450 lines | 1 day |
| Documentation | — | 0.25 day |
| D1 with its test and doc change | — | 0.5 day |
| **Total** | | **about 3 engineer-days, or 3.5 with D1** |

The F1 fix in R is a separate leaf and is not in this estimate.

### Critical Files for Implementation
- [WORKSPACE_ROOT]/f1r3node-rust-f1r3lang/node/src/rust/runtime/registry_pin.rs (new)
- [WORKSPACE_ROOT]/f1r3node-rust-f1r3lang/node/src/rust/runtime/f1r3lang.rs
- [WORKSPACE_ROOT]/f1r3node-rust-f1r3lang/node/src/rust/runtime/setup.rs
- [WORKSPACE_ROOT]/f1r3node-rust-f1r3lang/node/src/rust/api/repl_grpc_service/prepared_route_tests/registry_pin.rs (new; register it in repl_grpc_service.rs)
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/rholang-runtime/src/language_install.rs (reference: `RegistrySnapshot`, the RegistryModule arm, error codes)
