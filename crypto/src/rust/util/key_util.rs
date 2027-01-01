use std::path::Path;

use eyre::{Result, WrapErr};
use hex;
use openssl::pkey::PKey;

use crate::rust::private_key::PrivateKey;
use crate::rust::public_key::PublicKey;
use crate::rust::signatures::registry;
use crate::rust::signatures::signatures_alg::SignaturesAlg;
/// Key generation and file writing utilities
/// Equivalent to Scala's KeyUtil.writeKeys functionality
pub struct KeyUtil;

impl KeyUtil {
    /// Write encrypted private key, public key PEM, and public key hex files
    /// Equivalent to Scala's KeyUtil.writeKeys method
    pub fn write_keys<P: AsRef<Path>>(
        private_key: &PrivateKey,
        public_key: &PublicKey,
        sig_algorithm: Box<dyn SignaturesAlg>, // Added for compatibility with Scala, while it is not used anywhere in the code
        password: &str,
        private_key_pem_path: P,
        public_key_pem_path: P,
        public_key_hex_path: P,
    ) -> Result<()> {
        let writes_key_files =
            registry::entry(&sig_algorithm.name()).is_some_and(|entry| entry.writes_key_files());
        if !writes_key_files {
            return Err(eyre::eyre!("Invalid signature algorithm"));
        }

        // Create OpenSSL PKey from our private key bytes
        let pkey = Self::create_pkey_from_private_key(private_key)?;

        // Write encrypted private key PEM file
        Self::write_encrypted_private_key_pem(&pkey, password, private_key_pem_path)?;

        // Write public key PEM file
        Self::write_public_key_pem(&pkey, public_key_pem_path)?;

        // Write public key hex file
        Self::write_public_key_hex(public_key, public_key_hex_path)?;
        Ok(())
    }

    /// Create an OpenSSL PKey from our PrivateKey bytes
    fn create_pkey_from_private_key(
        private_key: &PrivateKey,
    ) -> Result<PKey<openssl::pkey::Private>> {
        // Convert our private key to PKCS#8 DER format
        use k256::ecdsa::SigningKey;
        use pkcs8::EncodePrivateKey;

        let signing_key = SigningKey::from_slice(&private_key.bytes)
            .map_err(|e| eyre::eyre!("Failed to create signing key: {}", e))?;

        let pkcs8_der = signing_key
            .to_pkcs8_der()
            .map_err(|e| eyre::eyre!("Failed to create PKCS#8 DER: {}", e))?;

        // Create OpenSSL PKey from PKCS#8 DER
        let pkey = PKey::private_key_from_der(pkcs8_der.as_bytes())
            .map_err(|e| eyre::eyre!("Failed to create PKey from DER: {}", e))?;

        Ok(pkey)
    }

    /// Write encrypted private key to PEM file
    /// Equivalent to: `openssl ec -in key.pem -out privateKey.pem -aes256`
    fn write_encrypted_private_key_pem<P: AsRef<Path>>(
        pkey: &PKey<openssl::pkey::Private>,
        password: &str,
        path: P,
    ) -> Result<()> {
        let path = path.as_ref();

        // Export as encrypted PEM using AES-256-CBC (matching Scala's JcePEMEncryptorBuilder)
        let encrypted_pem = pkey
            .private_key_to_pem_pkcs8_passphrase(
                openssl::symm::Cipher::aes_256_cbc(),
                password.as_bytes(),
            )
            .map_err(|e| eyre::eyre!("Failed to create encrypted PEM: {}", e))?;

        // Write to file
        std::fs::write(path, encrypted_pem).wrap_err_with(|| {
            format!(
                "Failed to write encrypted private key to: {}",
                path.display()
            )
        })?;

        Ok(())
    }

    /// Write public key to PEM file
    /// Equivalent to: `openssl ec -in privateKey.pem -pubout >> publicKey.pem`
    fn write_public_key_pem<P: AsRef<Path>>(
        pkey: &PKey<openssl::pkey::Private>,
        path: P,
    ) -> Result<()> {
        let path = path.as_ref();

        // Export public key as PEM
        let public_pem = pkey
            .public_key_to_pem()
            .map_err(|e| eyre::eyre!("Failed to create public key PEM: {}", e))?;

        // Write to file
        std::fs::write(path, public_pem)
            .wrap_err_with(|| format!("Failed to write public key PEM to: {}", path.display()))?;

        Ok(())
    }

