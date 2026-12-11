//! The child processes of the P9 suites (P9 design v2, section 3, amendment A13).
//!
//! A test binary starts itself again with `current_exe()` and a role variable, and each child
//! runs one role in a fresh process. A child keeps its store in a run directory under
//! `RRS_SCRATCH`, or under `target/verification/reified-rspaces/scratch`, and never in the
//! RAM-backed temporary directory of the host. Each child writes one record for each deploy, and
//! the parent certifies the records of its children, as a validator in another process does.
//!
//! The role of a child names its step and its racing runtime (`role_runtime`, decision 111).
//! The parent keeps the standard output of each child, so no test-harness line of a child
//! reaches the output of the parent. It shows the standard error of a child that fails.
//!
//! The P7 restart suite keeps its own copy of these helpers (`reified_restart_rehydrate.rs`).

use std::path::{Path, PathBuf};

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;

use super::certify::{decode_log, encode_log, Chain, Played};
use super::session::Injections;

/// The variable that names the scratch root of the verification jobs.
const SCRATCH: &str = "RRS_SCRATCH";

/// The scratch root: `RRS_SCRATCH`, or the scratch directory of the verification scripts.
pub fn scratch_root() -> PathBuf {
    match std::env::var_os(SCRATCH) {
        Some(root) => PathBuf::from(root),
        None => Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../target/verification/reified-rspaces/scratch"),
    }
}

/// A fresh run directory `p9-{name}-{pid}` under the scratch root.
pub fn run_directory(name: &str) -> PathBuf {
    let directory = scratch_root().join(format!("p9-{name}-{}", std::process::id()));
    if directory.exists() {
        std::fs::remove_dir_all(&directory).expect("remove an old run directory");
    }
    std::fs::create_dir_all(&directory).expect("create the run directory");
    directory
}

/// The variables that tell a child its role and its run directory.
pub struct Child<'a> {
    /// The name of the test function that the child runs.
    pub test: &'a str,
    /// The variable of the role.
    pub role_variable: &'a str,
    /// The variable of the run directory.
    pub directory_variable: &'a str,
}

