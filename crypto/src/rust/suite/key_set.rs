use std::path::Path;

use thiserror::Error;

use super::context::SuiteCrypto;
use super::error::SuiteError;
use super::ids::{BackendId, SchemeId, SuiteId};
use super::key_file::{create_private_key_file, read_private_key_file, KeyFileError};
use super::registry::suite as suite_entry;
use crate::rust::private_key::PrivateKey;
use crate::rust::public_key::PublicKey;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum KeySetError {
    #[error("the password is empty")]
    EmptyPassword,
    #[error("the path at position {index} is given two times")]
    DuplicatePath { index: usize },
    #[error("the {scheme} key file at position {index}, {path}: {reason}")]
    File {
        index: usize,
        scheme: SchemeId,
        path: String,
        reason: KeyFileError,
    },
}

fn refused(reason: KeySetError) -> SuiteError { SuiteError::KeySet { reason } }

fn at_position(index: usize, path: &Path) -> impl Fn(SuiteError) -> SuiteError + '_ {
    move |error| match error {
        SuiteError::KeyFile { scheme, reason } => refused(KeySetError::File {
            index,
            scheme,
            path: path.display().to_string(),
            reason,
        }),
        other => other,
    }
}

fn checked<P: AsRef<Path>>(
    suite: SuiteId,
    backend: BackendId,
    paths: &[P],
    password: &str,
) -> Result<SuiteCrypto, SuiteError> {
    let expected = suite_entry(suite).signatures.len();
    if paths.len() != expected {
        return Err(SuiteError::KeyCount {
            suite,
            expected,
            actual: paths.len(),
        });
    }
    if password.is_empty() {
        return Err(refused(KeySetError::EmptyPassword));
    }
    for (index, path) in paths.iter().enumerate() {
        if paths[..index]
            .iter()
            .any(|earlier| earlier.as_ref() == path.as_ref())
        {
            return Err(refused(KeySetError::DuplicatePath { index }));
        }
    }
    SuiteCrypto::new(suite, backend)
}

pub fn read_private_key_set<P: AsRef<Path>>(
    suite: SuiteId,
    backend: BackendId,
    paths: &[P],
    password: &str,
) -> Result<Vec<PrivateKey>, SuiteError> {
    let crypto = checked(suite, backend, paths, password)?;
    crypto
        .schemes()
        .iter()
        .zip(paths)
        .enumerate()
        .map(|(index, (scheme, path))| {
            read_private_key_file(path.as_ref(), backend, scheme.id(), password)
                .map_err(at_position(index, path.as_ref()))
        })
        .collect()
}

