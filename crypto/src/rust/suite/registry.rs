use super::error::SuiteError;
use super::ids::{DigestId, SchemeId, SuiteId};
use super::transport::TransportProfile;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Suite {
    pub id: SuiteId,
    pub signatures: &'static [SchemeId],
    pub digest: DigestId,
    pub transport: TransportProfile,
}

static SUITES: [Suite; 4] = [
    Suite {
        id: SuiteId::Classical1,
        signatures: &[SchemeId::Secp256k1],
        digest: DigestId::Blake2b256,
        transport: TransportProfile::CLASSICAL,
    },
    Suite {
        id: SuiteId::Pq1,
        signatures: &[SchemeId::MlDsa87],
        digest: DigestId::Blake2b256,
        transport: TransportProfile::POST_QUANTUM,
    },
    Suite {
        id: SuiteId::Cnsa2V1,
        signatures: &[SchemeId::MlDsa87],
        digest: DigestId::Sha384,
        transport: TransportProfile::CNSA2,
    },
    Suite {
        id: SuiteId::Hybrid1,
        signatures: &[SchemeId::Secp256k1, SchemeId::MlDsa87],
        digest: DigestId::Blake2b256,
        transport: TransportProfile::HYBRID,
    },
];

pub fn suites() -> &'static [Suite] { &SUITES }

pub fn suite(id: SuiteId) -> &'static Suite {
    SUITES
        .iter()
        .find(|suite| suite.id == id)
        .expect("every suite identifier has a registry entry")
}

pub fn suite_by_name(name: &str) -> Result<&'static Suite, SuiteError> {
    SuiteId::from_name(name)
        .map(suite)
        .ok_or_else(|| SuiteError::UnknownSuite(name.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_suite_identifier_has_exactly_one_entry() {
        assert_eq!(suites().len(), SuiteId::ALL.len());
        for id in SuiteId::ALL {
            assert_eq!(suite(*id).id, *id);
            assert_eq!(suites().iter().filter(|entry| entry.id == *id).count(), 1);
            assert_eq!(suite_by_name(id.name()).unwrap().id, *id);
        }
    }

    #[test]
    fn an_unknown_suite_name_is_an_error() {
        assert_eq!(
            suite_by_name("pq-2").unwrap_err(),
            SuiteError::UnknownSuite("pq-2".to_string())
        );
    }

    #[test]
    fn every_suite_names_at_least_one_scheme_without_repeats() {
        for entry in suites() {
            assert!(!entry.signatures.is_empty());
            let mut schemes = entry.signatures.to_vec();
            schemes.sort_unstable();
            schemes.dedup();
            assert_eq!(schemes.len(), entry.signatures.len());
        }
    }

    #[test]
    fn the_first_release_suites_have_the_agreed_parameters() {
        assert_eq!(suite(SuiteId::Classical1).signatures, &[
            SchemeId::Secp256k1
        ]);
        assert_eq!(suite(SuiteId::Classical1).digest, DigestId::Blake2b256);
        assert_eq!(suite(SuiteId::Pq1).signatures, &[SchemeId::MlDsa87]);
        assert_eq!(suite(SuiteId::Pq1).digest, DigestId::Blake2b256);
        assert_eq!(suite(SuiteId::Cnsa2V1).signatures, &[SchemeId::MlDsa87]);
        assert_eq!(suite(SuiteId::Cnsa2V1).digest, DigestId::Sha384);
        assert_eq!(suite(SuiteId::Cnsa2V1).transport, TransportProfile::CNSA2);
        assert_eq!(suite(SuiteId::Hybrid1).signatures, &[
            SchemeId::Secp256k1,
            SchemeId::MlDsa87
        ]);
    }

    #[test]
    fn only_the_classical_suite_admits_classical_key_exchange() {
        for entry in suites() {
            assert_eq!(
                entry.transport.is_post_quantum_only(),
                entry.id != SuiteId::Classical1
            );
        }
    }
}