impl Child<'_> {
    /// The role of this process, with its run directory, when it is a child.
    pub fn role(&self) -> Option<(String, PathBuf)> {
        let role = std::env::var(self.role_variable).ok()?;
        let directory = std::env::var_os(self.directory_variable)
            .map(PathBuf::from)
            .expect("a child knows its run directory");
        Some((role, directory))
    }

    /// Runs the role `role` in a child process over `directory`, and checks that it succeeds.
    pub async fn spawn(&self, role: &str, directory: &Path) {
        let output = tokio::process::Command::new(
            std::env::current_exe().expect("the path of the test binary"),
        )
        .args([self.test, "--exact", "--nocapture", "--test-threads", "1"])
        .env(self.role_variable, role)
        .env(self.directory_variable, directory)
        .output()
        .await
        .expect("run the child process");
        assert!(
            output.status.success(),
            "the {role} child failed:\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

/// Added by decision 111: the step and the racing runtime of the role `{step}-{workers}` of a
/// child process.
pub fn role_runtime(role: &str) -> (&str, usize) {
    let (step, workers) = role
        .rsplit_once('-')
        .expect("a role names its step and its racing runtime");
    (
        step,
        workers
            .parse()
            .expect("the racing runtime of a role is a worker count"),
    )
}

/// The record of one deploy that a process writes for the parent or for the next process.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeployRecord {
    /// The label of the deploy, which seeds its random state.
    pub label: String,
    /// The term of the deploy.
    pub term: String,
    /// The root of its pre-state.
    pub pre_root: Vec<u8>,
    /// The root of its post-state.
    pub post_root: Vec<u8>,
    /// The values on the public output channel after the deploy, as Debug forms.
    pub outputs: Vec<String>,
    /// The cost of play.
    pub cost: i64,
    /// The bytes of the event log (`encode_log`).
    pub log: Vec<u8>,
}

/// The fields of a [`DeployRecord`] in its order, as bincode encodes them.
type RecordFields = (String, String, Vec<u8>, Vec<u8>, Vec<String>, i64, Vec<u8>);

impl DeployRecord {
    fn fields(&self) -> RecordFields {
        (
            self.label.clone(),
            self.term.clone(),
            self.pre_root.clone(),
            self.post_root.clone(),
            self.outputs.clone(),
            self.cost,
            self.log.clone(),
        )
    }

    fn of_fields(fields: RecordFields) -> Self {
        let (label, term, pre_root, post_root, outputs, cost, log) = fields;
        Self {
            label,
            term,
            pre_root,
            post_root,
            outputs,
            cost,
            log,
        }
    }

    /// The root of the post-state.
    pub fn post(&self) -> Blake2b256Hash { Blake2b256Hash::from_bytes(self.post_root.clone()) }

    /// The root of the pre-state.
    pub fn pre(&self) -> Blake2b256Hash { Blake2b256Hash::from_bytes(self.pre_root.clone()) }
}

/// Writes `records` to the file `records-{name}` of `directory`.
pub fn write_records(directory: &Path, name: &str, records: &[DeployRecord]) {
    let fields: Vec<RecordFields> = records.iter().map(DeployRecord::fields).collect();
    std::fs::write(
        directory.join(format!("records-{name}")),
        bincode::serialize(&fields).expect("serialize the records"),
    )
    .expect("write the records");
}

/// Reads the records that [`write_records`] wrote.
pub fn read_records(directory: &Path, name: &str) -> Vec<DeployRecord> {
    let bytes = std::fs::read(directory.join(format!("records-{name}"))).expect("read the records");
    let fields: Vec<RecordFields> = bincode::deserialize(&bytes).expect("decode the records");
    fields.into_iter().map(DeployRecord::of_fields).collect()
}

/// Plays `term` on `chain` with the random state of `label` and the phlo limit `limit`, checks
/// that it has no error and that the sweep leaves no volatile record, and returns the play and
/// its record. The play is not certified: a validator certifies each deploy once (amendment
/// A16).
pub async fn play_recorded(
    chain: &mut Chain,
    term: &str,
    label: &str,
    limit: u64,
) -> (Played, DeployRecord) {
    let pre_root = chain.history().root();
    let played = chain.play_with(term, label, limit, Injections::new()).await;
    assert!(
        played.result.errors.is_empty(),
        "{label}: the deploy fails: {:?}",
        played.result.errors
    );
    assert!(
        played.residue.is_empty(),
        "{label}: the sweep leaves no volatile record: {:?}",
        played.residue
    );
    let record = record_of(&played, term, label, &pre_root);
    (played, record)
}

/// The record of the deploy `term` with the label `label`, played as `played` from `pre_root`.
fn record_of(played: &Played, term: &str, label: &str, pre_root: &Blake2b256Hash) -> DeployRecord {
    DeployRecord {
        label: label.to_string(),
        term: term.to_string(),
        pre_root: pre_root.bytes(),
        post_root: played.root.bytes(),
        outputs: played.outputs.clone(),
        cost: played.result.cost.value,
        log: encode_log(&played.log),
    }
}

/// Certifies the deploy of `record` from its pre-state in the store of `chain`, as a validator
/// does: rigged replay against the event log of the record. The certification must reach the
/// post-state root of play with the cost of play.
pub async fn certify_record(chain: &mut Chain, record: &DeployRecord, limit: u64) {
    let label = &record.label;
    chain.reset(&record.pre()).await;
    let certification = chain
        .validator()
        .certify(
            &record.pre(),
            decode_log(&record.log),
            &record.term,
            limit,
            Blake2b512Random::create_from_bytes(label.as_bytes()),
            Injections::new(),
        )
        .await;
    let evaluation = certification
        .evaluation
        .as_ref()
        .unwrap_or_else(|error| panic!("{label}: replay evaluates with an error: {error:?}"));
    assert!(
        evaluation.errors.is_empty(),
        "{label}: replay fails: {:?}",
        evaluation.errors
    );
    assert_eq!(
        certification.complete,
        Ok(()),
        "{label}: replay uses each COMM event of the log"
    );
    assert_eq!(
        evaluation.cost.value, record.cost,
        "{label}: replay costs the phlo of play"
    );
    assert_eq!(
        certification.root.as_ref(),
        Ok(&record.post()),
        "{label}: replay reaches the post-state root of play"
    );
}