pub fn write_private_key_set<P: AsRef<Path>>(
    suite: SuiteId,
    backend: BackendId,
    paths: &[P],
    password: &str,
) -> Result<Vec<PublicKey>, SuiteError> {
    let crypto = checked(suite, backend, paths, password)?;
    for (index, (scheme, path)) in crypto.schemes().iter().zip(paths).enumerate() {
        if path.as_ref().symlink_metadata().is_ok() {
            return Err(refused(KeySetError::File {
                index,
                scheme: scheme.id(),
                path: path.as_ref().display().to_string(),
                reason: KeyFileError::AlreadyExists,
            }));
        }
    }
    let pair = crypto.generate()?;
    for (index, ((scheme, path), key)) in crypto
        .schemes()
        .iter()
        .zip(paths)
        .zip(&pair.secret)
        .enumerate()
    {
        let written = create_private_key_file(path.as_ref(), backend, scheme.id(), key, password);
        if let Err(error) = written {
            let created_here = match &error {
                SuiteError::KeyFile {
                    reason: KeyFileError::AlreadyExists,
                    ..
                } => index,
                _ => index + 1,
            };
            for created in &paths[..created_here] {
                let _ = std::fs::remove_file(created.as_ref());
            }
            return Err(at_position(index, path.as_ref())(error));
        }
    }
    Ok(pair.public)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    const PASSWORD: &str = "pass-phrase-7e1f3c";

    fn paths(directory: &Path, suite: SuiteId) -> Vec<PathBuf> {
        suite_entry(suite)
            .signatures
            .iter()
            .map(|scheme| directory.join(format!("validator.{scheme}.key")))
            .collect()
    }

    fn set_reason(result: Result<Vec<PrivateKey>, SuiteError>) -> KeySetError {
        match result {
            Err(SuiteError::KeySet { reason }) => reason,
            other => panic!(
                "expected a key set refusal, got {:?}",
                other.map(|keys| keys.len())
            ),
        }
    }

    fn file_reason(
        result: Result<Vec<PrivateKey>, SuiteError>,
        index: usize,
        scheme: SchemeId,
        path: &Path,
    ) -> KeyFileError {
        match set_reason(result) {
            KeySetError::File {
                index: found_index,
                scheme: found_scheme,
                path: found_path,
                reason,
            } => {
                assert_eq!(found_index, index);
                assert_eq!(found_scheme, scheme);
                assert_eq!(found_path, path.display().to_string());
                reason
            }
            other => panic!("expected a file refusal, got {other:?}"),
        }
    }

    #[cfg(unix)]
    fn set_mode(path: &Path, mode: u32) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    fn names(directory: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(directory)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().to_string())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_set_for_each_suite_is_written_and_read_on_each_backend() {
        for suite in SuiteId::ALL {
            for writer in BackendId::ALL {
                let directory = tempfile::tempdir().unwrap();
                let paths = paths(directory.path(), *suite);
                let public = write_private_key_set(*suite, *writer, &paths, PASSWORD).unwrap();
                assert_eq!(public.len(), suite_entry(*suite).signatures.len());
                for path in &paths {
                    assert!(path.is_file());
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt;
                        let mode = std::fs::metadata(path).unwrap().permissions().mode() & 0o7777;
                        assert_eq!(mode, 0o600);
                    }
                }
                for reader in BackendId::ALL {
                    let keys = read_private_key_set(*suite, *reader, &paths, PASSWORD).unwrap();
                    let crypto = SuiteCrypto::new(*suite, *reader).unwrap();
                    assert_eq!(
                        crypto.to_public(&keys).unwrap(),
                        public,
                        "{suite}: {writer} to {reader}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_count_of_paths_that_is_not_the_count_of_schemes_is_refused_before_a_file_is_opened() {
        let directory = tempfile::tempdir().unwrap();
        let one = vec![directory.path().join("one.key")];
        let three = vec![
            directory.path().join("one.key"),
            directory.path().join("two.key"),
            directory.path().join("three.key"),
        ];
        let none: Vec<PathBuf> = Vec::new();
        for (suite, given, expected) in [
            (SuiteId::Hybrid1, &one, 2usize),
            (SuiteId::Hybrid1, &three, 2),
            (SuiteId::Hybrid1, &none, 2),
            (SuiteId::Classical1, &three, 1),
            (SuiteId::Pq1, &none, 1),
        ] {
            let refusal = SuiteError::KeyCount {
                suite,
                expected,
                actual: given.len(),
            };
            assert_eq!(
                read_private_key_set(suite, BackendId::AwsLc, given, PASSWORD),
                Err(refusal.clone())
            );
            assert_eq!(
                write_private_key_set(suite, BackendId::AwsLc, given, PASSWORD),
                Err(refusal)
            );
        }
        assert!(names(directory.path()).is_empty());
    }

    #[test]
    fn an_empty_password_is_refused() {
        let directory = tempfile::tempdir().unwrap();
        let paths = paths(directory.path(), SuiteId::Hybrid1);
        assert_eq!(
            write_private_key_set(SuiteId::Hybrid1, BackendId::AwsLc, &paths, ""),
            Err(SuiteError::KeySet {
                reason: KeySetError::EmptyPassword
            })
        );
        assert!(names(directory.path()).is_empty());
        write_private_key_set(SuiteId::Hybrid1, BackendId::AwsLc, &paths, PASSWORD).unwrap();
        assert_eq!(
            set_reason(read_private_key_set(
                SuiteId::Hybrid1,
                BackendId::AwsLc,
                &paths,
                ""
            )),
            KeySetError::EmptyPassword
        );
    }

    #[test]
    fn one_path_given_two_times_is_refused() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("validator.key");
        let twice = vec![path.clone(), path];
        assert_eq!(
            set_reason(read_private_key_set(
                SuiteId::Hybrid1,
                BackendId::AwsLc,
                &twice,
                PASSWORD
            )),
            KeySetError::DuplicatePath { index: 1 }
        );
        assert_eq!(
            write_private_key_set(SuiteId::Hybrid1, BackendId::AwsLc, &twice, PASSWORD),
            Err(SuiteError::KeySet {
                reason: KeySetError::DuplicatePath { index: 1 }
            })
        );
        assert!(names(directory.path()).is_empty());
    }

    #[test]
    fn a_set_with_the_two_paths_in_the_wrong_order_is_refused_at_position_0() {
        let directory = tempfile::tempdir().unwrap();
        let paths = paths(directory.path(), SuiteId::Hybrid1);
        write_private_key_set(SuiteId::Hybrid1, BackendId::AwsLc, &paths, PASSWORD).unwrap();
        let wrong_order = vec![paths[1].clone(), paths[0].clone()];
        for reader in BackendId::ALL {
            let result = read_private_key_set(SuiteId::Hybrid1, *reader, &wrong_order, PASSWORD);
            assert_eq!(
                file_reason(result, 0, SchemeId::Secp256k1, &wrong_order[0]),
                KeyFileError::WrongAlgorithm {
                    found: "2.16.840.1.101.3.4.3.19".to_string()
                },
                "{reader}"
            );
        }
    }

    #[test]
    fn each_file_refusal_names_the_position_the_scheme_and_the_path_and_gives_no_key() {
        let directory = tempfile::tempdir().unwrap();
        let suite = SuiteId::Hybrid1;
        let good = paths(directory.path(), suite);
        write_private_key_set(suite, BackendId::AwsLc, &good, PASSWORD).unwrap();
        let read = |second: &Path| {
            let set = vec![good[0].clone(), second.to_path_buf()];
            file_reason(
                read_private_key_set(suite, BackendId::AwsLc, &set, PASSWORD),
                1,
                SchemeId::MlDsa87,
                second,
            )
        };

        let missing = directory.path().join("missing.key");
        assert!(matches!(read(&missing), KeyFileError::Io(_)));

        assert_eq!(read(directory.path()), KeyFileError::NotRegularFile);

        let text = directory.path().join("text.key");
        std::fs::write(&text, "this is not a key file").unwrap();
        #[cfg(unix)]
        set_mode(&text, 0o600);
        assert!(matches!(read(&text), KeyFileError::Pem(_)));

        let label = directory.path().join("label.key");
        std::fs::write(
            &label,
            pem::encode(&pem::Pem::new("PRIVATE KEY", vec![1u8, 2, 3])),
        )
        .unwrap();
        #[cfg(unix)]
        set_mode(&label, 0o600);
        assert_eq!(read(&label), KeyFileError::Label {
            found: "PRIVATE KEY".to_string()
        });

        let damaged = directory.path().join("damaged.key");
        let container = pem::Pem::new("ENCRYPTED PRIVATE KEY", vec![
            0x30u8, 0x03, 0x02, 0x01, 0x00,
        ]);
        std::fs::write(&damaged, pem::encode(&container)).unwrap();
        #[cfg(unix)]
        set_mode(&damaged, 0o600);
        assert!(matches!(read(&damaged), KeyFileError::Malformed(_)));

        #[cfg(unix)]
        {
            let open = directory.path().join("open.key");
            std::fs::copy(&good[1], &open).unwrap();
            set_mode(&open, 0o644);
            assert_eq!(read(&open), KeyFileError::Permissions { mode: 0o644 });
        }

        let wrong_password = read_private_key_set(suite, BackendId::AwsLc, &good, "another");
        assert_eq!(
            file_reason(wrong_password, 0, SchemeId::Secp256k1, &good[0]),
            KeyFileError::Decryption
        );

        let other_scheme = vec![good[0].clone(), good[0].clone()];
        assert_eq!(
            set_reason(read_private_key_set(
                suite,
                BackendId::AwsLc,
                &other_scheme,
                PASSWORD
            )),
            KeySetError::DuplicatePath { index: 1 }
        );
        let copy = directory.path().join("copy.key");
        std::fs::copy(&good[0], &copy).unwrap();
        assert_eq!(read(&copy), KeyFileError::WrongAlgorithm {
            found: "1.2.840.10045.2.1".to_string()
        });
    }

    #[test]
    fn the_writer_refuses_a_file_that_exists_and_changes_no_file() {
        let directory = tempfile::tempdir().unwrap();
        let suite = SuiteId::Hybrid1;
        let paths = paths(directory.path(), suite);
        std::fs::write(&paths[1], b"earlier content").unwrap();
        assert_eq!(
            write_private_key_set(suite, BackendId::AwsLc, &paths, PASSWORD),
            Err(SuiteError::KeySet {
                reason: KeySetError::File {
                    index: 1,
                    scheme: SchemeId::MlDsa87,
                    path: paths[1].display().to_string(),
                    reason: KeyFileError::AlreadyExists,
                }
            })
        );
        assert_eq!(names(directory.path()), vec![
            "validator.ml-dsa-87.key".to_string()
        ]);
        assert_eq!(std::fs::read(&paths[1]).unwrap(), b"earlier content");

        std::fs::remove_file(&paths[1]).unwrap();
        write_private_key_set(suite, BackendId::AwsLc, &paths, PASSWORD).unwrap();
        let before: Vec<Vec<u8>> = paths
            .iter()
            .map(|path| std::fs::read(path).unwrap())
            .collect();
        assert!(write_private_key_set(suite, BackendId::AwsLc, &paths, PASSWORD).is_err());
        let after: Vec<Vec<u8>> = paths
            .iter()
            .map(|path| std::fs::read(path).unwrap())
            .collect();
        assert_eq!(before, after);
    }

    #[test]
    fn the_writer_leaves_no_file_when_a_later_file_cannot_be_written() {
        let directory = tempfile::tempdir().unwrap();
        let suite = SuiteId::Hybrid1;
        let set = vec![
            directory.path().join("validator.secp256k1.key"),
            directory
                .path()
                .join("no-such-directory")
                .join("validator.ml-dsa-87.key"),
        ];
        let result = write_private_key_set(suite, BackendId::AwsLc, &set, PASSWORD);
        match result {
            Err(SuiteError::KeySet {
                reason:
                    KeySetError::File {
                        index: 1,
                        scheme: SchemeId::MlDsa87,
                        reason: KeyFileError::Io(_),
                        ..
                    },
            }) => {}
            other => panic!("expected an input or output refusal at position 1, got {other:?}"),
        }
        assert!(names(directory.path()).is_empty());
    }

    #[test]
    fn no_error_text_holds_the_password_or_a_key_byte() {
        let directory = tempfile::tempdir().unwrap();
        let suite = SuiteId::Hybrid1;
        let good = paths(directory.path(), suite);
        write_private_key_set(suite, BackendId::AwsLc, &good, PASSWORD).unwrap();
        let keys = read_private_key_set(suite, BackendId::AwsLc, &good, PASSWORD).unwrap();

        let text = directory.path().join("text.key");
        std::fs::write(&text, format!("{PASSWORD} is not a key file")).unwrap();
        let label = directory.path().join("label.key");
        std::fs::write(
            &label,
            pem::encode(&pem::Pem::new("PRIVATE KEY", vec![1u8, 2, 3])),
        )
        .unwrap();
        let open = directory.path().join("open.key");
        std::fs::copy(&good[1], &open).unwrap();
        #[cfg(unix)]
        {
            set_mode(&text, 0o600);
            set_mode(&label, 0o600);
            set_mode(&open, 0o644);
        }
        let with_second = |second: &Path| vec![good[0].clone(), second.to_path_buf()];
        let wrong_order = vec![good[1].clone(), good[0].clone()];
        let one = vec![good[0].clone()];
        let twice = vec![good[0].clone(), good[0].clone()];
        let missing = directory.path().join("missing.key");

        let mut errors: Vec<SuiteError> = Vec::new();
        let mut keep = |result: Result<Vec<PrivateKey>, SuiteError>| {
            errors.push(result.expect_err("each case is a refusal"));
        };
        keep(read_private_key_set(
            suite,
            BackendId::AwsLc,
            &one,
            PASSWORD,
        ));
        keep(read_private_key_set(
            suite,
            BackendId::AwsLc,
            &twice,
            PASSWORD,
        ));
        keep(read_private_key_set(suite, BackendId::AwsLc, &good, ""));
        keep(read_private_key_set(
            suite,
            BackendId::AwsLc,
            &wrong_order,
            PASSWORD,
        ));
        keep(read_private_key_set(
            suite,
            BackendId::RustCrypto,
            &wrong_order,
            PASSWORD,
        ));
        keep(read_private_key_set(
            suite,
            BackendId::AwsLc,
            &with_second(&missing),
            PASSWORD,
        ));
        keep(read_private_key_set(
            suite,
            BackendId::AwsLc,
            &with_second(directory.path()),
            PASSWORD,
        ));
        keep(read_private_key_set(
            suite,
            BackendId::AwsLc,
            &with_second(&text),
            PASSWORD,
        ));
        keep(read_private_key_set(
            suite,
            BackendId::AwsLc,
            &with_second(&label),
            PASSWORD,
        ));
        keep(read_private_key_set(
            suite,
            BackendId::AwsLc,
            &with_second(&open),
            PASSWORD,
        ));
        keep(read_private_key_set(
            suite,
            BackendId::AwsLc,
            &good,
            &format!("{PASSWORD}x"),
        ));
        let written = write_private_key_set(suite, BackendId::AwsLc, &good, PASSWORD);
        errors.push(written.expect_err("the files exist"));
        #[cfg(unix)]
        assert_eq!(errors.len(), 12);

        let secrets: Vec<String> = keys.iter().map(|key| hex::encode(&key.bytes)).collect();
        for error in &errors {
            for form in [
                format!("{error}"),
                format!("{error:?}"),
                format!("{error:#?}"),
            ] {
                let lower = form.to_lowercase();
                assert!(!form.contains(PASSWORD), "{form}");
                for secret in &secrets {
                    assert!(!lower.contains(secret.as_str()), "{form}");
                    assert!(!lower.contains(&secret[..16]), "{form}");
                }
            }
        }
    }
}
