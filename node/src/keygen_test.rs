use std::collections::HashSet;

use clap::Parser;
use colored::ColoredString;

use super::*;

struct TestConsole;

impl ConsoleIO for TestConsole {
    fn read_line(&mut self) -> Result<String> { Ok(String::new()) }

    fn read_password(&mut self, _prompt: &str) -> Result<String> { Ok("test-password".to_string()) }

    fn println_str(&mut self, _text: &str) -> Result<()> { Ok(()) }

    fn println_colored(&mut self, _text: &ColoredString) -> Result<()> { Ok(()) }

    fn update_completion(&mut self, _history: &HashSet<String>) -> Result<()> { Ok(()) }

    fn close(&mut self) -> Result<()> { Ok(()) }
}

#[test]
fn generate_key_writes_f1r3fly_named_files_not_legacy_rnode_names() {
    let dir = std::env::temp_dir()
        .join("f1r3fly-generate-key-test")
        .join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir_all(&dir).expect("create test dir");

    generate_key(&dir, &mut TestConsole).expect("generate_key should succeed");

    assert!(dir.join("f1r3fly.key").exists());
    assert!(dir.join("f1r3fly.pub.pem").exists());
    assert!(dir.join("f1r3fly.pub.hex").exists());
    assert!(!dir.join("rnode.key").exists());
    assert!(!dir.join("rnode.pub.pem").exists());
    assert!(!dir.join("rnode.pub.hex").exists());

    std::fs::remove_dir_all(&dir).expect("clean up test dir");
}

