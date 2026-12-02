use super::*;

fn payer(byte: u8) -> Sig { Sig::Ground(vec![byte; 33]) }

fn payer_region(payer: &Sig, entropy: &[u8]) -> CostRegion {
    cost_region(
        &sig_to_cost_signature(payer).expect("ground payer converts"),
        entropy,
        0,
    )
    .expect("payer region")
}

fn seal(regions: Vec<CostRegion>) -> CostAuthority {
    canonical_authority(&CostAuthority { regions }).expect("canonical seal")
}

fn residue_seal(payer: &Sig, entropy: &[u8], deploy_id: [u8; 32]) -> CostAuthority {
    seal(vec![system_residue_region(
        &payer_region(payer, entropy),
        &deploy_id,
    )
    .expect("residue region")])
}

#[test]
fn a_unit_payer_keeps_its_region() {
    let genesis = payer_region(&Sig::Unit, b"genesis-entropy");
    assert_eq!(
        system_residue_region(&genesis, &[7; 32]).expect("unit region"),
        genesis
    );
}

#[test]
fn a_residue_region_is_unit_signed_and_bound_to_payer_region_and_deployment() {
    let paid = payer_region(&payer(1), b"entropy");
    let residue = system_residue_region(&paid, &[7; 32]).expect("residue region");
    assert!(is_unit_cost_signature(
        residue.signature.as_ref().expect("residue signature")
    ));
    let mut preimage = SYSTEM_RESIDUE_DOMAIN.to_vec();
    preimage.extend_from_slice(&[7; 32]);
    preimage.extend_from_slice(&paid.instance_id);
    assert_eq!(residue.instance_id, Blake2b256::hash(preimage));
    assert_ne!(
        system_residue_region(&paid, &[8; 32])
            .expect("other deployment")
            .instance_id,
        residue.instance_id
    );
}

#[test]
fn residue_resolves_to_the_payer_region_only_inside_its_deployment() {
    let entropy = b"entropy".as_slice();
    let stored = residue_seal(&payer(1), entropy, [7; 32]);
    let same = ResidueContext::new(&payer(1), [7; 32]).expect("context");
    assert_eq!(
        resolve_system_residue(&stored, entropy, &same)
            .expect("resolution")
            .into_owned(),
        seal(vec![payer_region(&payer(1), entropy)])
    );
    for other in [
        ResidueContext::new(&payer(1), [8; 32]).expect("later deployment"),
        ResidueContext::new(&payer(2), [7; 32]).expect("other payer"),
        ResidueContext::system(),
    ] {
        assert_eq!(
            resolve_system_residue(&stored, entropy, &other)
                .expect("no resolution")
                .as_ref(),
            &stored
        );
    }
    assert_eq!(
        resolve_system_residue(&stored, b"other-entropy", &same)
            .expect("other entropy")
            .as_ref(),
        &stored
    );
}

/// Added by the ca-canary merge of 2026-11-28 (R-1): a system body opens the payer region with
/// the signed phloLimit of its deployment (DR-140 item 4, F:365), and the residue that it stores
/// resolves inside that deployment to the region that it opened, limit included. The limit is not
/// part of the identity of a region, so the residue of another deployment, of another payer or of
/// other entropy still never resolves, and a context without a limit resolves as before.
#[test]
fn residue_resolves_to_the_opened_region_with_the_signed_limit() {
    let entropy = b"entropy".as_slice();
    let signed_limit = Some(1_000_000);
    let opened = CostRegion {
        firing_limit: signed_limit,
        ..payer_region(&payer(1), entropy)
    };
    let stored = seal(vec![
        system_residue_region(&opened, &[7; 32]).expect("residue region")
    ]);
    assert_eq!(stored, residue_seal(&payer(1), entropy, [7; 32]));
    let same = ResidueContext::new(&payer(1), [7; 32])
        .expect("context")
        .with_firing_limit(signed_limit);
    assert_eq!(
        resolve_system_residue(&stored, entropy, &same)
            .expect("resolution")
            .into_owned(),
        seal(vec![opened.clone()])
    );
    assert_eq!(
        resolve_system_residue(
            &stored,
            entropy,
            &ResidueContext::new(&payer(1), [7; 32]).expect("context without a limit")
        )
        .expect("resolution")
        .into_owned(),
        seal(vec![payer_region(&payer(1), entropy)])
    );
    for other in [
        ResidueContext::new(&payer(1), [8; 32]).expect("later deployment"),
        ResidueContext::new(&payer(2), [7; 32]).expect("other payer"),
        ResidueContext::system(),
    ] {
        assert_eq!(
            resolve_system_residue(&stored, entropy, &other.with_firing_limit(signed_limit))
                .expect("no resolution")
                .as_ref(),
            &stored
        );
    }
    assert_eq!(
        resolve_system_residue(&stored, b"other-entropy", &same)
            .expect("other entropy")
            .as_ref(),
        &stored
    );
}