    /// Write public key as hex string to file
    /// Equivalent to Scala's Base16.encode(pk.bytes) + "\n"
    fn write_public_key_hex<P: AsRef<Path>>(public_key: &PublicKey, path: P) -> Result<()> {
        let path = path.as_ref();

        // Convert public key bytes to hex (uppercase, matching Scala's Base16.encode)
        let hex_string = hex::encode_upper(&public_key.bytes) + "\n";

        // Write to file
        std::fs::write(path, hex_string)
            .wrap_err_with(|| format!("Failed to write public key hex to: {}", path.display()))?;

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use tempfile::NamedTempFile;

    use super::*;
    use crate::rust::signatures::secp256k1::Secp256k1;
    use crate::rust::signatures::signatures_alg::SignaturesAlg;

    fn generate_and_write_keys<P: AsRef<Path>>(
        password: &str,
        private_key_pem_path: P,
        public_key_pem_path: P,
        public_key_hex_path: P,
    ) -> Result<(PrivateKey, PublicKey)> {
        // Generate new key pair
        let secp256k1 = Secp256k1;
        let (private_key, public_key) = secp256k1.new_key_pair();

        // Write all files
        KeyUtil::write_keys(
            &private_key,
            &public_key,
            Box::new(Secp256k1),
            password,
            private_key_pem_path,
            public_key_pem_path,
            public_key_hex_path,
        )?;

        Ok((private_key, public_key))
    }

    #[test]
    fn test_write_keys() {
        let password = "test_password_123";

        // Generate test key pair
        let secp256k1 = Secp256k1;
        let (private_key, public_key) = secp256k1.new_key_pair();

        // Create temporary files
        let private_key_file = NamedTempFile::new().expect("Failed to create temp file");
        let public_key_file = NamedTempFile::new().expect("Failed to create temp file");
        let public_hex_file = NamedTempFile::new().expect("Failed to create temp file");

        // Write keys
        KeyUtil::write_keys(
            &private_key,
            &public_key,
            Box::new(Secp256k1),
            password,
            private_key_file.path(),
            public_key_file.path(),
            public_hex_file.path(),
        )
        .expect("Failed to write keys");

        // Verify files were created and contain expected content
        let private_content = std::fs::read_to_string(private_key_file.path())
            .expect("Failed to read private key file");
        assert!(private_content.contains("BEGIN ENCRYPTED PRIVATE KEY"));
        assert!(private_content.contains("END ENCRYPTED PRIVATE KEY"));

        let public_content = std::fs::read_to_string(public_key_file.path())
            .expect("Failed to read public key file");
        assert!(public_content.contains("BEGIN PUBLIC KEY"));
        assert!(public_content.contains("END PUBLIC KEY"));

        let hex_content =
            std::fs::read_to_string(public_hex_file.path()).expect("Failed to read hex file");
        let expected_hex = hex::encode_upper(&public_key.bytes) + "\n";
        assert_eq!(hex_content, expected_hex);
    }

    #[test]
    fn test_generate_and_write_keys() {
        let password = "test_password_456";

        // Create temporary files
        let private_key_file = NamedTempFile::new().expect("Failed to create temp file");
        let public_key_file = NamedTempFile::new().expect("Failed to create temp file");
        let public_hex_file = NamedTempFile::new().expect("Failed to create temp file");

        // Generate and write keys
        let (private_key, public_key) = generate_and_write_keys(
            password,
            private_key_file.path(),
            public_key_file.path(),
            public_hex_file.path(),
        )
        .expect("Failed to generate and write keys");

        // Verify we can read back the private key with the password
        let parsed_private_key = Secp256k1::parse_pem_file(private_key_file.path(), password)
            .expect("Failed to parse encrypted private key");

        assert_eq!(parsed_private_key.bytes, private_key.bytes);

        // Verify public key files
        let public_content = std::fs::read_to_string(public_key_file.path())
            .expect("Failed to read public key file");
        assert!(public_content.contains("BEGIN PUBLIC KEY"));

        let hex_content =
            std::fs::read_to_string(public_hex_file.path()).expect("Failed to read hex file");
        let expected_hex = hex::encode_upper(&public_key.bytes) + "\n";
        assert_eq!(hex_content, expected_hex);
    }

    const PINNED_PRIVATE_KEY_INFO: &str =
        "308184020100301006072a8648ce3d020106052b8104000a046d306b02010104200102030405060708090a0b0c\
         0d0e0f101112131415161718191a1b1c1d1e1f20a1440342000484bf7562262bbd6940085748f3be6afa52ae31\
         7155181ece31b66351ccffa4b08cc43d63b2859d469fee15f31c9edb5324266e6fd0407e87382d60fc4511acd8";
    const PINNED_PUBLIC_KEY_PEM: &str = "-----BEGIN PUBLIC KEY-----\n\
        MFYwEAYHKoZIzj0CAQYFK4EEAAoDQgAEhL91YiYrvWlACFdI875q+lKuMXFVGB7O\n\
        MbZjUcz/pLCMxD1jsoWdRp/uFfMcnttTJCZub9BAfoc4LWD8RRGs2A==\n\
        -----END PUBLIC KEY-----\n";
    const PINNED_PUBLIC_KEY_HEX: &str =
        "0484BF7562262BBD6940085748F3BE6AFA52AE317155181ECE31B66351CCFFA4B08CC43D63B2859D469FEE15F3\
         1C9EDB5324266E6FD0407E87382D60FC4511ACD8\n";

    fn pinned_key_pair() -> (PrivateKey, PublicKey) {
        let private_key = PrivateKey::from_bytes(&(1u8..=32).collect::<Vec<u8>>());
        let public_key = Secp256k1.to_public(&private_key);
        (private_key, public_key)
    }

    #[test]
    fn the_unencrypted_private_key_info_for_a_fixed_key_is_pinned() {
        use k256::ecdsa::SigningKey;
        use pkcs8::EncodePrivateKey;

        let (private_key, _) = pinned_key_pair();
        let der = SigningKey::from_slice(&private_key.bytes)
            .unwrap()
            .to_pkcs8_der()
            .unwrap();
        assert_eq!(hex::encode(der.as_bytes()), PINNED_PRIVATE_KEY_INFO);
    }

    #[test]
    fn the_public_key_files_for_a_fixed_key_are_pinned() {
        let (private_key, public_key) = pinned_key_pair();
        let private_key_file = NamedTempFile::new().expect("Failed to create temp file");
        let public_key_file = NamedTempFile::new().expect("Failed to create temp file");
        let public_hex_file = NamedTempFile::new().expect("Failed to create temp file");
        KeyUtil::write_keys(
            &private_key,
            &public_key,
            Box::new(Secp256k1),
            "password",
            private_key_file.path(),
            public_key_file.path(),
            public_hex_file.path(),
        )
        .expect("Failed to write keys");

        assert_eq!(
            std::fs::read(public_key_file.path()).unwrap(),
            PINNED_PUBLIC_KEY_PEM.as_bytes()
        );
        assert_eq!(
            std::fs::read(public_hex_file.path()).unwrap(),
            PINNED_PUBLIC_KEY_HEX.as_bytes()
        );
    }

    #[test]
    fn the_private_key_file_for_a_fixed_key_reads_back_and_is_encrypted() {
        let (private_key, public_key) = pinned_key_pair();
        let private_key_file = NamedTempFile::new().expect("Failed to create temp file");
        let public_key_file = NamedTempFile::new().expect("Failed to create temp file");
        let public_hex_file = NamedTempFile::new().expect("Failed to create temp file");
        KeyUtil::write_keys(
            &private_key,
            &public_key,
            Box::new(Secp256k1),
            "password",
            private_key_file.path(),
            public_key_file.path(),
            public_hex_file.path(),
        )
        .expect("Failed to write keys");

        let text = std::fs::read_to_string(private_key_file.path()).unwrap();
        let parsed = pem::parse(&text).unwrap();
        assert_eq!(parsed.tag(), "ENCRYPTED PRIVATE KEY");
        assert!(text.starts_with("-----BEGIN ENCRYPTED PRIVATE KEY-----\n"));
        assert!(text.ends_with("-----END ENCRYPTED PRIVATE KEY-----\n"));
        assert_eq!(
            Secp256k1::parse_pem_file(private_key_file.path(), "password").unwrap(),
            private_key
        );
    }

    #[test]
    fn test_wrong_password_fails() {
        let password = "correct_password";
        let wrong_password = "wrong_password";

        // Generate test key pair
        let secp256k1 = Secp256k1;
        let (private_key, public_key) = secp256k1.new_key_pair();

        // Create temporary files
        let private_key_file = NamedTempFile::new().expect("Failed to create temp file");
        let public_key_file = NamedTempFile::new().expect("Failed to create temp file");
        let public_hex_file = NamedTempFile::new().expect("Failed to create temp file");

        // Write keys with correct password
        KeyUtil::write_keys(
            &private_key,
            &public_key,
            Box::new(Secp256k1),
            password,
            private_key_file.path(),
            public_key_file.path(),
            public_hex_file.path(),
        )
        .expect("Failed to write keys");

        // Try to read with wrong password - should fail
        let result = Secp256k1::parse_pem_file(private_key_file.path(), wrong_password);
        assert!(result.is_err(), "Should fail with wrong password");
    }
}