#[test]
fn keygen_succeeds_without_a_reachable_node() -> Result<()> {
    let path = std::env::temp_dir().join(format!("f1r3-keygen-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&path)?;
    let options = Options::try_parse_from([
        "node",
        "--grpc-host",
        "127.0.0.1",
        "--grpc-port",
        "0",
        "keygen",
        path.to_str()
            .ok_or_else(|| eyre::eyre!("Invalid temporary path"))?,
    ])?;
    let rt = Builder::new_current_thread().enable_all().build()?;

    let result = run_cli(options, &rt, &mut TestConsole);
    let keys_exist = ["f1r3fly.key", "f1r3fly.pub.pem", "f1r3fly.pub.hex"]
        .iter()
        .all(|name| path.join(name).is_file());
    std::fs::remove_dir_all(&path)?;

    result?;
    assert!(keys_exist);
    Ok(())
}

struct RecordingConsole {
    lines: Vec<String>,
    passwords: Vec<String>,
}

impl RecordingConsole {
    fn new() -> Self {
        RecordingConsole {
            lines: Vec::new(),
            passwords: Vec::new(),
        }
    }

    fn with_passwords(passwords: &[&str]) -> Self {
        RecordingConsole {
            lines: Vec::new(),
            passwords: passwords
                .iter()
                .rev()
                .map(|text| text.to_string())
                .collect(),
        }
    }
}

impl ConsoleIO for RecordingConsole {
    fn read_line(&mut self) -> Result<String> { Ok(String::new()) }

    fn read_password(&mut self, _prompt: &str) -> Result<String> {
        Ok(self
            .passwords
            .pop()
            .unwrap_or_else(|| "test-password".to_string()))
    }

    fn println_str(&mut self, text: &str) -> Result<()> {
        self.lines.push(text.to_string());
        Ok(())
    }

    fn println_colored(&mut self, _text: &ColoredString) -> Result<()> { Ok(()) }

    fn update_completion(&mut self, _history: &HashSet<String>) -> Result<()> { Ok(()) }

    fn close(&mut self) -> Result<()> { Ok(()) }
}

fn file_names(dir: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .expect("read test dir")
        .map(|entry| {
            entry
                .expect("read dir entry")
                .file_name()
                .to_string_lossy()
                .to_string()
        })
        .collect();
    names.sort();
    names
}

fn file_contents(dir: &std::path::Path) -> Vec<(String, Vec<u8>)> {
    file_names(dir)
        .into_iter()
        .map(|name| {
            let bytes = std::fs::read(dir.join(&name)).expect("read test file");
            (name, bytes)
        })
        .collect()
}

#[test]
fn keygen_without_a_suite_writes_the_same_three_files() {
    let dir = tempfile::tempdir().expect("create test dir");

    generate_key(&dir.path().to_path_buf(), &mut TestConsole).expect("generate_key succeeds");

    assert_eq!(file_names(dir.path()), vec![
        "f1r3fly.key".to_string(),
        "f1r3fly.pub.hex".to_string(),
        "f1r3fly.pub.pem".to_string(),
    ]);
    let key = std::fs::read_to_string(dir.path().join("f1r3fly.key")).expect("read key file");
    assert!(key.starts_with("-----BEGIN ENCRYPTED PRIVATE KEY-----\n"));
    let pem = std::fs::read_to_string(dir.path().join("f1r3fly.pub.pem")).expect("read pem file");
    assert!(pem.starts_with("-----BEGIN PUBLIC KEY-----\n"));
    let hex_text =
        std::fs::read_to_string(dir.path().join("f1r3fly.pub.hex")).expect("read hex file");
    assert_eq!(hex_text.len(), 131);
    assert!(hex_text.ends_with('\n'));
    assert_eq!(hex_text.trim_end().to_uppercase(), hex_text.trim_end());
}

#[test]
fn keygen_with_a_suite_writes_an_owner_only_key_file_for_each_scheme_and_the_bonds_line() {
    use crypto::rust::suite::context::SuiteCrypto;
    use crypto::rust::suite::ids::SuiteId;
    use crypto::rust::suite::key_set::read_private_key_set;
    use crypto::rust::suite::registry::suite;

    for id in SuiteId::ALL {
        let dir = tempfile::tempdir().expect("create test dir");
        let path = dir.path().to_path_buf();
        let mut console = RecordingConsole::new();

        generate_key_set(&path, id.name(), Some(100), &mut console).expect("keygen succeeds");

        let names: Vec<&str> = suite(*id)
            .signatures
            .iter()
            .map(|scheme| scheme.name())
            .collect();
        let mut expected: Vec<String> = vec!["f1r3fly.bond".to_string()];
        for name in &names {
            expected.push(format!("f1r3fly.{name}.key"));
            expected.push(format!("f1r3fly.{name}.pub.hex"));
        }
        expected.sort();
        assert_eq!(file_names(&path), expected, "{id}");

        let key_paths: Vec<PathBuf> = names
            .iter()
            .map(|name| path.join(format!("f1r3fly.{name}.key")))
            .collect();
        #[cfg(unix)]
        for key_path in &key_paths {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(key_path)
                .expect("read key file metadata")
                .permissions()
                .mode()
                & 0o7777;
            assert_eq!(mode, 0o600, "{}", key_path.display());
        }

        let keys = read_private_key_set(*id, DEFAULT_BACKEND, &key_paths, "test-password")
            .expect("the key set is read with the password");
        let public_keys = SuiteCrypto::new(*id, DEFAULT_BACKEND)
            .expect("the suite is available")
            .to_public(&keys)
            .expect("the public keys are derived");
        let public_text: Vec<String> = public_keys
            .iter()
            .map(|key| hex::encode_upper(&key.bytes))
            .collect();
        for (name, text) in names.iter().zip(&public_text) {
            let written = std::fs::read_to_string(path.join(format!("f1r3fly.{name}.pub.hex")))
                .expect("read public key file");
            assert_eq!(written, format!("{text}\n"), "{id} {name}");
        }

        let bond = std::fs::read_to_string(path.join("f1r3fly.bond")).expect("read bond file");
        assert_eq!(bond, format!("{} 100\n", public_text.join(":")), "{id}");
        assert_eq!(bond.matches(':').count(), names.len() - 1, "{id}");

        let report = console.lines.join("\n");
        let listed: Vec<String> = key_paths
            .iter()
            .map(|key_path| {
                format!(
                    "\"{}\"",
                    key_path.canonicalize().expect("canonical path").display()
                )
            })
            .collect();
        assert!(
            report.ends_with(&format!("validator-key-paths = [{}]", listed.join(", "))),
            "{report}"
        );
        assert!(!report.contains("test-password"));
        for key in &keys {
            assert!(!report.to_lowercase().contains(&hex::encode(&key.bytes)));
        }
    }
}

#[test]
fn keygen_with_a_suite_and_no_stake_writes_a_placeholder_in_the_bonds_line() {
    let dir = tempfile::tempdir().expect("create test dir");
    let path = dir.path().to_path_buf();

    generate_key_set(&path, "hybrid-1", None, &mut TestConsole).expect("keygen succeeds");

    let bond = std::fs::read_to_string(path.join("f1r3fly.bond")).expect("read bond file");
    assert!(bond.ends_with(" <stake>\n"), "{bond}");
    let keys = bond.trim_end_matches(" <stake>\n");
    let parts: Vec<&str> = keys.split(':').collect();
    assert_eq!(parts.len(), 2);
    assert_eq!(parts[0].len(), 130);
    assert_eq!(parts[1].len(), 5184);
    assert!(parts
        .iter()
        .all(|part| part.chars().all(|c| c.is_ascii_hexdigit())));
}

#[test]
fn a_second_keygen_with_a_suite_in_the_same_directory_is_refused_and_changes_no_file() {
    let dir = tempfile::tempdir().expect("create test dir");
    let path = dir.path().to_path_buf();
    generate_key_set(&path, "hybrid-1", Some(5), &mut TestConsole).expect("keygen succeeds");
    let before = file_contents(&path);

    let mut console = RecordingConsole::new();
    let second = generate_key_set(&path, "hybrid-1", Some(5), &mut console);
    assert!(second.is_err());
    assert!(second
        .unwrap_err()
        .to_string()
        .contains("exists and is not replaced"));
    assert_eq!(file_contents(&path), before);

    let other_suite = generate_key_set(&path, "pq-1", None, &mut console);
    assert!(other_suite.is_err());
    assert_eq!(file_contents(&path), before);

    for name in ["f1r3fly.bond", "f1r3fly.secp256k1.pub.hex"] {
        let only = tempfile::tempdir().expect("create test dir");
        std::fs::write(only.path().join(name), b"earlier content").expect("write earlier file");
        let refused = generate_key_set(
            &only.path().to_path_buf(),
            "hybrid-1",
            None,
            &mut RecordingConsole::new(),
        );
        assert!(refused.is_err(), "{name}");
        assert_eq!(file_names(only.path()), vec![name.to_string()]);
        assert_eq!(
            std::fs::read(only.path().join(name)).expect("read earlier file"),
            b"earlier content"
        );
    }
}

#[test]
fn keygen_with_a_suite_refuses_an_unknown_suite_and_a_stake_of_zero() {
    let dir = tempfile::tempdir().expect("create test dir");
    let path = dir.path().to_path_buf();

    let unknown = generate_key_set(&path, "pq-2", None, &mut TestConsole);
    assert_eq!(unknown.unwrap_err().to_string(), "unknown suite: pq-2");
    let zero = generate_key_set(&path, "hybrid-1", Some(0), &mut TestConsole);
    assert!(zero.is_err());
    assert!(file_names(&path).is_empty());
}

#[test]
fn keygen_with_a_suite_asks_again_when_the_passwords_differ_or_are_empty() {
    let dir = tempfile::tempdir().expect("create test dir");
    let path = dir.path().to_path_buf();
    let mut console =
        RecordingConsole::with_passwords(&["first", "second", "", "", "third", "third"]);

    generate_key_set(&path, "pq-1", None, &mut console).expect("keygen succeeds");

    assert_eq!(console.lines[0], "Passwords do not match. Try again:");
    assert_eq!(console.lines[1], "Password is empty. Try again:");
    let keys = crypto::rust::suite::key_set::read_private_key_set(
        crypto::rust::suite::ids::SuiteId::Pq1,
        DEFAULT_BACKEND,
        &[path.join("f1r3fly.ml-dsa-87.key")],
        "third",
    );
    assert!(keys.is_ok());
}

#[test]
fn the_keygen_command_line_takes_a_suite_and_a_stake() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir
        .path()
        .to_str()
        .ok_or_else(|| eyre::eyre!("Invalid temporary path"))?;
    let options = Options::try_parse_from([
        "node", "keygen", "--suite", "hybrid-1", "--stake", "7", path,
    ])?;
    let rt = Builder::new_current_thread().enable_all().build()?;

    run_cli(options, &rt, &mut TestConsole)?;

    let bond = std::fs::read_to_string(dir.path().join("f1r3fly.bond"))?;
    assert!(bond.ends_with(" 7\n"));
    assert!(dir.path().join("f1r3fly.secp256k1.key").is_file());
    assert!(dir.path().join("f1r3fly.ml-dsa-87.key").is_file());
    assert!(!dir.path().join("f1r3fly.key").exists());

    let stake_alone = Options::try_parse_from(["node", "keygen", "--stake", "7", path]);
    assert!(stake_alone.is_err());
    Ok(())
}