#[test]
fn genesis_regions_and_signed_regions_never_resolve() {
    let genesis = payer_region(&Sig::Unit, b"entropy");
    let signed = payer_region(&payer(3), b"entropy");
    let stored = seal(vec![genesis, signed]);
    let context = ResidueContext::new(&payer(3), [7; 32]).expect("context");
    assert_eq!(
        resolve_system_residue(&stored, b"entropy", &context)
            .expect("resolution")
            .as_ref(),
        &stored
    );
}

#[test]
fn only_the_matching_region_of_a_mixed_seal_resolves() {
    let entropy = b"entropy".as_slice();
    let residue =
        system_residue_region(&payer_region(&payer(1), entropy), &[7; 32]).expect("residue region");
    let genesis = payer_region(&Sig::Unit, b"genesis");
    let stored = seal(vec![residue, genesis.clone()]);
    let context = ResidueContext::new(&payer(1), [7; 32]).expect("context");
    assert_eq!(
        resolve_system_residue(&stored, entropy, &context)
            .expect("resolution")
            .into_owned(),
        seal(vec![payer_region(&payer(1), entropy), genesis])
    );
}

#[test]
fn system_seals_are_exactly_the_nonempty_all_unit_seals() {
    let unit = payer_region(&Sig::Unit, b"a");
    let residue =
        system_residue_region(&payer_region(&payer(1), b"b"), &[7; 32]).expect("residue region");
    let ground = payer_region(&payer(1), b"c");
    assert!(!is_system_seal(&CostAuthority::default()));
    assert!(is_system_seal(&seal(vec![unit.clone()])));
    assert!(is_system_seal(&seal(vec![unit.clone(), residue])));
    assert!(!is_system_seal(&seal(vec![unit, ground.clone()])));
    assert!(!is_system_seal(&seal(vec![ground])));
}

#[test]
fn residue_has_demand_only_inside_its_deployment() {
    let entropy = b"entropy".as_slice();
    let stored = residue_seal(&payer(1), entropy, [7; 32]);
    let later = ResidueContext::new(&payer(2), [8; 32]).expect("context");
    assert!(authority_demand(
        resolve_system_residue(&stored, entropy, &later)
            .expect("no resolution")
            .as_ref()
    )
    .expect("demand")
    .0
    .is_empty());
    let same = ResidueContext::new(&payer(1), [7; 32]).expect("context");
    assert_eq!(
        authority_demand(
            resolve_system_residue(&stored, entropy, &same)
                .expect("resolution")
                .as_ref()
        )
        .expect("demand"),
        authority_demand(&seal(vec![payer_region(&payer(1), entropy)])).expect("payer demand")
    );
}

proptest::proptest! {
    #![proptest_config(proptest::prelude::ProptestConfig::with_cases(256))]

    /// The invariants of `SystemResidueAuthority.tla` over arbitrary payers,
    /// deployments and entropies: `InDeployChargeRefinesInheritance`,
    /// `NoForeignSystemResidueDemand`, `WriterIndependentCost`,
    /// `GenesisSealUnchanged` and `UserTermResidueStillCharged`.
    #[test]
    fn residue_resolution_keeps_the_model_invariants(
        writer in proptest::collection::vec(proptest::prelude::any::<u8>(), 33),
        other in proptest::collection::vec(proptest::prelude::any::<u8>(), 33),
        written_in in proptest::prelude::any::<[u8; 32]>(),
        other_deploy in proptest::prelude::any::<[u8; 32]>(),
        same_payer in proptest::prelude::any::<bool>(),
        same_deploy in proptest::prelude::any::<bool>(),
        entropy in proptest::collection::vec(proptest::prelude::any::<u8>(), 1..64),
    ) {
        let writer = Sig::Ground(writer);
        let reader = if same_payer { writer.clone() } else { Sig::Ground(other) };
        let read_in = if same_deploy { written_in } else { other_deploy };
        let paid = payer_region(&writer, &entropy);
        let stored = residue_seal(&writer, &entropy, written_in);
        let context = ResidueContext::new(&reader, read_in).expect("ground context");
        let resolved = resolve_system_residue(&stored, &entropy, &context).expect("resolution");
        if reader == writer && read_in == written_in {
            proptest::prop_assert_eq!(resolved.into_owned(), seal(vec![paid.clone()]));
        } else {
            proptest::prop_assert!(authority_demand(resolved.as_ref())
                .expect("demand")
                .0
                .is_empty());
        }
        let genesis = payer_region(&Sig::Unit, &entropy);
        proptest::prop_assert_eq!(
            system_residue_region(&genesis, &written_in).expect("unit region"),
            genesis
        );
        let user_written = seal(vec![paid]);
        proptest::prop_assert_eq!(
            resolve_system_residue(&user_written, &entropy, &context)
                .expect("user seal")
                .into_owned(),
            user_written
        );
    }
}

// Removed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308): a system body records no
// caller, so its residue is the residue of dev (`the_residue_of_a_system_body_records_its_caller`).
// Restore (the pre-merge text):
// git show 14b867d52:rholang/src/rust/interpreter/accounting/authority/residue/tests.rs | sed -n '200,249p'
